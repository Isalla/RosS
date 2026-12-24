//! Gast-Tonweg (M6-3): ein **virtio-Sound-Gerät** als Nachbau nach der
//! virtio-1.0-Norm (modern, nicht Legacy) — der Gast sieht exakt das Gerät,
//! das dieses Modul beschreibt, kein QEMU-Halten.
//!
//! Der Wirt (Kernel) führt die Ein/Aus-Anweisungen aus und ruft bei jedem
//! abgefangenen Port [`VirtioTon::pio`] auf. Das Gerät **kennt kein
//! `unsafe`** und keinen Zeiger in den Gastspeicher: jeder Lese-/Schreibzugriff
//! läuft über das Merkmal [`Speicher`], das der Wirt mit einer 1:1-Abbildung
//! (Gast-Physik = Wirt-Physik) legt und die Host-Tests mit einem `Vec`-RAM.
//!
//! Kein Interrupt, kein MSI: **jede Queue wird synchron im PIO-Ausstieg
//! abgearbeitet**, ehe die `out` des Gastes zurückkehrt; der Gast treibt die
//! benutzte Liste durch Lesen an (gleicher Kern — Kohärenz ohne Fintel).
//!
//! Das Wort ist die Festlegung in `docs/22` (§M6-3). Kurzfassung des Vertrags:
//!
//! * PCI: Slot 11, Funktion 0, Bus 0; Vendor `0x1AF4`, Device `0x1059`
//!   (virtio-sound, non-transitional), Header-Typ 0, Cap-Zeiger `0x34`.
//! * Konfigurationszugriff über `0xCF8`/`0xCFC–0xCFF`; fremde Ziele lesen
//!   `0xFF`, BAR-Schreibungen werden verworfen (die BAR-IO-Welt ist fest).
//! * Cap-Kette bei `0x40` auf **BAR 4** (Typ IO): Common (Typ 1) `0x0000`
//!   /Länge `0x100`, Notify (Typ 2) `0x0100`/Länge `0x100`/Multiplikator `4`,
//!   Device (Typ 4) `0x0200`/Länge `0x40`; **kein** ISR-Cap.
//! * IO-Tore (relativ zur festen Basis `0x6000`): Common `0x6000`,
//!   Notify `0x6100` (`adresse = basis + notify_off * 4`), Geräte-Cfg
//!   `0x6200`. Ross fängt das ganze Tor `0x6000–0x623F` ab.
//! * Queues: `num_queues = 2` — Queue 0 **controlq**, Queue 1 **txq**;
//!   Split-Ring, Größe ≤ 8. Steuer-Antwort = 12 B (`code`-Echo,
//!   `status.code`, `reason`); `txq`-Brief = Kopf 12 B + PCM (`i16` mono) +
//!   Status 4 B (`latency_bytes = 0`).

extern crate alloc;
use alloc::vec::Vec;

/// PCI-Slot, an dem Ross' Gerät sitzt (Bus 0, Funktion 0).
pub const SLOT: u32 = 11;
pub const VENDOR: u16 = 0x1AF4;
pub const DEVICE: u16 = 0x1059;

/// PCI-Konfigurationsmechanismus (altes CF8/CFC-Portal).
pub const PORT_CF8: u16 = 0x0CF8;
pub const PORT_CFC: u16 = 0x0CFC;

/// Feste BAR-IO-Welt. Common/Notify/Geräte-Cfg liegen relativ dazu.
pub const IO_BASIS: u16 = 0x6000;
pub const NOTIFY_BASIS: u16 = 0x6100;
pub const CFG_BASIS: u16 = 0x6200;
/// M6-3b: die Grundlage des Geraete-Fensters im Gast-Adressraum. Der
/// Blob spricht Common/Notify/Geraete-Cfg nicht als E/A an, sondern als
/// MMIO: `mov` auf `GERAET_BASIS + (port - IO_BASIS)` — die EPT laesst
/// diese 2-MiB-Stufe unbelegt, jede Berührung ist ein Ausstieg Grund 48,
/// den der Handler in die Portzahlen dieses Moduls zurueckrechnet
/// (docs/22 §M6-3). So haengt das Geraet an keiner Gnad der IO-Bitmap:
/// die ist Wunsch, kein Recht — und wo sie faellt, bleibt der Weg zum
/// Geraet doch der einzig vorhandene.
pub const GERAET_BASIS: u64 = 0xE000_0000;
/// Groesse des MMIO-Fensters: Common 0x100 + Notify 0x100 + Cfg 0x40.
pub const GERAET_LEN: u64 = 0x240;
/// Notify-Multiplikator (aus dem Notify-Cap, hier fest `4`).
pub const NOTIFY_MULT: u16 = 4;

/// Steuer-Codes der PCM-Familie (virtio-sound §5.4). Ross versteht sie alle
/// mit `OK`; alles andere beantwortet er mit `NOT_SUPP`.
pub const PCM_INFO: u32 = 0x0100;
pub const PCM_SET_PARAMS: u32 = 0x0101;
pub const PCM_START: u32 = 0x0104;
const PCM_OBER: u32 = 0x0105;

/// Antwort-Status (virtio-sound §5.4.1).
pub const S_OK: u32 = 0;
pub const S_BAD_MSG: u32 = 1;
pub const S_NOT_SUPP: u32 = 2;

/// Geräte-Status-Bits (virtio 1.x §2.1).
pub const ST_ACK: u8 = 1;
pub const ST_DRIVER: u8 = 2;
pub const ST_DRIVER_OK: u8 = 4;
pub const ST_FEATURES_OK: u8 = 8;
pub const ST_FAILED: u8 = 128;

/// Descriptor-Flags (Split-Ring, virtio 1.x §2.6).
const F_NAECHST: u16 = 1;
const F_SCHREIBBAR: u16 = 2;

/// Kopf-Länge eines `txq`-Briefs (`stream_id`/`period_id`/`buffer_id`),
/// sowie die Status-Länge am Ende (nur `latency_bytes`, 4 B).
const TX_KOPF: u32 = 12;
const TX_STATUS: u32 = 4;
/// Steuer-Antwort: `code`-Echo + `status.code` + `reason` = 12 B.
const CTRL_ANTWORT: u32 = 12;

/// Obergrenze des gesammelten Gast-PCMs (2 × 9600 Proben à 2 B mit Raum).
pub const TON_KAPPE: usize = 0x8000;
/// Gerätezusage (Modulvertrag): eine Schlange hat höchstens diese Größe.
/// Ein Gast, der mehr anschreibt, bekommt die Abweisung — die Ring- und
/// Kettenkappen des Geräts rechnen mit diesem Deckel (M6-5-Audit).
pub const SCHLANGEN_KAPPE: u16 = 8;

/// Der Gastspeicher, wie der Wirt ihn sieht: 1:1, Gast-Physik = Wirt-Physik.
/// Ein Zugriff außerhalb des zugänglichen Bereichs schlägt fehl (`false`) und
/// wird nie zu einer Panik — das Gerät bricht die Kettenprüfung dann ab.
pub trait Speicher {
    /// Liest `ziel.len()` Bytes ab Gast-Physikalischer Adresse `gpa`.
    fn lese(&self, gpa: u64, ziel: &mut [u8]) -> bool;
    /// Schreibt `quelle` ab `gpa`.
    fn schreibe(&mut self, gpa: u64, quelle: &[u8]) -> bool;
}

/// Der Zustand einer Split-Ring-Schlange.
#[derive(Clone, Copy)]
struct Schlange {
    desc: u64,
    treiber: u64, // Avail-Ring
    geraet: u64,  // Used-Ring
    groesse: u16,
    enable: u16, // queue_enable (16 Bit; `scharf` = enable != 0)
    scharf: bool,
    /// Freilaufender Zähler der verarbeiteten Avail-Einträge.
    einlass: u16,
    /// Freilaufender Zähler der geschriebenen Used-Einträge.
    benutzt: u16,
}

impl Schlange {
    const fn leer() -> Self {
        Schlange {
            desc: 0,
            treiber: 0,
            geraet: 0,
            groesse: 0,
            enable: 0,
            scharf: false,
            einlass: 0,
            benutzt: 0,
        }
    }
}

/// Das virtuelle Gerät. Genau ein Exemplar lebt im Wirt; der Kernel reicht
/// bei jedem PIO-Ausstieg den Gastspeicher durch.
pub struct VirtioTon {
    /// Zuletzt geschriebener CF8-Index.
    cf8: u32,
    /// Das 256-Byte-Konfigurationsbild von Slot 11 (read-only, BAR fest).
    konfig: [u8; 256],

    // Common-Cfg.
    merkmal_wahl: u32,    // device_feature_select
    treiber_merkmal: u32, // driver_feature_select
    treiber_wert: u32,    // driver_feature (vom Gast gesetzt)
    status: u8,
    schlange_wahl: u16,
    schlangen: [Schlange; 2],

    // Zähler für den Beweis im Laufblock.
    pub ctrl_anzahl: u32,
    pub tx_anzahl: u32,
    pub letzter_ctrl: u32,
    pub letzter_status: u32,
    /// Größte vom Gast gemeldete Schlangengröße (Kontrolle ≤ 8).
    pub groesste_schlange: u16,

    /// Der empfangene PCM-Strom (`i16` mono), nach dem Gastlauf ablesbar.
    ton: Vec<u8>,
}

impl VirtioTon {
    /// Baut das Gerät mit dem festen Konfigurationsbild.
    pub fn neu() -> Self {
        let mut ger = VirtioTon {
            cf8: 0,
            konfig: [0; 256],
            merkmal_wahl: 0,
            treiber_merkmal: 0,
            treiber_wert: 0,
            status: 0,
            schlange_wahl: 0,
            schlangen: [Schlange::leer(), Schlange::leer()],
            ctrl_anzahl: 0,
            tx_anzahl: 0,
            letzter_ctrl: 0,
            letzter_status: 0,
            groesste_schlange: 0,
            ton: Vec::new(),
        };
        ger.bild_bauen();
        ger
    }

    /// Das Konfigurationsbild: Kennungen, Klassen, BAR 4 = IO-Basis, Cap-Zeiger
    /// und die dreiteilige Cap-Kette bei `0x40` (Common, Notify, Geräte-Cfg).
    fn bild_bauen(&mut self) {
        let k = &mut self.konfig;
        setz16(k, 0x00, VENDOR);
        setz16(k, 0x02, DEVICE);
        setz16(k, 0x04, 0x0001); // Befehl: IO-Raum an
        setz16(k, 0x06, 0x0010); // Status: Cap-Liste vorhanden
        k[0x08] = 0x01; // Revision
        k[0x09] = 0x80; // Prog-IF
        k[0x0A] = 0x01; // Unterklasse: Audio
        k[0x0B] = 0x04; // Klasse: Multimedia
        k[0x0E] = 0x00; // Header-Typ 0
                        // BAR 4 (0x20): IO-Basis | IO-Bit; die übrigen BARs bleiben 0.
        setz32(k, 0x20, IO_BASIS as u32 | 1);
        k[0x34] = 0x40; // Cap-Zeiger
        k[0x3C] = 0x00; // Interrupt-Pin: keins

        // Common-Cap (Typ 1) bei 0x40, Länge 0x10, BAR 4, Versatz 0, Länge 0x100.
        cap(k, 0x40, 0x50, 1, 0x0000, 0x0100);
        // Notify-Cap (Typ 2) bei 0x50, folgt Common, + Multiplikator 4.
        cap(k, 0x50, 0x70, 2, 0x0100, 0x0100);
        setz32(k, 0x60, NOTIFY_MULT as u32);
        // Geräte-Cap (Typ 4) bei 0x70, Kettenende (weiter 0), Versatz 0x200.
        cap(k, 0x70, 0x00, 4, 0x0200, 0x0040);
    }

    /// Ist `cf8` auf uns gerichtet (Bus 0, Slot 11, Funktion 0, Zugriff aktiv)?
    fn ziel_sind_wir(cf8: u32) -> bool {
        let aktiv = (cf8 >> 31) & 1 == 1;
        let bus = (cf8 >> 16) & 0xFF;
        let slot = (cf8 >> 11) & 0x1F;
        aktiv && bus == 0 && slot == SLOT && fnr(cf8) == 0
    }

    /// MMIO-Abfertigung des Geraetefensters (M6-3b, docs/22 §M6-3): der
    /// Kernel ruft dies bei jeder EPT-Verletzung (Grund 48). `adresse` ist
    /// die ausgestiegene Gast-Adresse eines 32-Bit-Zugriffs; das Fenster
    /// bildet `GERAET_BASIS + n` auf Port `IO_BASIS + n` — Common, Notify
    /// und Geraete-Cfg sprechen dieselbe Protokollmaschine wie eh und je.
    /// Ein Zugriff, der nicht ganz im Fenster liegt oder nicht auf einer
    /// Wortgrenze steht, wird `None`: Ross erraet keine Zugriffe, er haelt
    /// an. Rueckgabe ist der Lesewert (bei Ausgaben `0`); der Kernel legt
    /// ihn ganz in RAX (32-Bit-Regel: obere Haelft weg).
    pub fn mmio(
        &mut self,
        m: &mut impl Speicher,
        adresse: u64,
        ist_in: bool,
        wert: u32,
    ) -> Option<u64> {
        let ort = adresse.checked_sub(GERAET_BASIS)?;
        // Nur die Wortbreite des Blob-Zugriffs (4 Byte) zaehlt; ein voll-
        // staendiges Wort im Fenster ist erlaubt, auch schief (die Common-
        // Cfg-Felder liegen nicht auf 4-Byte-Grenzen — der Blob packt z. B.
        // queue_select und queue_size in EINEN Schrieb bei Versatz 0x16).
        if ort + 4 > GERAET_LEN {
            return None;
        }
        Some(self.pio(m, IO_BASIS + ort as u16, 4, ist_in, u64::from(wert)))
    }

    /// Ein/Aus-Abfertigung: der Kernel ruft dies für jeden Port, den die
    /// IO-Bitmap fängt. `laenge` ist 1/2/4/8 (Größe der Anweisung). Rückgabe
    /// ist der Lesewert (bei Ausgaben `0`); der Wirt merge`t ihn größenrichtig
    /// in das Gast-RAX. Ein Notify auf die Notify-Tore verarbeitet die
    /// Schlange **sofort** (kein Interrupt).
    pub fn pio(
        &mut self,
        m: &mut impl Speicher,
        port: u16,
        laenge: u8,
        ist_in: bool,
        wert: u64,
    ) -> u64 {
        if port == PORT_CF8 {
            if ist_in {
                return self.cf8 as u64;
            }
            self.cf8 = wert as u32;
            return 0;
        }
        if (PORT_CFC..=0x0CFF).contains(&port) {
            return if ist_in {
                self.konfig_liest(port, laenge) as u64
            } else {
                0 // BAR-Schreibungen: gemerkt, wirken nicht — hier verworfen.
            };
        }
        if (IO_BASIS..IO_BASIS + 0x100).contains(&port) {
            let ab = port - IO_BASIS;
            if ist_in {
                return self.common_liest(ab, laenge);
            }
            self.common_schreibt(ab, laenge, wert);
            return 0;
        }
        if (NOTIFY_BASIS..NOTIFY_BASIS + 0x100).contains(&port) {
            if !ist_in {
                let nr = (port - NOTIFY_BASIS) / NOTIFY_MULT;
                if nr < 2 {
                    self.verarbeite(m, nr as usize);
                }
            }
            return 0;
        }
        if (CFG_BASIS..CFG_BASIS + 0x40).contains(&port) {
            return if ist_in {
                self.geraetecfg_liest(port - CFG_BASIS, laenge) as u64
            } else {
                0
            };
        }
        // Nicht zuständig: der Wirt leitet das nie hierher; falls doch, 0xFF.
        0xFFFF_FFFF
    }

    /// Der empfangene PCM-Strom nach dem Gastlauf (`i16` mono, little endian).
    pub fn gast_ton(&self) -> &[u8] {
        &self.ton
    }

    // --- Konfigurationsfenster (CF8/CFC) ------------------------------------

    fn konfig_liest(&self, port: u16, laenge: u8) -> u32 {
        if !Self::ziel_sind_wir(self.cf8) {
            // Fremdziel: alle Byte-Lanes lesen 0xFF.
            return fremd_maske(laenge);
        }
        let grund = (self.cf8 & 0xFC) + (port - PORT_CFC) as u32;
        let mut erg = 0u32;
        for i in 0..laenge.min(4) as u32 {
            let a = grund + i;
            let b = if a < 256 {
                self.konfig[a as usize]
            } else {
                0xFF
            };
            erg |= (b as u32) << (i * 8);
        }
        erg
    }

    // --- Common-Cfg (relativer Versatz ab 0x6000) ---------------------------

    fn common_liest(&self, ab: u16, laenge: u8) -> u64 {
        let mut erg = 0u64;
        for i in 0..laenge.min(8) {
            erg |= (self.common_byte(ab + i as u16) as u64) << (i * 8);
        }
        erg
    }

    fn common_byte(&self, ab: u16) -> u8 {
        match ab {
            0x00..=0x03 => (self.merkmal_wahl >> (8 * ab)) as u8,
            0x04..=0x07 => 0, // Gerätemerkmal: read-only, Wert 0
            0x08..=0x0B => (self.treiber_merkmal >> (8 * (ab - 0x08))) as u8,
            0x0C..=0x0F => (self.treiber_wert >> (8 * (ab - 0x0C))) as u8,
            0x10..=0x11 => 0xFF, // msix_config = NO_VECTOR
            0x12..=0x13 => (2u16 >> (8 * (ab - 0x12))) as u8, // num_queues = 2
            0x14 => self.status,
            0x15 => 0, // config_generation
            0x16..=0x17 => (self.schlange_wahl >> (8 * (ab - 0x16))) as u8,
            0x18..=0x19 => {
                let q = self.gewaehlt();
                (q.groesse >> (8 * (ab - 0x18))) as u8
            }
            0x1A..=0x1B => 0xFF, // queue_msix_vector = NO_VECTOR
            0x1C..=0x1D => {
                let v = if self.gewaehlt().scharf { 1u16 } else { 0u16 };
                (v >> (8 * (ab - 0x1C))) as u8
            }
            0x1E..=0x1F => {
                // queue_notify_off (read-only): Queue 0 -> 0, Queue 1 -> 1.
                let off = self.schlange_wahl.min(1);
                (off >> (8 * (ab - 0x1E))) as u8
            }
            0x20..=0x27 => selb(self.gewaehlt().desc, ab - 0x20),
            0x28..=0x2F => selb(self.gewaehlt().treiber, ab - 0x28),
            0x30..=0x37 => selb(self.gewaehlt().geraet, ab - 0x30),
            _ => 0,
        }
    }

    fn common_schreibt(&mut self, ab: u16, laenge: u8, wert: u64) {
        for i in 0..laenge.min(8) {
            let b = (wert >> (8 * i)) as u8;
            self.common_schreib_byte(ab + i as u16, b);
        }
    }

    fn common_schreib_byte(&mut self, ab: u16, b: u8) {
        match ab {
            0x00..=0x03 => {
                self.merkmal_wahl =
                    (self.merkmal_wahl & !(0xFF << (8 * ab))) | ((b as u32) << (8 * ab))
            }
            0x04..=0x07 => {} // read-only
            0x08..=0x0B => {
                self.treiber_merkmal = (self.treiber_merkmal & !(0xFFu32 << (8 * (ab - 0x08))))
                    | ((b as u32) << (8 * (ab - 0x08)))
            }
            0x0C..=0x0F => {
                self.treiber_wert = (self.treiber_wert & !(0xFFu32 << (8 * (ab - 0x0C))))
                    | ((b as u32) << (8 * (ab - 0x0C)))
            }
            0x12..=0x13 => {} // num_queues read-only
            0x14 => self.status = b,
            0x15 => {} // config_generation read-only
            0x16..=0x17 => {
                let q = &mut self.schlange_wahl;
                let neu =
                    (*q as u32 & !(0xFF << (8 * (ab - 0x16)))) | ((b as u32) << (8 * (ab - 0x16)));
                *q = (neu & 0xFFFF) as u16;
            }
            0x18..=0x19 => {
                let q = self.schlange_wahl as usize;
                if q < self.schlangen.len() {
                    let alt = self.schlangen[q].groesse as u32;
                    let neu =
                        (alt & !(0xFFFF << (8 * (ab - 0x18)))) | ((b as u32) << (8 * (ab - 0x18)));
                    let groesse = (neu & 0xFFFF) as u16;
                    // Gerätezusage: Größe ≤ 8 — wer mehr anschreibt,
                    // behält die alte Größe (Ross haelt an, M6-5).
                    if groesse <= SCHLANGEN_KAPPE {
                        self.schlangen[q].groesse = groesse;
                        if groesse > self.groesste_schlange {
                            self.groesste_schlange = groesse;
                        }
                    }
                }
            }
            0x1A..=0x1B => {} // queue_msix_vector: kein MSI, verworfen
            0x1C..=0x1D => {
                let q = self.schlange_wahl as usize;
                if q < self.schlangen.len() {
                    let s = &mut self.schlangen[q];
                    if ab == 0x1C {
                        s.enable = (s.enable & 0xFF00) | b as u16;
                    } else {
                        s.enable = (s.enable & 0x00FF) | ((b as u16) << 8);
                    }
                    s.scharf = s.enable != 0;
                }
            }
            0x1E..=0x1F => {} // queue_notify_off read-only
            0x20..=0x27 => self.satz_64(ab - 0x20, b, 0),
            0x28..=0x2F => self.satz_64(ab - 0x28, b, 1),
            0x30..=0x37 => self.satz_64(ab - 0x30, b, 2),
            _ => {}
        }
    }

    /// Setzt ein Byte eines der drei `u64`-Zeiger (desc/treiber/geraet) der
    /// gewählten Schlange. `feld`: 0=desc, 1=treiber, 2=geraet.
    fn satz_64(&mut self, inner: u16, b: u8, feld: usize) {
        let q = self.schlange_wahl as usize;
        if q >= self.schlangen.len() || inner > 7 {
            return;
        }
        let s = &mut self.schlangen[q];
        let feld = match feld {
            0 => &mut s.desc,
            1 => &mut s.treiber,
            _ => &mut s.geraet,
        };
        *feld = (*feld & !(0xFFu64 << (8 * inner))) | ((b as u64) << (8 * inner));
    }

    fn gewaehlt(&self) -> Schlange {
        let q = self.schlange_wahl as usize;
        if q < self.schlangen.len() {
            self.schlangen[q]
        } else {
            Schlange::leer()
        }
    }

    // --- Geräte-Cfg (read-only) ---------------------------------------------

    fn geraetecfg_liest(&self, ab: u16, laenge: u8) -> u32 {
        // jacks=1, streams=1, chmaps=1: die drei u32 sind alle 1.
        let feld = (ab / 4) as u32;
        let wert = if feld < 3 { 1u32 } else { 0 };
        let mut erg = 0u32;
        for i in 0..laenge.min(4) {
            let b = (wert >> (8 * (((ab + i as u16) % 4) as u32))) as u8;
            erg |= (b as u32) << (i * 8);
        }
        erg
    }

    // --- Ring-Abarbeitung ----------------------------------------------------

    /// Verarbeitet bereitliegende Avail-Einträge der Schlange `nr` — höchstens
    /// so viele, wie der Ring fassen kann (M6-5-Audit: kein Freilauf bis
    /// `avail.idx`, kein Überlauf an gastgesetzten Zeigern).
    fn verarbeite(&mut self, m: &mut impl Speicher, nr: usize) {
        let s = self.schlangen[nr];
        if !s.scharf || s.groesse == 0 {
            return;
        }
        let avail_idx = match s.treiber.checked_add(2).and_then(|ort| r_u16(m, ort)) {
            Some(v) => v,
            None => return,
        };
        // Kein Interrupt: wir schieben used.idx selbst hoch. Der Avail-Ring
        // hat genau `groesse` Plätze — mehr neue Einträge kann der Gast je
        // Notify nicht legen, ohne Unverbrauchttes zu überschreiben. Darum
        // läuft diese Schleife höchstens `groesse` Runden (≤ SCHLANGEN_KAPPE);
        // die nächste Notify nimmt die folgenden ab.
        for _ in 0..s.groesse {
            if s_einlass(self, nr) == avail_idx {
                break;
            }
            let einlass = self.schlangen[nr].einlass;
            let Some(ring) = s
                .treiber
                .checked_add(4)
                .and_then(|g| g.checked_add((einlass % s.groesse) as u64 * 2))
            else {
                break;
            };
            let kopf = match r_u16(m, ring) {
                Some(v) => v,
                None => break,
            };
            let geschrieben = if nr == 0 {
                self.control_kette(m, s, kopf)
            } else {
                self.tx_kette(m, s, kopf)
            };
            // Used-Eintrag: {id: u32, len: u32}; dann used.idx++.
            let benutzt = self.schlangen[nr].benutzt;
            let Some(e) = s
                .geraet
                .checked_add(4)
                .and_then(|g| g.checked_add((benutzt % s.groesse) as u64 * 8))
            else {
                break;
            };
            if w_u32(m, e, kopf as u32) {
                if let Some(ort) = e.checked_add(4) {
                    let _ = w_u32(m, ort, geschrieben);
                }
            }
            self.schlangen[nr].benutzt = benutzt.wrapping_add(1);
            if let Some(ort) = s.geraet.checked_add(2) {
                let _ = w_u16(m, ort, self.schlangen[nr].benutzt);
            }
            self.schlangen[nr].einlass = einlass.wrapping_add(1);
        }
    }

    /// controlq: lies den Steuer-Code (erste 4 lesbaren Bytes), antworte 12 B
    /// in den ersten schreibbaren Descriptor. Rückgabe = geschriebene Bytes.
    fn control_kette(&mut self, m: &mut impl Speicher, s: Schlange, kopf: u16) -> u32 {
        let (code, antwort) = self.kette_lesbar(m, s, kopf, true);
        self.ctrl_anzahl = self.ctrl_anzahl.saturating_add(1);
        self.letzter_ctrl = code;
        let status = if (PCM_INFO..=PCM_OBER).contains(&code) {
            S_OK
        } else {
            S_NOT_SUPP
        };
        self.letzter_status = status;
        let Some(adr) = antwort else {
            return 0;
        };
        if adr.1 < CTRL_ANTWORT {
            return 0;
        }
        let mut buf = [0u8; 12];
        buf[0..4].copy_from_slice(&code.to_le_bytes());
        buf[4..8].copy_from_slice(&status.to_le_bytes());
        // reason: 0, außer bei NICHT-Unterstützung ein Merkmal des Codes.
        let grund = if status == S_NOT_SUPP { code } else { 0 };
        buf[8..12].copy_from_slice(&grund.to_le_bytes());
        if m.schreibe(adr.0, &buf) {
            CTRL_ANTWORT
        } else {
            0
        }
    }

    /// txq: Kopf (12 B) überspringen, die lesbaren FolgebYTE als PCM sammeln;
    /// Status (4 B) in den ersten schreibbaren Descriptor schreiben.
    fn tx_kette(&mut self, m: &mut impl Speicher, s: Schlange, kopf: u16) -> u32 {
        let (_, antwort) = self.kette_lesbar(m, s, kopf, false);
        self.tx_anzahl = self.tx_anzahl.saturating_add(1);
        let Some(adr) = antwort else {
            return 0;
        };
        if adr.1 < TX_STATUS {
            return 0;
        }
        // latency_bytes = 0.
        if m.schreibe(adr.0, &[0u8; 4]) {
            TX_STATUS
        } else {
            0
        }
    }

    /// Läuft die Descriptor-Kette ab `kopf`. Sammelt bei `such_code` den
    /// Steuer-Code aus den ersten vier lesbaren Bytes; sonst (tx) überträgt
    /// alle lesbaren Bytes **nach** den ersten `TX_KOPF` Bytes in den Ton-Puffer.
    /// Gibt den Steuer-Code und den ersten schreibbaren Bereich zurück.
    fn kette_lesbar(
        &mut self,
        m: &mut impl Speicher,
        s: Schlange,
        kopf: u16,
        such_code: bool,
    ) -> (u32, Option<(u64, u32)>) {
        let mut idx = kopf;
        let mut code = 0u32;
        let mut antwort: Option<(u64, u32)> = None;
        let mut lesbar_pos = 0u32; // globaler Zähler lesbaren Bytes (tx-Kopf)
        let mut erster_lesbar = true;
        let mut schritt = 0u32;
        loop {
            // Kettenlänge durch die Schlangengröße gedeckelt (kein Endlos-Loop).
            if schritt > 64 || idx >= s.groesse {
                break;
            }
            let Some(d) = s.desc.checked_add(idx as u64 * 16) else {
                break;
            };
            let Some(adr) = r_u64(m, d) else { break };
            let Some(len) = d.checked_add(8).and_then(|ort| r_u32(m, ort)) else {
                break;
            };
            let Some(flags) = d.checked_add(12).and_then(|ort| r_u16(m, ort)) else {
                break;
            };
            let naechst = d.checked_add(14).and_then(|ort| r_u16(m, ort)).unwrap_or(0);
            if flags & F_SCHREIBBAR != 0 {
                if antwort.is_none() {
                    antwort = Some((adr, len));
                }
            } else {
                if such_code {
                    if erster_lesbar && len >= 4 {
                        code = r_u32(m, adr).unwrap_or(0xFFFF_FFFF);
                    }
                } else {
                    self.ton_sammle(m, adr, len, &mut lesbar_pos);
                }
                erster_lesbar = false;
            }
            if flags & F_NAECHST == 0 {
                break;
            }
            idx = naechst;
            schritt += 1;
        }
        (code, antwort)
    }

    /// Überträgt die lesbaren Bytes eines Descriptors in den Ton-Puffer,
    /// wobei die ersten `TX_KOPF` Byte des Briefs als Kopf gelten und
    /// übersprungen werden. `pos` ist der fortlaufende Stand der Köpfe.
    /// M6-5-Audit: abgescannt wird höchstens so viel, wie der Puffer noch
    /// fassen kann — eine vom Gast angesagte Länge darüber hinaus würde nie
    /// in den Ton passen und costet nur VM-Ausstiege. Voller Puffer nimmt
    /// nichts mehr auf.
    fn ton_sammle(&mut self, m: &impl Speicher, adr: u64, len: u32, pos: &mut u32) {
        if self.ton.len() == TON_KAPPE {
            return;
        }
        let budget = (TON_KAPPE - self.ton.len()) as u32 + TX_KOPF;
        let len = len.min(budget);
        let mut hier = 0u32;
        while hier < len {
            let brocken = (len - hier).min(256) as usize;
            let mut p = [0u8; 256];
            let Some(ort) = adr.checked_add(hier as u64) else {
                break;
            };
            if !m.lese(ort, &mut p[..brocken]) {
                break;
            }
            let von = if *pos < TX_KOPF {
                // Kopf-Bytes überspringen.
                let überspringe = (TX_KOPF - *pos).min(brocken as u32) as usize;
                *pos += brocken as u32;
                überspringe
            } else {
                *pos += brocken as u32;
                0
            };
            let ende = (brocken).min(TON_KAPPE - self.ton.len());
            if von < ende {
                self.ton.extend_from_slice(&p[von..ende]);
            }
            hier += brocken as u32;
        }
    }
}

fn s_einlass(g: &VirtioTon, nr: usize) -> u16 {
    g.schlangen[nr].einlass
}

// --- Kleinwerke -------------------------------------------------------------

fn fnr(cf8: u32) -> u32 {
    (cf8 >> 8) & 0x07
}

/// `laenge` Byte à 0xFF (Lesemaske eines fremden PCI-Ziels).
fn fremd_maske(laenge: u8) -> u32 {
    match laenge {
        1 => 0xFF,
        2 => 0xFFFF,
        _ => 0xFFFF_FFFF,
    }
}

/// Ein Byte aus einem `u64` little endian.
fn selb(w: u64, inner: u16) -> u8 {
    (w >> (8 * inner)) as u8
}

fn setz16(k: &mut [u8], a: usize, w: u16) {
    k[a] = w as u8;
    k[a + 1] = (w >> 8) as u8;
}

fn setz32(k: &mut [u8], a: usize, w: u32) {
    for i in 0..4 {
        k[a + i] = (w >> (8 * i)) as u8;
    }
}

/// Ein virtio-PCI-Cap (16 B) in das Konfigurationsbild schreiben.
fn cap(k: &mut [u8], hier: usize, weiter: u8, typ: u8, versatz: u32, laenge: u32) {
    k[hier] = 0x09; // PCI_CAP_ID_VNDR
    k[hier + 1] = weiter;
    k[hier + 2] = if typ == 2 { 0x18 } else { 0x10 }; // cap_len (Notify + Mult)
    k[hier + 3] = typ;
    k[hier + 4] = 4; // bar = BAR 4
    k[hier + 5] = 0; // id
    k[hier + 6] = 0;
    k[hier + 7] = 0;
    setz32(k, hier + 8, versatz);
    setz32(k, hier + 12, laenge);
}

fn r_u16(m: &impl Speicher, a: u64) -> Option<u16> {
    let mut b = [0u8; 2];
    if m.lese(a, &mut b) {
        Some(u16::from_le_bytes(b))
    } else {
        None
    }
}

fn r_u32(m: &impl Speicher, a: u64) -> Option<u32> {
    let mut b = [0u8; 4];
    if m.lese(a, &mut b) {
        Some(u32::from_le_bytes(b))
    } else {
        None
    }
}

fn r_u64(m: &impl Speicher, a: u64) -> Option<u64> {
    let mut b = [0u8; 8];
    if m.lese(a, &mut b) {
        Some(u64::from_le_bytes(b))
    } else {
        None
    }
}

fn w_u16(m: &mut impl Speicher, a: u64, w: u16) -> bool {
    m.schreibe(a, &w.to_le_bytes())
}

fn w_u32(m: &mut impl Speicher, a: u64, w: u32) -> bool {
    m.schreibe(a, &w.to_le_bytes())
}
