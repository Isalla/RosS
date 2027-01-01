//! Ross Netzwerk-Geraet (M2-15): Intel-e1000-Treiber, no_std. Seit
//! M3-4 trägt der Crate auch die Paketschicht [`paket`] (IPv4/UDP/TCP
//! als reine Logik) und Datagramm-Pfade durch den Ring
//! (`udp_abschicken`/`udp_abholen`) — Beweise: `tests/paketgold.rs`
//! und `tests/mockbetrieb.rs`, Regeln: `docs/14`.
//!
//! Mustertreu zu `rossnvme`/`rosshda`: der Treiber kennt kein UEFI, kein
//! PCI und keinen Allocator — er arbeitet auf einer einzigen Naht
//! [`Geraet`] (Registerzugriff 32 Bit, DMA-Rohstoff, Seitenrahmen,
//! Millisekunden-Wanduhr) und ist gegen einen QEMU-getreuen Mock
//! vollständig prüfbar (`tests/mockbetrieb.rs`).
//!
//! Alle Zahlen sind dreifach verifiziert: Intel 8254x-SDM (von QEMUs
//! `e1000.c` selbst als Referenz genannt), QEMU-Sourcespiegel
//! `hw/net/e1000.c`, `hw/net/e1000x_common.c`, `hw/net/e1000_regs.h`,
//! `hw/net/e1000x_regs.h` (Zweig master, Stand 18.12.2026) und die
//! Abnahme unter `-device e1000` (`docs/09`). Kernpunkte:
//!
//! * Legacy-Descriptors: 16 Byte. TX: Puffer@0, `laenge|cso<<16|cmd<<24`
//!   @8 (cmd-Bits: EOP 0x01, IFCS 0x02, RS 0x08), Status byte12
//!   (DD = 0x01) — QEMUs Rücklesepfad schreibt genau dort.
//! * RX: Puffer@0, Laenge u16@8, Status byte12 (DD 0x01, EOP 0x02,
//!   IXSM 0x04). QEMU liefert nur, wenn Link oben, RCTL.EN gesetzt und
//!   Bus-Master aktiv ist; ein Descriptor mit Pufferadresse 0 wird
//!   uebersprungen (Intel-Doc), und RDH laeuft ueber RDLEN/16 um.
//! * Ringlaenge: TDLEN/RDLEN werden bei QEMU mit 0xfff80 maskiert —
//!   8 Descriptor (128 B) sind das kleinste rasterfeste Ringmass.
//! * MAC: Woerter 0..2 des EEPROMs (Wort i = mac[2i] | mac[2i+1]<<8),
//!   gelesen ueber EERD (START 1<<0, DONE 1<<1, Adresse <<8, Daten <<16).
//! * Link: STATUS.LU = Bit 1 (0x02); QEMU setzt ihn nach Reset von
//!   selbst, sobald das Netdev haengt. CTRL.SLU = 0x40.
//! * Tueren: TDT-Schreiben startet den Versand (wie TCTL-Schreiben);
//!   RDT-Schreiben und RCTL-Schreiben angeln nachtraeglich Pakete ab.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod http;
pub mod lausch;
pub mod neun_zehn;
pub mod paket;
mod regs;
mod treiber;
pub mod verbindung;

pub use treiber::{
    ArpFrage, Eingang, Geraet, Steuerwerk, TcpFang, UdpFang, TCP_DATEN_MAX, UDP_DATEN_MAX,
};

/// Absender-/Empfaengerangabe eines Rahmens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Adresse {
    /// Sechs Byte Ethernet-MAC.
    pub mac: [u8; 6],
    /// Vier Byte IPv4.
    pub ip: [u8; 4],
}

/// Was [`Steuerwerk::rahmen_abholen`] in einem empfangenen Rahmen erkennt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rahmen {
    /// ARP-Op-Code 1: Jemand fragt "wer hat IP?".
    ArpAnfrage {
        /// Absenderangabe im ARP-Body.
        senden: Adresse,
        /// Nach dieser IP wurde gefragt.
        wer: [u8; 4],
    },
    /// ARP-Op-Code 2: Antwort auf eine Anfrage.
    ArpAntwort {
        /// Absenderangabe im ARP-Body.
        senden: Adresse,
    },
    /// ARP mit unbekanntem Op-Code (weder 1 noch 2).
    ArpUnbekannt(u16),
    /// Ether-Typ ohne ARP oder unbekannter Op-Code — nur gemeldet.
    SonstigerEthertyp(u16),
}

/// Was der Treiber ueber das Geraet weiss.
#[derive(Debug, Default, Clone, Copy)]
pub struct Befund {
    /// MAC aus dem EEPROM (Woerter 0..2).
    pub mac: [u8; 6],
    /// Link-Status bei der letzten Schau.
    pub link_oben: bool,
    /// Versendete Rahmen mit Doone-Bestaetigung.
    pub gesendet: u32,
    /// Abgeholte Rahmen.
    pub empfangen: u32,
}

/// Fehler des Treibers — jeder nennt die Stelle, an der er auftrat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fehler {
    /// Register-/EEPROM-Zugriff brachte nie das Erwartete (Budget auf
    /// der Wanduhr verstrichen) — Geraet antwortet nicht.
    GeraetAntwortetNicht(&'static str),
    /// Kein Link ueber das Link-Budget — Kabel/Netdev fehlt.
    KeinLink,
    /// Versand ohne Quittung im Budget (TCTL.EN fehlt, Ring tot).
    SendenOhneQuittung,
    /// Zu lang fuer den 256-Byte-RX-Puffer — M3 macht Puffer groesser.
    RahmenZuLang,
    /// Empfangener Rahmen laesst sich nicht lesen (Laenge/Felder).
    FehlerhafterRahmen,
    /// Rücklese-Guard: Ring oder Tor sitzt nicht wie hingeschrieben.
    RingAusDerFassung,
}
