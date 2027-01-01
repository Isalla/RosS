//! Der AHCI-Host-Treiber (gepollt) und der Blockpfad darüber.
//!
//! Reihenfolge in [`Steuerwerk::anschalten`] — jeder Schritt gegen die
//! im Crate-Kopf genannten Spiegel verifiziert:
//!
//! 1. CAP prüfen (AHCI-only-Bit, SATA-Generation), Plätze ablesen.
//! 2. GHC-Reset (Bit 0) und Rückkehr abwarten, danach GHC = AE.
//! 3. Seiten holen für die Dauergebäude: Kommando-Liste (1 KiB),
//!    FIS-Empfangspuffer (256 B), 32 Kommando-Tabellen à 1 KiB auf vier
//!    Seiten und ein Datenfenster aus 32 Seiten (128 KiB).
//! 4. Port-Suche über PI: je Port anhalten, Adressen eintragen,
//!    PxIE/PxIS reinigen, FRE|ST — und dann **PxSIG** lesen. QEMU hebt
//!    SSTS nie; die Signatur ist auf Emulator und Hardware der einzige
//!    belastbare Gerätebeweis.
//! 5. IDENTIFY (0xEC) über denselben PRDT-Pfad wie die Datentransfers:
//!    LBA48-Kapazität aus Wort 100, Modellstring aus Wort 27..46.
//!
//! Jeder Befehl: FIS und PRDT in die Kommando-Tabelle des Slots, Kopf
//! schreiben, PxCI-Bit setzen, PxCI/PxTFD/PxIS pollen — mit benanntem
//! Zeitbudget. QEMU erledigt Nicht-NCQ-Kommandos synchron; auf echter
//! Hardware dreht dasselbe Poll bis zum Abschluss oder in den Zeitablauf.
//!
//! Grenzen (alle mit benanntem Fehler, nichts wird geraten): Sektorlänge
//! 512, Übertragungsgröße ≤ 256 Sektoren je Befehl, LBA-Bereich gegen die
//! Identify-Kapazität, Längen Vielfache der Sektorgröße.

use crate::regs;
use crate::{Fehler, Geraet, SEKTOR_GROESSE};

/// Höchste Sektorzahl je ATA-Befehl: das Datenfenster fasst genau
/// 32 Seiten zu 4 KiB = 128 KiB = 256 Sektoren — zugleich die sicher
/// passende Obergrenze des 16-Bit-Zählers eines LBA48-DMA-Befehls.
pub const MAX_SEKTOREN_PRO_BEFEHL: usize = 256;

/// Seiten des Datenfensters (32 · 4096 = 256 · 512).
const FENSTER_SEITEN: usize = MAX_SEKTOREN_PRO_BEFEHL / 8;
/// Kommando-Tabellen: 32 Plätze à 1 KiB (64 B FIS, PRDT ab +128) auf
/// acht Einzel-Seiten (32 · 1024 = 32768 = 8 · 4096); die Seite je Platz
/// wird über [`Steuerwerk::tabelle`] nachgeschlagen, denn die Naht gibt
/// einzelne Seiten heraus, die nicht zusammenhängen müssen.
const TABELLEN_SEITEN: usize = 8;
const TABELLEN_STRICH: u64 = 1024;
/// IDENTIFY läuft auf dem letzten Platz, damit die rotierenden
/// Datenbefehle (0..30) nie mit ihm zusammenstoßen.
const VERWEIS_PLATZ: u8 = 31;
const DATEN_PLATZE: u8 = 31;

/* Poll-Budgets in Millisekunden — QEMU antwortet synchron, echte
 * Platten brauchen Luft; kein Warten läuft je unbegrenzt. */
const BUDGET_RESET_MS: u64 = 100;
/// Wartezeit auf DET = 3 am PxSStatus (QEMU meldet ihn synchron, echte
/// SATA-Phy braucht bis zu einer Sekunde — libata `sata_debouncing`).
const BUDGET_DET_MS: u64 = 100;
const BUDGET_BEREIT_MS: u64 = 2000;
const BUDGET_BEFEHL_MS: u64 = 10_000;
/// Anhaltepunkte ohne Wanduhr: die Read-only-Felder LIST_ON/FIS_ON/START
/// fallen (und steigen) bei QEMU in genau einem MMIO-Zugriff; 64 Runden
/// sind ein Vielfaches davon und halten auch einen Mock ohne
/// Zeitfortschritt grün.
const GEDULD_MMIO: u32 = 64;

/// Die besuchte Scheibe: Ergebnis der Port-Suche plus IDENTIFY.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scheibe {
    /// Port-Nummer am Controller (Index in PI).
    pub port: u32,
    /// Sektoren à [`SEKTOR_GROESSE`] aus dem LBA48-Feld (Wort 100).
    pub kapazitaet: u64,
    /// AHCI-Konformitätsstand der Steuerung (VS), für die Protokolllinie.
    pub fassung: u32,
    rohbild_modell: [u8; 40],
    laenge_modell: usize,
}

impl Scheibe {
    /// Modellstring (IDENTIFY-Wort 27..46, bei QEMU linksbündig mit
    /// Leerzeichen aufgefüllt); nicht-ASCII fällt auf die leere Zeichen.
    pub fn modell(&self) -> &str {
        let stuecke = &self.rohbild_modell[..self.laenge_modell];
        core::str::from_utf8(stuecke).unwrap_or("")
    }
}

/// Der gepollte AHCI-Host an einer [`Geraet`]-Naht.
pub struct Steuerwerk<'g, G: Geraet + ?Sized> {
    geraet: &'g mut G,
    scheibe: Option<Scheibe>,
    /// Port des gewählten Laufwerks; nur dessen Engines laufen.
    port: u32,
    /// Physische Adressen der Dauergebäude.
    kommando_liste: u64,
    fis_puffer: u64,
    /// Seiten der Kommando-Tabellen (4 × 4 KiB = 32 Plätze à 1 KiB).
    tabellen: [u64; TABELLEN_SEITEN],
    /// Adressen des Datenfensters (einzeln, nicht zusammenhängend).
    fenster: [u64; FENSTER_SEITEN],
    /// Rotierender Datenplatz (0..DATEN_PLATZE-1).
    platz_drehung: u8,
}

impl<'g, G: Geraet + ?Sized> Steuerwerk<'g, G> {
    /// Fährt die Steuerung hoch, sucht das Laufwerk und besucht es.
    /// Danach sind [`lies`](Self::lies) und [`schreibe`](Self::schreibe)
    /// bereit; schlägt ein Schritt fehl, ist nichts halbbetrieben —
    /// der Fehler nennt die Stelle, und es wird nichts nachgebessert.
    pub fn anschalten(geraet: &'g mut G) -> Result<Self, Fehler> {
        let mut this = Self {
            geraet,
            scheibe: None,
            port: 0,
            kommando_liste: 0,
            fis_puffer: 0,
            tabellen: [0; TABELLEN_SEITEN],
            fenster: [0; FENSTER_SEITEN],
            platz_drehung: 0,
        };
        this.hochfahren()?;
        Ok(this)
    }

    /// Die besuchte Scheibe, sobald [`anschalten`](Self::anschalten)
    /// gelungen ist.
    pub fn scheibe(&self) -> Option<&Scheibe> {
        self.scheibe.as_ref()
    }

    /// Zugriff auf die Naht — für Prüffelder der Tests und für die
    /// Kernel-Harz, das die Uhr und Seiten nachführen muss.
    pub fn geraet(&mut self) -> &mut G {
        self.geraet
    }

    /* ---------------- Anschalten ---------------- */

    fn hochfahren(&mut self) -> Result<(), Fehler> {
        // 1. CAP: AHCI-Modus und SATA-Generation — ohne beides ist der
        //    Registerblock kein SATA-Pfad (fail-closed, §17).
        let kap = self.reg(regs::CAP);
        if kap & regs::CAP_NUR_AHCI == 0 || (kap >> regs::CAP_SCHNELL_SHIFT) & 0xf == 0 {
            return Err(Fehler::RasterUnbekannt);
        }
        let platze = (((kap >> regs::CAP_PLATZE_SHIFT) & 0x1f) + 1).min(32);
        if platze <= u32::from(DATEN_PLATZE) {
            // Ohne den freien IDENTIFY-Platz (31) nebst mindestens einem
            // Datenplatz trägt die Slots-Planung nicht.
            return Err(Fehler::RasterUnbekannt);
        }
        let fassung = self.reg(regs::VS);

        // 2. GHC-Reset: Bit 0 setzen und seine Selbstlöschung abwarten;
        //    danach GHC = AE, damit der AHCI-Modus endgültig gilt.
        let ghc = self.reg(regs::GHC);
        self.reg_set(regs::GHC, ghc | regs::GHC_RESET);
        let anfang = self.millis();
        loop {
            if self.reg(regs::GHC) & regs::GHC_RESET == 0 {
                break;
            }
            if self.millis().wrapping_sub(anfang) > BUDGET_RESET_MS {
                return Err(Fehler::ResetHaeltNicht);
            }
        }
        self.reg_set(regs::GHC, regs::GHC_AE);

        // 3. Dauergebäude. Die Naht liefert Seiten nullgefüllt; die
        //    Kommando-Liste wird zusätzlich ausdrücklich nullisiert,
        //    damit kein Alt-Kopf je als Befehl gelesen werden kann.
        self.kommando_liste = self.seite()?;
        self.fis_puffer = self.seite()?;
        for i in 0..TABELLEN_SEITEN {
            self.tabellen[i] = self.seite()?;
        }
        for i in 0..FENSTER_SEITEN {
            self.fenster[i] = self.seite()?;
        }
        self.anauf_schreiben(self.kommando_liste, &[0u8; 1024]);

        // 4. Port-Suche, 5. IDENTIFY.
        self.port_suchen()?;
        self.scheibe = Some(self.besuchen(fassung)?);
        Ok(())
    }

    /// Läuft die implementierten Ports ab und wählt den ersten mit
    /// Platten-Signatur. Untersucht wird je Port durch Anhalten,
    /// Adressieren und Anlassen (FRE|ST); das dabei eingetroffene
    /// erste D2H-FIS hebt PxSIG.
    fn port_suchen(&mut self) -> Result<(), Fehler> {
        let pi = self.reg(regs::PI);
        if pi == 0 {
            return Err(Fehler::KeinGeraet);
        }
        let mut befund: Option<u32> = None; // fremde Signatur gemerkt
        for port in 0..32u32 {
            if pi & (1 << port) == 0 {
                continue;
            }
            self.port_anhalten(port)?;
            self.port_adressieren(port)?;
            self.port_anlassen(port)?;
            // libata `ata_phys_link_offline`: klassifiziert nur, wer online
            // ist — QEMU (`AHCI_PORT_REG_SCR_STAT`) meldet am leeren Port
            // SStatus 0 (DET-Feld 3:0 != 3) und lässt PxSIG auf dem
            // Resetwert 0xFFFF_FFFF stehen. Ohne diesen Filter gälte ein
            // leerer Port als „fremde Signatur"; mit ihm nennt ihn der
            // Treiber, was er ist: kein Gerät.
            let anfang = self.millis();
            loop {
                if self.port_reg(port, regs::PORT_SSTS) & 0xf == 0x3 {
                    break;
                }
                if self.millis().wrapping_sub(anfang) > BUDGET_DET_MS {
                    break;
                }
            }
            if self.port_reg(port, regs::PORT_SSTS) & 0xf != 0x3 {
                // Link bleibt offline — leerer Port, nächster Kandidat.
                self.port_anhalten(port)?;
                continue;
            }
            let signatur = self.port_reg(port, regs::PORT_SIG);
            if signatur == regs::SIG_PLATTE {
                // Der gefundene Port bleibt an; Störschleier reinigen.
                self.port_reg_set(port, regs::PORT_IS, u32::MAX);
                self.port_reg_set(port, regs::PORT_SERR, u32::MAX);
                self.port = port;
                return Ok(());
            }
            if signatur != 0 && signatur != 0xffff_ffff && befund.is_none() {
                befund = Some(signatur);
            }
            // untersuchter Port wieder einfrieren, dann Nächster
            self.port_anhalten(port)?;
        }
        Err(match befund {
            Some(signatur) => Fehler::FremdeSignatur(signatur),
            None => Fehler::KeinGeraet,
        })
    }

    /// ST und FRE klar schreiben, bis die Read-only-Felder eingefroren
    /// haben (QEMU: `ahci_unmap_*`; AHCI: Freeze).
    fn port_anhalten(&mut self, port: u32) -> Result<(), Fehler> {
        let cmd = self.port_reg(port, regs::PORT_CMD);
        self.port_reg_set(
            port,
            regs::PORT_CMD,
            cmd & !(regs::PORT_CMD_START | regs::PORT_CMD_FIS_RX),
        );
        for _ in 0..GEDULD_MMIO {
            let c = self.port_reg(port, regs::PORT_CMD);
            if c & (regs::PORT_CMD_START | regs::PORT_CMD_LIST_ON | regs::PORT_CMD_FIS_ON) == 0 {
                return Ok(());
            }
        }
        Err(Fehler::StartVerweigert("Anhalten"))
    }

    /// Kommando-Liste und FIS-Puffer eintragen, Störungen reinigen.
    fn port_adressieren(&mut self, port: u32) -> Result<(), Fehler> {
        self.port_reg_set(port, regs::PORT_CLB, self.kommando_liste as u32);
        self.port_reg_set(port, regs::PORT_CLBU, (self.kommando_liste >> 32) as u32);
        self.port_reg_set(port, regs::PORT_FB, self.fis_puffer as u32);
        self.port_reg_set(port, regs::PORT_FBU, (self.fis_puffer >> 32) as u32);
        self.port_reg_set(port, regs::PORT_IE, 0);
        self.port_reg_set(port, regs::PORT_IS, u32::MAX);
        self.port_reg_set(port, regs::PORT_SERR, u32::MAX);
        Ok(())
    }

    /// FRE|ST setzen und die Read-only-Bits LIST_ON/FIS_ON zurücklesen —
    /// glauben ist keine Prüfung (wie bei `rossusb`).
    fn port_anlassen(&mut self, port: u32) -> Result<(), Fehler> {
        let alt = self.port_reg(port, regs::PORT_CMD);
        let neu = (alt | regs::PORT_CMD_FIS_RX | regs::PORT_CMD_START) & !regs::PORT_CMD_RO_MASK;
        self.port_reg_set(port, regs::PORT_CMD, neu);
        let mut liste = false;
        let mut fis = false;
        for _ in 0..GEDULD_MMIO {
            let c = self.port_reg(port, regs::PORT_CMD);
            liste |= c & regs::PORT_CMD_LIST_ON != 0;
            fis |= c & regs::PORT_CMD_FIS_ON != 0;
            if liste && fis {
                return Ok(());
            }
        }
        Err(Fehler::StartVerweigert(if fis {
            "Command-Liste"
        } else {
            "FIS-Empfang"
        }))
    }

    /* ---------------- IDENTIFY ---------------- */

    fn besuchen(&mut self, fassung: u32) -> Result<Scheibe, Fehler> {
        // FIS: Register-H2D, UPDATE_COMMAND, IDENTIFY; Meister,
        // Sektorzähler 1 (konventionell). QEMU liest IDENTIFY ohne LBA.
        let mut fis = [0u8; 64];
        fis[0] = regs::FIS_TYP_H2D;
        fis[1] = regs::FIS_BEFEHL_UPDATE;
        fis[2] = regs::ATA_IDENTIFY;
        fis[7] = 0xa0;
        fis[12] = 1;
        let eintrag = [(self.fenster[0], 512u32)];
        self.befehl(VERWEIS_PLATZ, "IDENTIFY", false, &fis, &eintrag)?;

        let mut bild = [0u8; 512];
        self.auf_lesen(self.fenster[0], &mut bild);
        // LBA48-Kapazität: Wort 100..103 = 64 Sektoren little-endian
        // (QEMU `ide_identify`: put_le16(p+100..103, nb_sectors >> ...)).
        let brocken: [u8; 8] = bild[200..208].try_into().expect("8 Bytes ab 200");
        let kapazitaet = u64::from_le_bytes(brocken);
        if kapazitaet == 0 {
            return Err(Fehler::Grenze("IDENTIFY ohne LBA48-Kapazitaet"));
        }
        // Modell: Wort 27..46 = Bytes 54..93. ATA-Woerter liegen
        // wortweise little-endian auf dem Medium — ASCII entsteht erst
        // nach dem Byte-Tausch je Paar (Linux `ata_id_c_string`, EDK2
        // ebenso; QEMU `padstr` schreibt genau dieses Bild).
        let mut rohbild = [0u8; 40];
        rohbild.copy_from_slice(&bild[54..94]);
        for paar in rohbild.as_chunks_mut::<2>().0 {
            paar.swap(0, 1);
        }
        let mut laenge = 40;
        while laenge > 0 && (rohbild[laenge - 1] == b' ' || rohbild[laenge - 1] == 0) {
            laenge -= 1;
        }
        Ok(Scheibe {
            port: self.port,
            kapazitaet,
            fassung,
            rohbild_modell: rohbild,
            laenge_modell: laenge,
        })
    }

    /* ---------------- Blockpfad ---------------- */

    /// Liest `ziel.len()` Bytes ab Sektor `lba`; die Länge muss ein
    /// Vielfaches der Sektorgröße sein. Größere Puffer zerteilt der
    /// Treiber in Befehle zu [`MAX_SEKTOREN_PRO_BEFEHL`] Sektoren;
    /// scheitert einer, kann `ziel` bereits teilweise gefüllt sein —
    /// der Aufrufer verwirft ihn (fail-closed, nichts wird nachgelegt).
    pub fn lies(&mut self, lba: u64, ziel: &mut [u8]) -> Result<(), Fehler> {
        self.bereich_pruefen(lba, ziel.len())?;
        let mut geschafft = 0usize;
        while geschafft < ziel.len() {
            let n = (ziel.len() - geschafft).min(MAX_SEKTOREN_PRO_BEFEHL * SEKTOR_GROESSE);
            let anfang = lba + (geschafft / SEKTOR_GROESSE) as u64;
            self.uebertrage(regs::ATA_LESE_DMA48, anfang, n)?;
            let ende = geschafft + n;
            self.fenster_aufnehmen(&mut ziel[geschafft..ende]);
            geschafft = ende;
        }
        Ok(())
    }

    /// Schreibt `daten` ab Sektor `lba`; Länge wie bei
    /// [`lies`](Self::lies).
    pub fn schreibe(&mut self, lba: u64, daten: &[u8]) -> Result<(), Fehler> {
        self.bereich_pruefen(lba, daten.len())?;
        let mut versorgt = 0usize;
        while versorgt < daten.len() {
            let n = (daten.len() - versorgt).min(MAX_SEKTOREN_PRO_BEFEHL * SEKTOR_GROESSE);
            let anfang = lba + (versorgt / SEKTOR_GROESSE) as u64;
            self.fenster_fuellen(&daten[versorgt..versorgt + n]);
            self.uebertrage(regs::ATA_SCHREIB_DMA48, anfang, n)?;
            versorgt += n;
        }
        Ok(())
    }

    /// §17: nur volle Sektoren innerhalb der besuchten Kapazität.
    fn bereich_pruefen(&self, lba: u64, laenge: usize) -> Result<(), Fehler> {
        let scheibe = self
            .scheibe
            .as_ref()
            .ok_or(Fehler::Grenze("ohne besuchte Scheibe"))?;
        if laenge == 0 {
            return Err(Fehler::Grenze("leerer Puffer"));
        }
        if !laenge.is_multiple_of(SEKTOR_GROESSE) {
            return Err(Fehler::Grenze("Laenge kein Vielfaches von 512"));
        }
        let sekunden = (laenge / SEKTOR_GROESSE) as u64;
        let ende = lba
            .checked_add(sekunden)
            .ok_or(Fehler::Grenze("Sektorbereich ueber u64"))?;
        if ende > scheibe.kapazitaet {
            return Err(Fehler::Grenze("Sektorbereich ueber Plattenende"));
        }
        Ok(())
    }

    /// Ein LBA48-DMA-Befehl über das Datenfenster: PRDT-Eintrag je
    /// Fensterseite, Zähler = Sektorzahl. Die Richtung entscheidet der
    /// Opcode; das Write-Bit des Kopfes (Speicher → Gerät) steht nur
    /// bei Schreibbefehlen.
    fn uebertrage(&mut self, opcode: u8, lba: u64, byte: usize) -> Result<(), Fehler> {
        let platz = self.platz_weiter();
        let sekunden = byte / SEKTOR_GROESSE;
        let seitenzahl = byte.div_ceil(4096);
        let mut fis = [0u8; 64];
        fis[0] = regs::FIS_TYP_H2D;
        fis[1] = regs::FIS_BEFEHL_UPDATE;
        fis[2] = opcode;
        // LBA48-Feldverteilung nach libata (`ata_tf_to_fis`): Unterhalb
        // 2^24 steht alles in Bytes 4..6, Bytes 8..11 tragen die oberen
        // 28 Bits um 28 verschoben — nicht um 24, wie es auf den ersten
        // Blick liegt. QEMU (`ahci_write_fis_h2d`) liest genau so.
        fis[4] = lba as u8;
        fis[5] = (lba >> 8) as u8;
        fis[6] = (lba >> 16) as u8;
        fis[7] = 0xe0 | ((lba >> 24) & 0x0f) as u8; // LBA48, Meister, LBA[27:24]
        fis[8] = (lba >> 28) as u8;
        fis[9] = (lba >> 36) as u8;
        fis[10] = (lba >> 44) as u8;
        fis[11] = ((lba >> 52) & 0x0f) as u8;
        fis[12] = sekunden as u8;
        fis[13] = (sekunden >> 8) as u8;
        let mut eintraege = [(0u64, 0u32); FENSTER_SEITEN];
        for (i, eintrag) in eintraege[..seitenzahl].iter_mut().enumerate() {
            let rest = byte - i * 4096;
            *eintrag = (self.fenster[i], rest.min(4096) as u32);
        }
        self.befehl(
            platz,
            ort_fuer(opcode),
            opcode == regs::ATA_SCHREIB_DMA48,
            &fis,
            &eintraege[..seitenzahl],
        )
    }

    /// Datenfenster → Zielpuffer (Lesetransfer).
    fn fenster_aufnehmen(&mut self, ziel: &mut [u8]) {
        for (i, stueck) in ziel.chunks_mut(4096).enumerate() {
            self.auf_lesen(self.fenster[i], stueck);
        }
    }

    /// Datenpuffer → Datenfenster (Schreibtransfer).
    fn fenster_fuellen(&mut self, daten: &[u8]) {
        for (i, stueck) in daten.chunks(4096).enumerate() {
            self.anauf_schreiben(self.fenster[i], stueck);
        }
    }

    fn platz_weiter(&mut self) -> u8 {
        let platz = self.platz_drehung % DATEN_PLATZE;
        self.platz_drehung = self.platz_drehung.wrapping_add(1);
        platz
    }

    /* ---------------- Befehlskern ---------------- */

    /// Füllt Kommando-Tabelle und -Kopf des Platzes, bewaffnet PxCI und
    /// pollt bis Abschluss, ATA-Fehler, Busstörung oder Zeitablauf.
    fn befehl(
        &mut self,
        platz: u8,
        ort: &'static str,
        zum_geraet: bool,
        fis: &[u8; 64],
        eintraege: &[(u64, u32)],
    ) -> Result<(), Fehler> {
        let tabelle = self.tabelle(platz);
        // Kommando-Tabelle: FIS bei +0, PRDT bei +128.
        self.anauf_schreiben(tabelle, fis);
        let mut prdt = [0u8; 16 * FENSTER_SEITEN];
        for (i, (adr, groesse)) in eintraege.iter().enumerate() {
            let b = &mut prdt[i * 16..i * 16 + 16];
            b[0..4].copy_from_slice(&(*adr as u32).to_le_bytes());
            b[4..8].copy_from_slice(&((*adr >> 32) as u32).to_le_bytes());
            b[8..12].copy_from_slice(&0u32.to_le_bytes());
            // Größe 0-basiert, Bit 31 = Unterbrechung bei Abschluss
            // (QEMU `prdt_tbl_entry_size`: (flags & 0x3fffff) + 1).
            let merkmal = (groesse - 1) | (1 << 31);
            b[12..16].copy_from_slice(&merkmal.to_le_bytes());
        }
        self.anauf_schreiben(tabelle + 128, &prdt[..eintraege.len() * 16]);

        // Kopf (32 B) am Platz der Kommando-Liste: opts = C-Feld 16
        // (FIS-Wörter), Bit 6 = Speicher -> Geraet bei Schreibbefehlen,
        // [31:16] = Zahl der PRDT-Einträge.
        let opts = 16u32 | if zum_geraet { 1 << 6 } else { 0 } | ((eintraege.len() as u32) << 16);
        let mut kopf = [0u8; 32];
        kopf[0..4].copy_from_slice(&opts.to_le_bytes());
        kopf[8..12].copy_from_slice(&((tabelle & 0xffff_ffff) as u32).to_le_bytes());
        kopf[12..16].copy_from_slice(&((tabelle >> 32) as u32).to_le_bytes());
        self.anauf_schreiben(self.kommando_liste + u64::from(platz) * 32, &kopf);

        // Gerät bereit? BSY/DRQ müssen vor der Bewaffnung klar sein —
        // QEMU (`handle_cmd`) verwirft sonst stillschweigend.
        let anfang = self.millis();
        loop {
            let tfd = self.port_reg(self.port, regs::PORT_TFD);
            if tfd & 0xff & u32::from(regs::ATA_BSY | regs::ATA_DRQ) == 0 {
                break;
            }
            if self.millis().wrapping_sub(anfang) > BUDGET_BEREIT_MS {
                return Err(Fehler::GeratNichtBereit(ort));
            }
        }

        self.port_reg_set(self.port, regs::PORT_CI, 1 << platz);

        let anfang = self.millis();
        loop {
            let stoerung = self.port_reg(self.port, regs::PORT_IS);
            if stoerung & regs::PORT_IS_FATAL != 0 {
                self.port_reg_set(self.port, regs::PORT_IS, stoerung);
                // Nach QEMUs Vorbild bleibt der bose Platz in PxCI
                // stehen (`ahci_clear_cmd_issue` loescht nur bei
                // sauberem Status) — ohne Anhalten wuerde jeder neue
                // Befehl ihn erneut ausfuehren. Mit START faellt auch
                // cmd_issue (QEMU `ahci_port_write`), also: anhalten,
                // neu anlassen. Gelingt das Anlassen nicht, meldet den
                // naechsten Befehl sein Zeitablauf — benannt bleibt
                // auch das; der Bus-Fehler hier hat Vorrang.
                let _ = self.port_anhalten(self.port);
                let _ = self.port_anlassen(self.port);
                return Err(Fehler::Bus(ort, stoerung));
            }
            let anlass = self.port_reg(self.port, regs::PORT_CI);
            if anlass & (1 << platz) == 0 {
                self.port_reg_set(self.port, regs::PORT_IS, u32::MAX);
                self.port_reg_set(self.port, regs::PORT_SERR, u32::MAX);
                let tfd = self.port_reg(self.port, regs::PORT_TFD);
                let status = (tfd & 0xff) as u8;
                let fehler = (tfd >> 8) as u8;
                if status & regs::ATA_ERR != 0 {
                    return Err(Fehler::Ata(ort, fehler, status));
                }
                return Ok(());
            }
            if self.millis().wrapping_sub(anfang) > BUDGET_BEFEHL_MS {
                return Err(Fehler::Zeitablauf(ort));
            }
        }
    }

    /// Physikalische Adresse der Kommando-Tabelle eines Platzes: die
    /// Plätze liegen à 1 KiB auf [`TABELLEN_SEITEN`] Einzel-Seiten.
    fn tabelle(&self, platz: u8) -> u64 {
        let linear = u64::from(platz) * TABELLEN_STRICH;
        self.tabellen[(linear / 4096) as usize] + linear % 4096
    }

    /* ---------------- Naht-Kurzformen ---------------- */

    fn reg(&mut self, off: u32) -> u32 {
        self.geraet.reg_lesen(off)
    }
    fn reg_set(&mut self, off: u32, wert: u32) {
        self.geraet.reg_schreiben(off, wert);
    }
    fn port_reg(&mut self, port: u32, off: u32) -> u32 {
        self.reg(regs::PORT_BASIS + port * regs::PORT_STRIDE + off)
    }
    fn port_reg_set(&mut self, port: u32, off: u32, wert: u32) {
        let o = regs::PORT_BASIS + port * regs::PORT_STRIDE + off;
        self.reg_set(o, wert);
    }

    /// Bytes an eine Controller-Adresse schreiben — seitensprungsicher:
    /// die Naht gibt Einzel-Seiten heraus, deren Nachbarn nicht
    /// zusammenhängen müssen, deshalb wird an Seitengrenzen gehalten.
    /// Der Halt kostet nichts und schützt vor Löchern im Blatt.
    fn anauf_schreiben(&mut self, adr: u64, quelle: &[u8]) {
        let mut versorgt = 0usize;
        let mut zeiger = adr;
        while versorgt < quelle.len() {
            let bis_seite = 4096 - (zeiger % 4096) as usize;
            let n = (quelle.len() - versorgt).min(bis_seite);
            self.geraet
                .phys_schreiben(zeiger, &quelle[versorgt..versorgt + n]);
            versorgt += n;
            zeiger += n as u64;
        }
    }

    /// Bytes von einer Controller-Adresse lesen, seitensprungsicher.
    fn auf_lesen(&mut self, adr: u64, ziel: &mut [u8]) {
        let mut geschafft = 0usize;
        let mut zeiger = adr;
        while geschafft < ziel.len() {
            let bis_seite = 4096 - (zeiger % 4096) as usize;
            let n = (ziel.len() - geschafft).min(bis_seite);
            self.geraet
                .phys_lesen(zeiger, &mut ziel[geschafft..geschafft + n]);
            geschafft += n;
            zeiger += n as u64;
        }
    }
    fn seite(&mut self) -> Result<u64, Fehler> {
        self.geraet.seite_allozieren()
    }
    fn millis(&mut self) -> u64 {
        self.geraet.millis()
    }
}

/// Ort eines ATA-Befehls für die Fehlerbenennung.
fn ort_fuer(opcode: u8) -> &'static str {
    match opcode {
        regs::ATA_IDENTIFY => "IDENTIFY",
        regs::ATA_LESE_DMA48 => "READ DMA EXT",
        regs::ATA_SCHREIB_DMA48 => "WRITE DMA EXT",
        _ => "ATA-Befehl",
    }
}
