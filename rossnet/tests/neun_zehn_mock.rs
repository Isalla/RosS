//! Beweisbetrieb: der 82599-Mock, der das Datenblatt spiegelt.
//!
//! QEMU modelt keinen 82599 (die `e1000x`-Familie endet bei 82576/I210),
//! deshalb steht dieser Mock für den Logik-Beweis nach `docs/41` ein.
//! Jede Regel hier trägt einen der drei Zeugen aus
//! `.tmp/ross/m22/spiegel/` — Linux `drivers/net/ethernet/intel/ixgbe`,
//! DPDK `drivers/net/ixgbe`, FreeBSD `sys/dev/ixgbe` — oder folgt direkt
//! aus dem Treiberkern `rossnet::neun_zehn`. Kurzfassung:
//!
//! * Link meldet allein `LINKS.UP`; `STATUS` führt hier kein Link-Bit
//!   (Linux `ixgbe_check_mac_link_generic` liest ausschließlich `LINKS`).
//! * `CTRL`-Schreiben mit `RST` oder `LNK_RST` setzt die MAC-Register auf
//!   Reset-Grundstand, quittiert durch Auto-Clear der Reset-Bits und
//!   merkt sich, welche Art verlangt wurde (Linux entscheidet nach dem
//!   Link: oben `RST`, unten `LNK_RST`).
//! * RX-Deskriptor Advanced, 16 Byte: lesen `pkt_addr` u64@0 und
//!   `hdr_addr` u64@8; zurück `status_error` u32@8 mit `DD`|`EOP`, Länge
//!   u16@12, VLAN u16@14 — die ganze Writeback-Ansicht (Union), wie
//!   FreeBSD `if_ix_txrx.c` sie zeigt (`wb.upper.status_error`,
//!   `wb.upper.length`).
//! * Gerät liefert nur bei: `RXCTRL.RXEN` gesetzt, `RXDCTL.ENABLE`
//!   gesetzt, Link oben — und nur in Plätze, die der Treiber mit Adresse
//!   und DD=0 eingereicht hat (Intel-Datenblatt: RDT zeigt auf den
//!   LETZTEN eingefüllten Deskriptor, das Fenster RDH..RDT ist inklusiv).
//! * TX-Deskriptor Advanced, 16 Byte: Pufferadresse u64@0,
//!   `cmd_type_len` u32@8 (`DTYP_DATA` in Bits 23:20), `olinfo_status`
//!   u32@12 (PAYLEN in Bits 29:14); zurück `status` u32@12 mit DD (nur
//!   bei verlangt RS-Bit). Abarbeitung TDH..TDT (inkl.), sobald
//!   `DMATXCTL.TE` und `TXDCTL.ENABLE` stehen. Ein Deskriptor ohne
//!   `DTYP_DATA` ist kein Auftrag (frisch geräumter Ring), die Maschine
//!   hält dort an.
//! * Interrupte werden nicht modelliert (dieser Kern arbeitet im Poll-
//!   Betrieb); `EIMC`/`EICR` sind reine Registerspeicher.

use rossnet::neun_zehn::{
    Steuerwerk, BESCH_SIZE, CTRL, CTRL_EXT, CTRL_EXT_DRV_LOAD, CTRL_LNK_RST, CTRL_RST,
    CTRL_RST_MASK, DMATXCTL, DMATXCTL_TE, EICR, EIMC, EIMC_EX_0, EIMC_EX_1, FCTRL, FCTRL_BAM,
    FCTRL_MPE, FCTRL_UPE, LINKS, LINKS_UP, RAH, RAH_AV, RAL, RDBAH, RDBAL, RDH, RDLEN, RDT, RING,
    RXCTRL, RXCTRL_RXEN, RXDCTL, RXDCTL_ENABLE, RXDCTL_SWFLSH, RX_STAT_DD, RX_STAT_EOP,
    SEND_GRENZE, SRRCTL, TDBAH, TDBAL, TDH, TDLEN, TDT, TXDCTL, TXDCTL_ENABLE, TXDCTL_SWFLSH,
    TX_DCMD_RS, TX_DTYP_DATA, TX_PAYLEN_SHIFT, TX_STAT_DD, ZELLEN_GROESSE,
};
use rossnet::{Fehler, Geraet};
use std::collections::HashMap;

/// Die werkseitig einprogrammierte MAC des Mocks (RAH trägt AV).
const GERAT_MAC: [u8; 6] = [0x04, 0xA0, 0xB1, 0xC2, 0xD3, 0xE4];

fn ral_zu(mac: &[u8; 6]) -> u32 {
    u32::from_le_bytes([mac[0], mac[1], mac[2], mac[3]])
}
fn rah_zu(mac: &[u8; 6]) -> u32 {
    RAH_AV | u16::from_le_bytes([mac[4], mac[5]]) as u32
}

/// Datenblatt-treuer 82599: Registerfelder, Gast-RAM, zwei Ringe.
struct Mock {
    regs: HashMap<u32, u32>,
    ram: Vec<u8>,
    nachste_seite: u64,
    /// Link wie `LINKS.UP`.
    link: bool,
    /// Frames, die das Gerät ausgespielt hat.
    gesendet: Vec<Vec<u8>>,
    /// Frames, die vor der Geräteseite warten (Net-Core-Seite).
    wartend: Vec<Vec<u8>>,
    /// Verkehr, vor dem Anschalten vorgelegt.
    vorbote: Vec<Vec<u8>>,
    /// Verworfene Rahmen (über Zellengröße — der Mock zerlegt nicht).
    gedropt: usize,
    /// Welche Reset-Art zuletzt verlangt wurde.
    reset_art: Option<u32>,
    /// Wie oft überhaupt zurückgesetzt.
    reset_zahl: usize,
    /// Uhr (millis).
    uhr: u64,
    /// Reihenfolge aller Register-Schreibungen für Ablauf-Beweise.
    schreibturm: Vec<(u32, u32)>,
}

impl Mock {
    fn neu() -> Self {
        let mut regs = HashMap::new();
        // Reset-Grundstand: alles null; die MAC steht in RAL(0)/RAH(0)
        // mit AV gesetzt (Linux `ixgbe_init_mac_addrs_generic`).
        regs.insert(RAL, ral_zu(&GERAT_MAC));
        regs.insert(RAH, rah_zu(&GERAT_MAC));
        Self {
            regs,
            ram: vec![0u8; 4 << 20],
            nachste_seite: 1 << 20,
            link: true,
            gesendet: Vec::new(),
            wartend: Vec::new(),
            vorbote: Vec::new(),
            gedropt: 0,
            reset_art: None,
            reset_zahl: 0,
            uhr: 0,
            schreibturm: Vec::new(),
        }
    }

    fn reg(&self, off: u32) -> u32 {
        self.regs.get(&off).copied().unwrap_or(0)
    }

    /// Rahmen ans Gerät werfen: liefert sofort, wenn die Tür offen ist —
    /// sonst steht er bereit, bis der Treiber aufschließt.
    fn schleuse(&mut self, rahmen: Vec<u8>) {
        self.wartend.push(rahmen);
        self.angel_rueber();
    }

    /// Verkehr vorlegen, bevor das Gerät angeschlossen wird.
    fn vorlegen(&mut self, rahmen: Vec<u8>) {
        self.vorbote.push(rahmen);
    }

    /// Link kam zurück: das Gerät holt das Wartende selbst ab.
    fn nachholen(&mut self) {
        self.angel_rueber();
    }

    /// Alle wartenden Rahmen in eingereichte Zellen legen, so viele die
    /// Geräte-Maschine lässt.
    fn angel_rueber(&mut self) {
        while self.rx_laeuft() && !self.wartend.is_empty() {
            if !self.liefere_naechste() {
                break;
            }
        }
    }

    fn rx_laeuft(&self) -> bool {
        self.link && self.reg(RXCTRL) & RXCTRL_RXEN != 0 && self.reg(RXDCTL) & RXDCTL_ENABLE != 0
    }

    fn tx_laeuft(&self) -> bool {
        self.reg(DMATXCTL) & DMATXCTL_TE != 0 && self.reg(TXDCTL) & TXDCTL_ENABLE != 0
    }

    fn ringlaenge(&self, dlen: u32) -> usize {
        (self.reg(dlen) as usize / BESCH_SIZE).max(1)
    }

    fn ring_basis(&self, bal: u32, bah: u32) -> u64 {
        (self.reg(bah) as u64) << 32 | self.reg(bal) as u64
    }

    fn besch_laden(&self, basis: u64, idx: usize) -> [u8; BESCH_SIZE] {
        let mut d = [0u8; BESCH_SIZE];
        let start = (basis as usize) + idx * BESCH_SIZE;
        if start + BESCH_SIZE <= self.ram.len() {
            d.copy_from_slice(&self.ram[start..start + BESCH_SIZE]);
        }
        d
    }

    fn besch_ablegen(&mut self, basis: u64, idx: usize, d: &[u8; BESCH_SIZE]) {
        let start = (basis as usize) + idx * BESCH_SIZE;
        if start + BESCH_SIZE <= self.ram.len() {
            self.ram[start..start + BESCH_SIZE].copy_from_slice(d);
        }
    }

    fn feld(d: &[u8; BESCH_SIZE], i: usize) -> u32 {
        u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]])
    }

    /// Einen Rahmen in die Zelle am Kopf des Empfangsfensters legen
    /// (RDH..RDT inklusiv): Kopf-Deskriptor muss eingereicht sein
    /// (Adresse != 0, DD = 0), sonst hält das Fenster.
    /// Gibt zurück, ob gehandelt wurde.
    fn liefere_naechste(&mut self) -> bool {
        let laenge = self.ringlaenge(RDLEN);
        let rdh = (self.reg(RDH) as usize) % laenge;
        let basis = self.ring_basis(RDBAL, RDBAH);
        let d = self.besch_laden(basis, rdh);
        let pkt_adr = u64::from_le_bytes(d[..8].try_into().unwrap());
        let status = Self::feld(&d, 8);
        if status & RX_STAT_DD != 0 || pkt_adr == 0 {
            return false; // Platz nicht (mehr) eingereicht
        }
        let rahmen = self.wartend.remove(0);
        if rahmen.len() > ZELLEN_GROESSE {
            // Kein RSC, keine Zerlegung in mehrere Zellen: zu großer
            // Rahmen fällt, als wäre die Zelle ohne Kette voll.
            self.gedropt += 1;
            return true;
        }
        let start = pkt_adr as usize;
        if start + rahmen.len() <= self.ram.len() {
            self.ram[start..start + rahmen.len()].copy_from_slice(&rahmen);
        }
        // Ganze Writeback-Ansicht: null, nur status_error DD|EOP und
        // Länge; alte pkt_addr/hdr_addr sind damit getilgt (Union).
        let mut wb = [0u8; BESCH_SIZE];
        wb[8..12].copy_from_slice(&(RX_STAT_DD | RX_STAT_EOP).to_le_bytes());
        wb[12..14].copy_from_slice(&(rahmen.len() as u16).to_le_bytes());
        self.besch_ablegen(basis, rdh, &wb);
        self.regs.insert(RDH, ((rdh + 1) % laenge) as u32);
        true
    }

    /// TDH..TDT (inklusive) abarbeiten, wie die Sende-Maschine des
    /// Datenblatts; DD-Rückmeldung nur bei verlangtem RS-Bit.
    fn versende(&mut self) {
        while self.tx_laeuft() {
            let laenge = self.ringlaenge(TDLEN);
            let tdh = (self.reg(TDH) as usize) % laenge;
            let tdt = (self.reg(TDT) as usize) % laenge;
            let basis = self.ring_basis(TDBAL, TDBAH);
            let d = self.besch_laden(basis, tdh);
            let cmd = Self::feld(&d, 8);
            if cmd & 0x00f0_0000 != TX_DTYP_DATA {
                break; // kein Daten-Deskriptor — Maschine hütet die Stelle
            }
            let paylen = ((Self::feld(&d, 12) >> TX_PAYLEN_SHIFT) & 0x3fff) as usize;
            let puffer = u64::from_le_bytes(d[..8].try_into().unwrap()) as usize;
            if paylen > 0 && puffer + paylen <= self.ram.len() {
                self.gesendet
                    .push(self.ram[puffer..puffer + paylen].to_vec());
            }
            if cmd & TX_DCMD_RS != 0 {
                let mut wb = d;
                wb[12..16].copy_from_slice(&TX_STAT_DD.to_le_bytes());
                self.besch_ablegen(basis, tdh, &wb);
            }
            self.regs.insert(TDH, ((tdh + 1) % laenge) as u32);
            if tdh == tdt {
                break;
            }
        }
    }

    /// CTRL-Schreiben mit Reset-Bit: MAC-Register zurück auf Grundstand,
    /// Reset-Bits quittiert (Auto-Clear), Art gemerkt. RAL/RAH und die
    /// Ring-Basen bleiben — die MAC kommt aus dem Werk, die Basen sind
    /// Treibersache und werden bei jedem Anschalten neu geschrieben.
    fn reset(&mut self, wert: u32) {
        let art = wert & (CTRL_RST | CTRL_LNK_RST);
        self.reset_art = Some(art);
        self.reset_zahl += 1;
        for r in [
            RXCTRL, RXDCTL, TXDCTL, DMATXCTL, RDH, RDT, TDH, TDT, SRRCTL, FCTRL, CTRL_EXT, EIMC,
            EIMC_EX_0, EIMC_EX_1, EICR,
        ] {
            self.regs.insert(r, 0);
        }
        self.regs.insert(CTRL, wert & !CTRL_RST_MASK);
    }

    /// Erste Position im Schreib-Turm, die dem Muster entspricht.
    fn zuerst(&self, off: u32, maske: u32, wert: u32) -> Option<usize> {
        self.schreibturm
            .iter()
            .position(|(o, w)| *o == off && w & maske == wert)
    }
}

impl Geraet for Mock {
    fn reg_lesen(&mut self, off: u32) -> u32 {
        match off {
            LINKS => {
                if self.link {
                    LINKS_UP
                } else {
                    0
                }
            }
            _ => self.reg(off),
        }
    }

    fn reg_schreiben(&mut self, off: u32, wert: u32) {
        self.schreibturm.push((off, wert));
        match off {
            CTRL => {
                if wert & CTRL_RST_MASK != 0 {
                    self.reset(wert);
                } else {
                    self.regs.insert(off, wert);
                }
            }
            RDH | RDT | TDH | TDT => {
                self.regs.insert(off, wert & 0xffff);
                if off == TDT {
                    self.versende();
                }
                if off == RDT {
                    self.angel_rueber();
                }
            }
            RXDCTL | TXDCTL => {
                // ENABLE steht sofort; SWFLSH ist ein Selbstlöschbit.
                let maske = !(RXDCTL_SWFLSH | TXDCTL_SWFLSH);
                self.regs.insert(off, wert & maske);
                if off == RXDCTL && wert & RXDCTL_ENABLE != 0 {
                    self.angel_rueber();
                }
                if off == TXDCTL && wert & TXDCTL_ENABLE != 0 {
                    self.versende();
                }
            }
            DMATXCTL => {
                self.regs.insert(off, wert);
                self.versende();
            }
            RXCTRL => {
                self.regs.insert(off, wert);
                if wert & RXCTRL_RXEN != 0 {
                    // Aufgelegter Verkehr trifft ein, sobald der Pfad offen.
                    self.wartend.append(&mut self.vorbote);
                    self.angel_rueber();
                }
            }
            _ => {
                self.regs.insert(off, wert);
            }
        }
    }

    fn phys_lesen(&mut self, adr: u64, ziel: &mut [u8]) {
        let start = adr as usize;
        if start + ziel.len() <= self.ram.len() {
            ziel.copy_from_slice(&self.ram[start..start + ziel.len()]);
        }
    }

    fn phys_schreiben(&mut self, adr: u64, quelle: &[u8]) {
        let start = adr as usize;
        if start + quelle.len() <= self.ram.len() {
            self.ram[start..start + quelle.len()].copy_from_slice(quelle);
        }
    }

    fn seite_allozieren(&mut self) -> Result<u64, Fehler> {
        let adr = self.nachste_seite;
        self.nachste_seite += 4096;
        if self.nachste_seite > self.ram.len() as u64 {
            return Err(Fehler::GeraetAntwortetNicht("kein Seitenrahmen"));
        }
        Ok(adr)
    }

    fn millis(&mut self) -> u64 {
        self.uhr += 1;
        self.uhr
    }
}

fn rahmen_mit(n: usize, b: u8) -> Vec<u8> {
    (0..n).map(|i| b.wrapping_add(i as u8)).collect()
}

// ---------------------------------------------------------------------------
// Goldproben
// ---------------------------------------------------------------------------

#[test]
fn anschalten_quittiert_reset_und_setzt_mac() {
    let mut s = Steuerwerk::neues(Mock::neu());
    s.anschalten().expect("Anschalten");
    let m = s.geraet();
    assert_eq!(s.mac(), GERAT_MAC, "MAC aus RAL/RAH mit AV");
    assert!(s.link_oben());
    assert_eq!(m.reset_zahl, 1, "Reset genau einmal");
    assert_eq!(m.reset_art, Some(CTRL_RST), "bei Link: RST, nicht LNK_RST");
    assert_eq!(m.reg(CTRL) & CTRL_RST_MASK, 0, "Auto-Clear");
    assert_ne!(m.reg(CTRL_EXT) & CTRL_EXT_DRV_LOAD, 0, "DRV_LOAD steht");
    assert_eq!(
        m.reg(FCTRL) & (FCTRL_MPE | FCTRL_UPE | FCTRL_BAM),
        FCTRL_MPE | FCTRL_UPE | FCTRL_BAM,
        "Promiskuit-Filter wie Linux"
    );
    assert_eq!(
        m.reg(SRRCTL),
        0x0200_0002,
        "SRRCTL: DESCTYPE Advanced (0x0200_0000) + BSIZEPKT 2 KiB in Bits 6:0"
    );
}

#[test]
fn anschalten_reihenfolge_te_erst_rxctrl_zuletzt() {
    let mut s = Steuerwerk::neues(Mock::neu());
    s.anschalten().unwrap();
    let m = s.geraet();
    // Sende-DMA EIN vor beiden Ring-Freigaben, Empfangs-DMA zuletzt
    // (Datenblatt-Pflicht; Linux `ixgbe_configure_*`).
    let te = m
        .zuerst(DMATXCTL, DMATXCTL_TE, DMATXCTL_TE)
        .expect("TE schreiben");
    let txen = m
        .zuerst(TXDCTL, TXDCTL_ENABLE, TXDCTL_ENABLE)
        .expect("TXDCTL.ENABLE");
    let rxden = m
        .zuerst(RXDCTL, RXDCTL_ENABLE, RXDCTL_ENABLE)
        .expect("RXDCTL.ENABLE");
    let rxen = m
        .zuerst(RXCTRL, RXCTRL_RXEN, RXCTRL_RXEN)
        .expect("RXCTRL.RXEN");
    assert!(te < txen, "Sende-DMA vor TX-Ring-Freigabe");
    assert!(te < rxden, "Sende-DMA vor RX-Ring-Freigabe");
    assert!(rxden < rxen, "RXCTRL.RXEN nach Ring-Freigabe");
    assert!(txen < rxen, "RXCTRL.RXEN nach TXDCTL.ENABLE");
}

#[test]
fn mac_ohne_av_bricht_fail_closed() {
    let mut m = Mock::neu();
    let ohne_av = m.reg(RAH) & !RAH_AV;
    m.regs.insert(RAH, ohne_av);
    let mut s = Steuerwerk::neues(m);
    let f = s.anschalten().expect_err("AV=0 muss brechen");
    assert!(
        matches!(f, Fehler::GeraetAntwortetNicht(_)),
        "unerwarteter Fehler: {f:?}"
    );
    assert_eq!(s.mac(), [0; 6], "keine Zufalls-MAC-Krücke (§17)");
    let m = s.geraet();
    assert_eq!(m.reg(DMATXCTL) & DMATXCTL_TE, 0, "Bruch vor dem Sendepfad");
    assert_eq!(m.reg(RXCTRL) & RXCTRL_RXEN, 0, "Bruch vor dem Empfangspfad");
}

#[test]
fn ohne_link_kein_anschalten_und_lnk_rst() {
    let mut m = Mock::neu();
    m.link = false;
    let mut s = Steuerwerk::neues(m);
    let f = s.anschalten().expect_err("KeinLink erwartet");
    assert!(matches!(f, Fehler::KeinLink), "unerwarteter Fehler: {f:?}");
    let m = s.geraet();
    assert_eq!(
        m.reset_art,
        Some(CTRL_LNK_RST),
        "ohne Link wählt Linux LNK_RST, nie das teure RST"
    );
    assert!(!s.link_oben());
    assert_eq!(m.reg(DMATXCTL) & DMATXCTL_TE, 0, "Bruch vor dem Sendepfad");
}

#[test]
fn sendet_rahmen_und_bekommt_dd_zurueck() {
    let mut s = Steuerwerk::neues(Mock::neu());
    s.anschalten().unwrap();
    let rahmen = rahmen_mit(64, 0x40);
    s.rahmen_senden(&rahmen).expect("Senden");
    let m = s.geraet();
    assert_eq!(m.gesendet.len(), 1);
    assert_eq!(m.gesendet[0], rahmen, "wortgetreu raus");
    assert_eq!(m.reg(TDH), 1, "Kopf über den Deskriptor hinweg");
    let basis = m.ring_basis(TDBAL, TDBAH);
    let d = m.besch_laden(basis, 0);
    assert_ne!(Mock::feld(&d, 12) & TX_STAT_DD, 0, "DD im Rückmeldefeld");
}

#[test]
fn senden_rundet_ueber_die_ringgrenze() {
    let mut s = Steuerwerk::neues(Mock::neu());
    s.anschalten().unwrap();
    for i in 0..(RING + 3) {
        s.rahmen_senden(&rahmen_mit(40 + i, i as u8))
            .expect("Senden");
    }
    let m = s.geraet();
    assert_eq!(m.gesendet.len(), RING + 3, "Rundlauf ohne Verlust");
    for (i, f) in m.gesendet.iter().enumerate() {
        assert_eq!(*f, rahmen_mit(40 + i, i as u8), "Reihenfolge und Inhalt");
    }
}

#[test]
fn leerer_und_uebergrosser_rahmen_brechen_ohne_geraetszugriff() {
    let mut s = Steuerwerk::neues(Mock::neu());
    s.anschalten().unwrap();
    assert!(matches!(
        s.rahmen_senden(&[]).err().unwrap(),
        Fehler::RahmenZuLang
    ));
    let gross = vec![0u8; ZELLEN_GROESSE + 1];
    assert!(matches!(
        s.rahmen_senden(&gross).err().unwrap(),
        Fehler::RahmenZuLang
    ));
    assert!(s.geraet().gesendet.is_empty(), "nichts raus vor dem Bruch");
}

#[test]
fn empfang_rundlauf_mit_laenge_aus_dem_rueckmeldefeld() {
    let mut s = Steuerwerk::neues(Mock::neu());
    s.anschalten().unwrap();
    s.geraet_mut().schleuse(rahmen_mit(60, 0x10));
    let gefangen = s.eingang_abholen().unwrap().expect("Rahmen erwartet");
    assert_eq!(gefangen, rahmen_mit(60, 0x10), "Länge allein aus u16@12");
    {
        let m = s.geraet();
        assert_eq!(m.reg(RDH), 1, "Kopf rückt vor");
        assert_eq!(m.reg(RDT), 0, "Tor folgt auf den verbrauchten Platz");
    }
    assert!(s.eingang_abholen().unwrap().is_none(), "Ring ist leer");
}

#[test]
fn empfang_vor_dem_anschalten_wartet_vor_der_tuer() {
    let mut m = Mock::neu();
    m.vorlegen(rahmen_mit(50, 0x20));
    let mut s = Steuerwerk::neues(m);
    assert!(s.eingang_abholen().unwrap().is_none(), "noch nichts drin");
    s.anschalten().unwrap();
    let gefangen = s
        .eingang_abholen()
        .unwrap()
        .expect("vorgelegter Verkehr trifft mit dem Aufschalten ein");
    assert_eq!(gefangen, rahmen_mit(50, 0x20));
}

#[test]
fn empfang_uebergross_ohne_zerlegung() {
    let mut s = Steuerwerk::neues(Mock::neu());
    s.anschalten().unwrap();
    s.geraet_mut().schleuse(vec![0x5a; ZELLEN_GROESSE + 16]);
    assert_eq!(
        s.geraet().gedropt,
        1,
        "Mock zerlegt nicht in mehrere Zellen"
    );
    assert!(s.eingang_abholen().unwrap().is_none(), "kein halber Rahmen");
    assert_eq!(
        s.geraet().reg(RDH),
        0,
        "verworfener Rahmen verbraucht keinen Platz"
    );
}

#[test]
fn abschalten_schliesst_pfade_und_masken() {
    let mut s = Steuerwerk::neues(Mock::neu());
    s.anschalten().unwrap();
    s.abschalten().unwrap();
    let m = s.geraet();
    assert_eq!(m.reg(RXCTRL) & RXCTRL_RXEN, 0, "Empfangspfad zu");
    assert_eq!(m.reg(DMATXCTL) & DMATXCTL_TE, 0, "Sende-DMA aus");
    assert_eq!(m.reg(RXDCTL) & RXDCTL_ENABLE, 0, "RX-Ring abgemeldet");
    assert_eq!(m.reg(TXDCTL) & TXDCTL_ENABLE, 0, "TX-Ring abgemeldet");
    assert_eq!(m.reg(EIMC), u32::MAX, "Interrupt-Quellen 0..31 maskiert");
    assert_eq!(m.reg(EIMC_EX_0), u32::MAX, "EX-Bank 0 maskiert");
    assert_eq!(m.reg(EIMC_EX_1), u32::MAX, "EX-Bank 1 maskiert");
    // Dicht: weitergeschleuster Rahmen bleibt vor der geschlossenen Tür.
    s.geraet_mut().schleuse(rahmen_mit(40, 0x40));
    assert!(!s.geraet().wartend.is_empty(), "ohne RXEN keine Zustellung");
}

#[test]
fn wieder_anschalten_ohne_altlast() {
    let mut s = Steuerwerk::neues(Mock::neu());
    s.anschalten().unwrap();
    s.rahmen_senden(&rahmen_mit(42, 0x50)).unwrap();
    s.abschalten().unwrap();
    s.anschalten().expect("zweiter Anlauf");
    {
        let m = s.geraet();
        assert_eq!(m.reset_zahl, 2, "jedes Anschalten hält zuerst an");
        assert_eq!(m.reg(RDH), 0, "Köpfe stehen nach Reset wieder auf null");
        assert_eq!(m.reg(TDH), 0);
        // Kein Altlasten-Versand: der frische Ring ist leer, die
        // Sende-Maschine hat nichts gefunden.
        assert_eq!(m.gesendet.len(), 1, "nur der echte Rahmen von oben");
    }
    // Nach dem zweiten Anlauf laufen beide Richtungen wieder.
    s.rahmen_senden(&rahmen_mit(43, 0x51)).unwrap();
    s.geraet_mut().schleuse(rahmen_mit(44, 0x52));
    assert_eq!(s.eingang_abholen().unwrap().unwrap(), rahmen_mit(44, 0x52));
    let m = s.geraet();
    assert_eq!(m.gesendet.len(), 2);
    assert_eq!(m.gesendet[1], rahmen_mit(43, 0x51));
}

#[test]
fn link_schau_bemerkt_fallenden_und_kommenden_link() {
    let mut s = Steuerwerk::neues(Mock::neu());
    s.anschalten().unwrap();
    assert!(s.link_schau());
    s.geraet_mut().link = false;
    assert!(!s.link_schau(), "LINKS.UP allein entscheidet");
    assert!(!s.link_oben());
    s.geraet_mut().link = true;
    assert!(s.link_schau());
}

#[test]
fn empfang_bleibt_aus_ohne_link_und_kommt_dann() {
    let mut s = Steuerwerk::neues(Mock::neu());
    s.anschalten().unwrap();
    s.geraet_mut().link = false;
    s.geraet_mut().schleuse(rahmen_mit(60, 0x60));
    assert!(
        s.eingang_abholen().unwrap().is_none(),
        "ohne Link keine Zustellung"
    );
    s.geraet_mut().link = true;
    s.geraet_mut().nachholen();
    assert_eq!(s.eingang_abholen().unwrap().unwrap(), rahmen_mit(60, 0x60));
}

#[test]
fn senden_quittiert_stets_innerhalb_der_grenze() {
    // Guard gegen einen Mock, der nie quittiert: bei korrekt arbeitendem
    // Gerät darf der Treiber nie in SendenOhneQuittung laufen — die
    // Poll-Schleife muss schon im ersten Anlauf durchgehen.
    let mut s = Steuerwerk::neues(Mock::neu());
    s.anschalten().unwrap();
    for i in 0..SEND_GRENZE.min(16) as usize {
        s.rahmen_senden(&rahmen_mit(20, i as u8))
            .expect("DD kommt immer ohne millis()");
    }
    let m = s.geraet();
    assert_eq!(m.gesendet.len(), SEND_GRENZE.min(16) as usize);
    assert_eq!(m.uhr, 0, "kein Pollen nötig — Quittung steht sofort");
}
