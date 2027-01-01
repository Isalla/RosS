//! Treiberkern für Intel 82599ES 10-gigabit (Geräte-Kennung 0x10FB).
//!
//! Zweiter Treiberkern neben dem e1000 (`crate::treiber`); teilt die
//! einzige Geräte-Naht [`Geraet`] — Registerzugriff 32 Bit,
//! Gast-Rohstoff, Seitenrahmen, Millisekunden-Wanduhr.
//!
//! Beweislage nach `docs/41` M22-Beweisregel: das Intel-82599-Datenblatt
//! liegt auf diesem Rechner nicht als Text vor (kein PDF-Werkzeug); die
//! Dreifach-Belegung tragen ersatzweise drei unabhängige, felderprobte
//! Treiber — Linux `drivers/net/ethernet/intel/ixgbe`, DPDK
//! `drivers/net/ixgbe/base/ixgbe_type.h`, FreeBSD `sys/dev/ixgbe`
//! (Spiegel unter `.tmp/ross/m22/spiegel/`, Werte identisch). QEMU
//! modelt keinen 82599 (`e1000x`-Familie nur 82575/82576/I210, deren
//! Ringblöcke liegen auf anderen Basen — 0xC000/0xE000 statt
//! 0x1000/0x6000) — der Logik-Beweis läuft gegen einen datenblatt-treuen
//! Host-Mock (`tests/neun_zehn_mock.rs`), die Silizium-Abnahme gegen die
//! eingebaute 82599ES via vfio-pci (M22-2/M22-3).
//!
//! Bewusst NICHT gesetzt (unverifiziert oder auf dieser Bahn
//! wirkungslos): `HLREG0` (RXEN/TXEN/MAXFRS-Felder — in Linux, DPDK und
//! FreeBSD nirgends referenziert; Ein-/Auspfad laufen über
//! `RXCTRL.RXEN` und `DMATXCTL.TE`), `RXDESC` (kein Zeuge schreibt es;
//! Advanced gilt per `SRRCTL.DESCTYPE`), `RDRXCTL` (Linux setzt
//! 82599-seitig nur CRCSTRIP|RSCACKC|FCOE_WRFIX — die RSC-Bits gehören
//! zur Segment-Zusammenfassung, die dieser Kern nicht benutzt),
//! `RXPBSIZE`/`RXPOFFMX`/`RTRPCS` (Linux schreibt sie nur in
//! VMDq-Konfigurationen; die 1-Queue-Bahn der 82599 berührt sie nicht).
//!
//! EEPROM-Pfad (`EERD`-Bitbang) ist ausgespart: MAC-Quelle ist allein
//! `RAL(0)`/`RAH(0)` mit `AV`-Prüfung, fail-closed bei `AV == 0`.

use crate::treiber::Geraet;
use crate::Fehler;

/// Ringlänge: 8 Deskriptoren je Runde — rasterfest, wie im e1000-Kern.
pub const RING: usize = 8;
/// Deskriptorgröße Advanced-Format: 16 Byte (Union-Deklaration in allen
/// drei Zeugen identisch).
pub const BESCH_SIZE: usize = 16;
/// Empfangszellengröße in Bytes. Das Feld `SRRCTL.BSIZEPKT` trägt die
/// Größe in 1-KiB-Einheiten UNGESCHOBEN in Bits 6:0 (Linux
/// `BSIZEPKT_SHIFT 10` ist der Rechts-Schiebebetrag beim Entnehmen,
/// QEMU-igb `/* Shift _right_ */` bestätigt dieselbe Lesart).
pub const ZELLEN_GROESSE: usize = 2048;

// ---------------------------------------------------------------------------
// Register (DWord, Relativadresse BAR0; je Zahl: Linux ≡ DPDK ≡ FreeBSD)
// ---------------------------------------------------------------------------

/// `CTRL`: Steuerung.
pub const CTRL: u32 = 0x0000;
/// `CTRL.LNK_RST`: MAC-Link-Reset — Linux wählt ihn, solange der Link
/// unten ist; bei obenem Link nimmt es stattdessen `RST` (ein
/// `LNK_RST` würde den PHY mitreißen).
pub const CTRL_LNK_RST: u32 = 0x0000_0008;
/// `CTRL.RST`: Port-Reset; bleibendes Clear zeigt Abschluss.
pub const CTRL_RST: u32 = 0x0400_0000;
/// `CTRL.RST_MASK`: beide Reset-Bits — Linux pollt den Clear gegen
/// diese Maske (`IXGBE_CTRL_RST_MASK = LNK_RST | RST`).
pub const CTRL_RST_MASK: u32 = CTRL_LNK_RST | CTRL_RST;

/// `STATUS`: Grundzustand. Der 82599 führt HIER kein Link-Bit (nur
/// LAN-ID/GIO) — Link kommt allein aus `LINKS`.
pub const STATUS: u32 = 0x0008;

/// `CTRL_EXT`: erweiterte Steuerung.
pub const CTRL_EXT: u32 = 0x0018;
/// `CTRL_EXT.DRV_LOAD`: Treiber aktiv — Linux schreibt und prüft es.
pub const CTRL_EXT_DRV_LOAD: u32 = 0x1000_0000;

/// `EIMC`: Interrupt-Maske löschen, Ursachen 0..31. Achtung: der 82599
/// hat andere Lagen als der e1000 (kein `ICR`/`0xF8`)!
pub const EIMC: u32 = 0x0888;
/// `EIMC_EX(0)`: Maske löschen, Ursachen 32..47. Linux `ixgbe_down`
/// für 82599EB: EIMC 0xFFFF0000, EIMC_EX(0..1) ~0.
pub const EIMC_EX_0: u32 = 0x0AB0;
/// `EIMC_EX(1)`: Maske löschen, Ursachen 48..63.
pub const EIMC_EX_1: u32 = 0x0AB4;
/// `EICR`: Interrupt-Grund (lesend quittierend).
pub const EICR: u32 = 0x0800;

/// `RAL(0)`: MAC niedrig (Blocksockel 0x5400, RAR-Paarabstand 8).
pub const RAL: u32 = 0x5400;
/// `RAH(0)`: MAC hoch + Gültigkeit.
pub const RAH: u32 = 0x5404;
/// `RAH.AV`: Adresse gültig — fail-closed bei 0.
pub const RAH_AV: u32 = 0x8000_0000;

/// `FCTRL`: Filter-Steuerung.
pub const FCTRL: u32 = 0x5080;
/// `FCTRL.UPE`: Unicast-Promiskuit. Achtung: andere Bits als beim
/// e1000 — Linux ≡ DPDK ≡ FreeBSD: MPE 0x100, UPE 0x200, BAM 0x400.
pub const FCTRL_UPE: u32 = 0x0000_0200;
/// `FCTRL.BAM`: Broadcast-Rahmen empfangen.
pub const FCTRL_BAM: u32 = 0x0000_0400;
/// `FCTRL.MPE`: Multicast-Promiskuit.
pub const FCTRL_MPE: u32 = 0x0000_0100;

/// `RDBAL(0)`: Empfangs-Ring-Basis niedrig (Blocksockel 0x1000,
/// Ringregisterabstand 0x40).
pub const RDBAL: u32 = 0x1000;
/// `RDBAH(0)`: Basis hoch.
pub const RDBAH: u32 = 0x1004;
/// `RDLEN(0)`: Ringlänge in Bytes.
pub const RDLEN: u32 = 0x1008;
/// `RDH(0)`: Kopf (Gerät).
pub const RDH: u32 = 0x1010;
/// `RDT(0)`: Schwanz (Treiber).
pub const RDT: u32 = 0x1018;
/// `RXDCTL(0)`: Ring-Steuerung.
pub const RXDCTL: u32 = 0x1028;
/// `RXDCTL.ENABLE`: Empfangs-Ring scharf.
pub const RXDCTL_ENABLE: u32 = 0x0200_0000;
/// `RXDCTL.SWFLSH`: Rückmelde-Fluss des Rings anstoßen (Linux
/// `ixgbe_stop_adapter_generic`; Linux ≡ DPDK, Bit 26).
pub const RXDCTL_SWFLSH: u32 = 0x0400_0000;

/// `SRRCTL(0)`: Ring-Zellensteuerung (Blocksockel 0x2100, Abstand 4).
pub const SRRCTL: u32 = 0x2100;
/// `SRRCTL.BSIZEPKT`-Feldmaske (Bits 6:0, 1-KiB-Schritte).
pub const SRRCTL_BSIZEPKT: u32 = 0x0000_007F;
/// `SRRCTL.DESCTYPE_ADV_ONEBUF`: Advanced-Deskriptoren, Ein-Zellen-Paket.
pub const SRRCTL_DESCTYPE_ADV: u32 = 0x0200_0000;

/// `RXCTRL`: Empfangs-Pfad-Steuerung.
pub const RXCTRL: u32 = 0x3000;
/// `RXCTRL.RXEN`: Empfangs-DMA ein — zuletzt, nach allen Ringen
/// (Linux `ixgbe_configure_rx`).
pub const RXCTRL_RXEN: u32 = 0x0000_0001;

/// `LINKS`: Link-Status-Wort.
pub const LINKS: u32 = 0x42A4;
/// `LINKS.UP`: Link oben.
pub const LINKS_UP: u32 = 0x4000_0000;

/// `DMATXCTL`: Sende-Pfad-Steuerung.
pub const DMATXCTL: u32 = 0x4A80;
/// `DMATXCTL.TE`: Sende-DMA ein — VOR den Ring-Freigaben (Linux
/// `ixgbe_configure_tx` schreibt TE vor dem `configure_tx_ring`-Lauf).
pub const DMATXCTL_TE: u32 = 0x0000_0001;

/// `TDBAL(0)`: Sende-Ring-Basis niedrig (Blocksockel 0x6000,
/// Ringregisterabstand 0x40).
pub const TDBAL: u32 = 0x6000;
/// `TDBAH(0)`: Basis hoch.
pub const TDBAH: u32 = 0x6004;
/// `TDLEN(0)`: Ringlänge in Bytes.
pub const TDLEN: u32 = 0x6008;
/// `TDH(0)`: Kopf (Gerät).
pub const TDH: u32 = 0x6010;
/// `TDT(0)`: Schwanz (Treiber).
pub const TDT: u32 = 0x6018;
/// `TXDCTL(0)`: Ring-Steuerung.
pub const TXDCTL: u32 = 0x6028;
/// `TXDCTL.ENABLE`: Sende-Ring scharf.
pub const TXDCTL_ENABLE: u32 = 0x0200_0000;
/// `TXDCTL.SWFLSH`: Rückmelde-Fluss des Rings anstoßen (Linux
/// `ixgbe_stop_adapter_generic` schreibt es je Sende-Ring; Linux ≡ DPDK).
pub const TXDCTL_SWFLSH: u32 = 0x0400_0000;
/// `TXDCTL.WTHRESH`-Wert 1 in Bits 23:16 (Linux `1u << 16`).
pub const TXDCTL_WTHRESH_1: u32 = 0x0001_0000;
/// `TXDCTL.HTHRESH`-Wert 1 in Bits 15:8 (Linux `(1u << 8)`).
pub const TXDCTL_HTHRESH_1: u32 = 0x0000_0100;
/// `TXDCTL.PTHRESH`-Anteil — Linux schreibt wörtlich `| 32` dazu.
pub const TXDCTL_PTHRESH_32: u32 = 0x0000_0020;

// ---------------------------------------------------------------------------
// Deskriptor-Felder (Advanced-Format). Byte-Lagen aus den
// Union-Deklarationen: TX read buffer_addr@0, cmd_type_len@8,
// olinfo_status@12; TX wb status u32@12. RX read pkt_addr@0,
// hdr_addr@8; RX wb status_error u32@8, length u16@12, vlan u16@14.
// ---------------------------------------------------------------------------

/// Sende-`cmd_type_len`: `DTYP_DATA` (Bits 23:20, Wert 0x3).
pub const TX_DTYP_DATA: u32 = 0x0030_0000;
/// `DCMD_DEXT`: Befehlsfelder erweitert (Advanced).
pub const TX_DCMD_DEXT: u32 = 0x2000_0000;
/// `DCMD_IFCS`: Rahmen-CRC einfügen.
pub const TX_DCMD_IFCS: u32 = 0x0200_0000;
/// `DCMD_RS`: Status rückmelden (Quittung anfordern).
pub const TX_DCMD_RS: u32 = 0x0800_0000;
/// `DCMD_EOP`: Paket-Ende.
pub const TX_DCMD_EOP: u32 = 0x0100_0000;
/// Sende-Rückmeldung `DD` (Bit 0 von `status` u32@12).
pub const TX_STAT_DD: u32 = 0x0000_0001;
/// `olinfo_status.PAYLEN`: Rahmens Länge in Bits 27:14.
pub const TX_PAYLEN_SHIFT: u32 = 14;

/// Empfangs-`status_error` (u32@8): `DD` — Feld abgearbeitet.
pub const RX_STAT_DD: u32 = 0x0000_0001;
/// `EOP` — Paket-Ende; ohne Kopf-Aufteilung immer gesetzt.
pub const RX_STAT_EOP: u32 = 0x0000_0002;

// ---------------------------------------------------------------------------
// Grenzwerte (Zähl-Schritte, nicht Wanduhr — der Beweis muss
// deterministisch bleiben)
// ---------------------------------------------------------------------------

/// Polls bis Reset-Abschluss; Linux `ixgbe_reset_hw_82599` zählt zehn
/// Schritte mit Kurzverzögerung — gleicher Rahmen, dann Fehler.
pub const RESET_GRENZE: u32 = 10;
/// Polls bis `RXDCTL.ENABLE` sichtbar bleibt: Linux
/// `IXGBE_MAX_RX_DESC_POLL` = 10.
pub const RING_SCHARF_GRENZE: u32 = 10;
/// Polls bis Sende-Quittung (`DD`).
pub const SEND_GRENZE: u32 = 10_000;

// ---------------------------------------------------------------------------
// Deskriptor-Byteschicht (Little Endian, 16 Byte je Deskriptor)
// ---------------------------------------------------------------------------

fn besch_feld(d: &[u8; BESCH_SIZE], i: usize) -> u32 {
    u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]])
}

fn set_besch_feld(d: &mut [u8; BESCH_SIZE], i: usize, wert: u32) {
    d[i..i + 4].copy_from_slice(&wert.to_le_bytes());
}

// ---------------------------------------------------------------------------
// Steuerwerk
// ---------------------------------------------------------------------------

/// 82599-Steuerwerk über eine [`Geraet`]-Naht. Die Ablaufpunkte liegen
/// auf Linux `ixgbe_reset`/`ixgbe_configure_tx`/`configure_tx_ring`/
/// `ixgbe_configure_rx`/`configure_rx_ring`/`init_rx_addrs`; die
/// Reihenfolge Sende-DMA vor Ring-Freigaben und Empfangs-DMA zuletzt
/// ist Datenblatt-Pflicht.
pub struct Steuerwerk<G: Geraet> {
    geraet: G,
    /// MAC aus `RAL(0)`/`RAH(0)` (auf `AV` geprüft).
    mac: [u8; 6],
    /// Link-Status der letzten Schau.
    link_oben: bool,
    /// Seite mit TX-Ring (nur Deskriptoren @0).
    send_ring_seit: u64,
    /// Acht Sende-Zellen, je eine Seite — Linux legt die Pufferadresse
    /// frei in den Deskriptor, ein Rahmen ≤ 2 KiB passt in eine Seite.
    send_zell_seiten: [u64; RING],
    /// Seite mit RX-Ring (Deskriptoren @0).
    empf_ring_seit: u64,
    /// Acht Empfangszellen, je eine Seite.
    zell_seiten: [u64; RING],
    /// Nächster abzuholender Deskriptor.
    empf_gelesen: usize,
    /// Nächster Sende-Deskriptor.
    send_naechster: usize,
}

impl<G: Geraet> Steuerwerk<G> {
    pub const fn neues(geraet: G) -> Self {
        Self {
            geraet,
            mac: [0; 6],
            link_oben: false,
            send_ring_seit: 0,
            send_zell_seiten: [0; RING],
            empf_ring_seit: 0,
            zell_seiten: [0; RING],
            empf_gelesen: 0,
            send_naechster: 0,
        }
    }

    /// MAC aus `RAL(0)`/`RAH(0)` (vor [`anschalten`](Self::anschalten)
    /// null).
    pub fn mac(&self) -> [u8; 6] {
        self.mac
    }

    /// Blick aufs Gerät (Beweisbetrieb, Diagnose).
    pub fn geraet(&self) -> &G {
        &self.geraet
    }

    /// Griff aufs Gerät (Beweisbetrieb: Rahmen schleusen, Link stellen).
    pub fn geraet_mut(&mut self) -> &mut G {
        &mut self.geraet
    }

    pub fn link_oben(&self) -> bool {
        self.link_oben
    }

    /// Schaltet das Gerät scharf. Reihenfolge folgt Linux
    /// `ixgbe_reset_hw_82599` (erst `stop_adapter`, dann Reset) und
    /// `ixgbe_configure_*`: Werke anhalten, Reset quittiert, `DRV_LOAD`
    /// gesetzt und zurückgelesen, MAC aus `RAL`/`RAH` (fail-closed bei
    /// `AV == 0`), Link geschaut (fail-closed ohne Link), Filter
    /// gestellt, Sende-DMA ein, Sende-Ring scharf, Empfangs-Ring
    /// scharf, Empfangs-DMA zuletzt.
    pub fn anschalten(&mut self) -> Result<(), Fehler> {
        // 1. Werke anhalten (Linux `ixgbe_stop_adapter_generic`, erster
        //    Schritt jedes 82599-Resets): Empfangspfad aus, Masken zu,
        //    Grund räumen, Ringe abmelden, Sendepfad aus.
        self.werke_anhalten();

        // 2. Reset — Linux `ixgbe_reset_hw_82599` entscheidet nach dem
        //    Link: oben hilft nur die Software-Reset `RST` (ein
        //    `LNK_RST` würde den PHY mitreißen), unten genügt
        //    `LNK_RST`. Immer auf den gelesenen Stand aufgesetzt, dann
        //    Flush (Linux: `IXGBE_WRITE_FLUSH` = EICR-Lesen) und
        //    Clear-Abschluss abzählen.
        let links = self.geraet.reg_lesen(LINKS);
        let schalter = if links & LINKS_UP != 0 {
            CTRL_RST
        } else {
            CTRL_LNK_RST
        };
        let ctrl = self.geraet.reg_lesen(CTRL);
        self.geraet.reg_schreiben(CTRL, ctrl | schalter);
        let _ = self.geraet.reg_lesen(EICR);
        let mut grenze = 0;
        loop {
            if self.geraet.reg_lesen(CTRL) & CTRL_RST_MASK == 0 {
                break;
            }
            grenze += 1;
            if grenze >= RESET_GRENZE {
                return Err(Fehler::GeraetAntwortetNicht("82599 Reset"));
            }
            self.geraet.millis();
        }

        // 3. Treiber aktiv melden; Rücklage ist Bedingung, nicht Wunsch.
        self.geraet.reg_schreiben(CTRL_EXT, CTRL_EXT_DRV_LOAD);
        if self.geraet.reg_lesen(CTRL_EXT) & CTRL_EXT_DRV_LOAD == 0 {
            return Err(Fehler::GeraetAntwortetNicht("82599 DRV_LOAD"));
        }

        // 4. MAC aus RAL(0)/RAH(0); ungültige Adresse ist ein Fehler —
        //    keine Zufalls-MAC-Krücke (Linux' RandomFallback ist dort
        //    Netzkosmetik, hier Pflichtverstoß gegen §17: kein
        //    Inferieren aus Namens-/Adresslage).
        let ral = self.geraet.reg_lesen(RAL);
        let rah = self.geraet.reg_lesen(RAH);
        if rah & RAH_AV == 0 {
            return Err(Fehler::GeraetAntwortetNicht("82599 MAC ungültig"));
        }
        self.mac = [
            ral as u8,
            (ral >> 8) as u8,
            (ral >> 16) as u8,
            (ral >> 24) as u8,
            rah as u8,
            (rah >> 8) as u8,
        ];

        // 5. Link-Schau: ohne Link kein Betrieb. Der 82599 meldet Link
        //    allein in `LINKS.UP` — Linux `ixgbe_check_mac_link_generic`
        //    liest ausschließlich `LINKS` (zweimal hintereinander, um
        //    Prellen zu bemerken); `STATUS` führt hier kein Link-Bit.
        let _ = self.geraet.reg_lesen(LINKS);
        let links = self.geraet.reg_lesen(LINKS);
        self.link_oben = links & LINKS_UP != 0;
        if !self.link_oben {
            return Err(Fehler::KeinLink);
        }

        // 6. Filter: Broadcast + Multicast- und Unicast-Promiskuit
        //    (Linux `ixgbe_set_rx_mode` im Promiskuit-Zweig).
        let fctrl = self.geraet.reg_lesen(FCTRL);
        self.geraet
            .reg_schreiben(FCTRL, fctrl | FCTRL_BAM | FCTRL_MPE | FCTRL_UPE);

        // 7. Sende-DMA ein — VOR allen Ring-Freigaben.
        let dmatxctl = self.geraet.reg_lesen(DMATXCTL);
        self.geraet.reg_schreiben(DMATXCTL, dmatxctl | DMATXCTL_TE);

        // 8. Sende-Ring 0 (Linux `ixgbe_configure_tx_ring`): TXDCTL auf
        //    null (Ring abmelden), Basis/Länge, Kopf und Schwanz null;
        //    dann EIN Schreiben ENABLE|WTHRESH 1|HTHRESH 1|PTHRESH 32
        //    (Linux-Wertebund) und Scharfwerden abzählen (Linux pollt
        //    zehn Schritte).
        self.send_ring_seit = self.geraet.seite_allozieren()?;
        for i in 0..RING {
            self.send_zell_seiten[i] = self.geraet.seite_allozieren()?;
        }
        self.geraet.reg_schreiben(TXDCTL, 0);
        self.geraet.reg_schreiben(TDBAL, self.send_ring_seit as u32);
        self.geraet
            .reg_schreiben(TDBAH, (self.send_ring_seit >> 32) as u32);
        self.geraet.reg_schreiben(TDLEN, (RING * BESCH_SIZE) as u32);
        self.geraet.reg_schreiben(TDH, 0);
        self.geraet.reg_schreiben(TDT, 0);
        self.send_naechster = 0;
        self.geraet.reg_schreiben(
            TXDCTL,
            TXDCTL_ENABLE | TXDCTL_WTHRESH_1 | TXDCTL_HTHRESH_1 | TXDCTL_PTHRESH_32,
        );
        let mut grenze = 0;
        loop {
            if self.geraet.reg_lesen(TXDCTL) & TXDCTL_ENABLE != 0 {
                break;
            }
            grenze += 1;
            if grenze >= RING_SCHARF_GRENZE {
                return Err(Fehler::GeraetAntwortetNicht("82599 TX-Ring"));
            }
            self.geraet.millis();
        }

        // 9. Empfangs-Ring 0 (Linux `ixgbe_configure_rx_ring`): Ring
        //    aus (gelesenen Stand ohne ENABLE zurückschreiben),
        //    Basis/Länge, RDH=RDT=0, SRRCTL Advanced mit 2-KiB-Zellen;
        //    dann ENABLE und Scharfwerden abzählen (`
        //    ixgbe_rx_desc_queue_enable`) — und ERST JETZT alle Zellen
        //    einreichen (Linux füllt nach dem Ring-Enable auf).
        self.empf_ring_seit = self.geraet.seite_allozieren()?;
        for i in 0..RING {
            self.zell_seiten[i] = self.geraet.seite_allozieren()?;
        }
        let rxdctl = self.geraet.reg_lesen(RXDCTL) & !RXDCTL_ENABLE;
        self.geraet.reg_schreiben(RXDCTL, rxdctl);
        self.geraet.reg_schreiben(RDBAL, self.empf_ring_seit as u32);
        self.geraet
            .reg_schreiben(RDBAH, (self.empf_ring_seit >> 32) as u32);
        self.geraet.reg_schreiben(RDLEN, (RING * BESCH_SIZE) as u32);
        self.geraet.reg_schreiben(RDH, 0);
        self.geraet.reg_schreiben(RDT, 0);
        self.empf_gelesen = 0;
        self.geraet.reg_schreiben(
            SRRCTL,
            (ZELLEN_GROESSE as u32 / 1024) & SRRCTL_BSIZEPKT | SRRCTL_DESCTYPE_ADV,
        );
        let rxdctl = rxdctl | RXDCTL_ENABLE;
        self.geraet.reg_schreiben(RXDCTL, rxdctl);
        let mut grenze = 0;
        loop {
            if self.geraet.reg_lesen(RXDCTL) & RXDCTL_ENABLE != 0 {
                break;
            }
            grenze += 1;
            if grenze >= RING_SCHARF_GRENZE {
                return Err(Fehler::GeraetAntwortetNicht("82599 RX-Ring"));
            }
            self.geraet.millis();
        }
        for i in 0..RING {
            self.zelle_einreichen(i)?;
        }

        // 10. Empfangs-DMA zuletzt (Linux `configure_rx`: RXCTRL.RXEN
        //     nach allen Ring-Freigaben).
        let rxctrl = self.geraet.reg_lesen(RXCTRL);
        self.geraet.reg_schreiben(RXCTRL, rxctrl | RXCTRL_RXEN);
        Ok(())
    }

    /// Werke anhalten nach Linux `ixgbe_stop_adapter_generic` (erster
    /// Schritt jedes 82599-Resets): Empfangspfad aus (`RXCTRL.RXEN`
    /// clear), Interrupt-Masken löschen (`EIMC ~0` deckt den
    /// 82599EB-Zweig von `ixgbe_irq_disable` vollständig ab, dazu beide
    /// EX-Banken), offenen Grund per `EICR`-Lesen räumen (ist zugleich
    /// der Flush), Sende-Ringe mit `SWFLSH` und Empfangs-Ringe mit
    /// `ENABLE`-clear + `SWFLSH` abmelden, Sende-DMA aus.
    fn werke_anhalten(&mut self) {
        let rxctrl = self.geraet.reg_lesen(RXCTRL);
        self.geraet.reg_schreiben(RXCTRL, rxctrl & !RXCTRL_RXEN);
        self.geraet.reg_schreiben(EIMC, u32::MAX);
        self.geraet.reg_schreiben(EIMC_EX_0, u32::MAX);
        self.geraet.reg_schreiben(EIMC_EX_1, u32::MAX);
        let _ = self.geraet.reg_lesen(EICR);
        self.geraet.reg_schreiben(TXDCTL, TXDCTL_SWFLSH);
        let rxdctl = self.geraet.reg_lesen(RXDCTL);
        self.geraet
            .reg_schreiben(RXDCTL, (rxdctl & !RXDCTL_ENABLE) | RXDCTL_SWFLSH);
        let dmatxctl = self.geraet.reg_lesen(DMATXCTL);
        self.geraet.reg_schreiben(DMATXCTL, dmatxctl & !DMATXCTL_TE);
    }

    /// Dichtmachen: derselbe Anhalte-Pfad wie vor dem Reset —
    /// Empfangspfad aus, Masken zu, Ringe abmelden, Sende-DMA aus.
    pub fn abschalten(&mut self) -> Result<(), Fehler> {
        self.werke_anhalten();
        Ok(())
    }

    /// Schreibt Zelle `idx` als empfangbereit in den Ring und zieht das
    /// Tor nach (Linux `alloc_rx_buffers`: Adresse ungeschoben, Länge
    /// am neuen Deskriptor null, RDT = letzter gefüllter Platz).
    fn zelle_einreichen(&mut self, idx: usize) -> Result<(), Fehler> {
        let mut d = [0u8; BESCH_SIZE];
        d[..8].copy_from_slice(&self.zell_seiten[idx].to_le_bytes());
        // hdr_addr (Bytes 8..16) bleibt 0 — keine Kopfspaltung; Status
        // und Länge stehen per Konstruieren auf null.
        let ziel = self.empf_ring_seit + (idx * BESCH_SIZE) as u64;
        self.geraet.phys_schreiben(ziel, &d);
        self.geraet.reg_schreiben(RDT, idx as u32);
        if self.geraet.reg_lesen(RDT) != idx as u32 {
            return Err(Fehler::RingAusDerFassung);
        }
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Senden
    // -----------------------------------------------------------------------

    /// Sendet einen Rahmen über Queue 0: Daten ins Sendefeld,
    /// Advanced-Deskriptor (DTYP_DATA|DEXT|IFCS|RS|EOP, PAYLEN im
    /// `olinfo_status`), Tor `TDT` auf den gefüllten Platz, Quittung
    /// `DD` abzählen.
    pub fn rahmen_senden(&mut self, rahmen: &[u8]) -> Result<(), Fehler> {
        if rahmen.is_empty() || rahmen.len() > ZELLEN_GROESSE {
            return Err(Fehler::RahmenZuLang);
        }
        let idx = self.send_naechster % RING;
        // Sendezelle: eigene Seite je Deskriptor — die Pufferadresse
        // steht frei im Deskriptor (Linux), an ein Feldraster im
        // Ring ist der Ring nicht gebunden.
        let feld = self.send_zell_seiten[idx];
        self.geraet.phys_schreiben(feld, rahmen);

        let mut d = [0u8; BESCH_SIZE];
        d[..8].copy_from_slice(&feld.to_le_bytes());
        set_besch_feld(
            &mut d,
            8,
            TX_DTYP_DATA | TX_DCMD_DEXT | TX_DCMD_IFCS | TX_DCMD_RS | TX_DCMD_EOP,
        );
        set_besch_feld(&mut d, 12, (rahmen.len() as u32) << TX_PAYLEN_SHIFT);
        let lage = self.send_ring_seit + (idx * BESCH_SIZE) as u64;
        self.geraet.phys_schreiben(lage, &d);

        self.send_naechster += 1;
        self.geraet.reg_schreiben(TDT, idx as u32);
        // Rücklese-Guard: Tor sitzt, wo hingeschrieben.
        if self.geraet.reg_lesen(TDT) != idx as u32 {
            return Err(Fehler::RingAusDerFassung);
        }

        // Quittung: DD im write-back-Feld status u32@12.
        let mut grenze = 0;
        loop {
            let mut d = [0u8; BESCH_SIZE];
            self.geraet.phys_lesen(lage, &mut d);
            if besch_feld(&d, 12) & TX_STAT_DD != 0 {
                break;
            }
            grenze += 1;
            if grenze >= SEND_GRENZE {
                return Err(Fehler::SendenOhneQuittung);
            }
            self.geraet.millis();
        }
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Empfangen
    // -----------------------------------------------------------------------

    /// Holt den nächsten Rahmen, wenn das Gerät einen abgelegt hat.
    /// Gültigkeit entscheidet ALLEIN das Geräte-Statuswort (DD und EOP
    /// gesetzt), die Länge allein das Rückmeldefeld u16@12 — aus dem
    /// Rahmeninhalt wird nichts erschlossen (§17).
    pub fn eingang_abholen(&mut self) -> Result<Option<alloc::vec::Vec<u8>>, Fehler> {
        let idx = self.empf_gelesen % RING;
        let lage = self.empf_ring_seit + (idx * BESCH_SIZE) as u64;
        let mut d = [0u8; BESCH_SIZE];
        self.geraet.phys_lesen(lage, &mut d);
        let status = besch_feld(&d, 8);
        if status & (RX_STAT_DD | RX_STAT_EOP) != (RX_STAT_DD | RX_STAT_EOP) {
            return Ok(None);
        }
        let laenge = u16::from_le_bytes([d[12], d[13]]) as usize;
        if laenge == 0 || laenge > ZELLEN_GROESSE {
            return Err(Fehler::FehlerhafterRahmen);
        }
        let mut rahmen = alloc::vec![0u8; laenge];
        self.geraet.phys_lesen(self.zell_seiten[idx], &mut rahmen);
        self.empf_gelesen += 1;
        // Verbrauchte Zelle sofort neu einreichen (schreibt den
        // Deskriptor frisch — Status damit zurück auf null).
        self.zelle_einreichen(idx)?;
        Ok(Some(rahmen))
    }

    /// Link-Schau zwischendurch (Gerät kann fallen gehen); wie oben
    /// allein nach `LINKS.UP`, Doppellesen gegen Prellen.
    pub fn link_schau(&mut self) -> bool {
        let _ = self.geraet.reg_lesen(LINKS);
        let links = self.geraet.reg_lesen(LINKS);
        self.link_oben = links & LINKS_UP != 0;
        self.link_oben
    }
}
