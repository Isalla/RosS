//! Ross USB-Geraet (M18-2): xHCI-Host-Controller mit HID-Boot-Tastatur, no_std.
//!
//! Mustertreu zu `rossnvme`/`rosshda`/`rossnet`: der Treiber kennt kein
//! UEFI, kein PCI und keinen Allocator — er arbeitet auf einer einzigen
//! Naht [`Geraet`] (Registerzugriff 32 Bit, DMA-Rohstoff, Seitenrahmen,
//! Millisekunden-Wanduhr) und ist gegen einen QEMU-getreuen Mock
//! vollständig prüfbar (`tests/mockbetrieb.rs`).
//!
//! Alle Zahlen sind gegen den QEMU-Sourcespiegel `hw/usb/hcd-xhci.c`,
//! `hw/usb/quirks-hcd.h`-Nachbar `qemu-xhci-intern.h`, `hw/usb/dev-hid.c`
//! und `hw/usb/hid.c` (Referenzen unter `.tmp/ross/m18/usb-hid/
//! referenzen/`, Stand 30.12.2026) zeilengenau verifiziert. Kernpunkte:
//!
//! * Register-Raster (qemu-xhci): Capabilities @0x00 (CAPLENGTH 0x40),
//!   operational @0x40, PORTSC(p) @0x440+0x10*(p-1), Runtime @0x1000
//!   (MFINDEX, Interrupter0: IMAN @0x1020, ERSTSZ @0x1028, ERSTBA
//!   @0x1030/34, ERDP @0x1038/3c), Doorbell @0x2000+4*slot.
//! * HCSPARAMS1 (Cap 0x04) zählt **ohne -1**: Slots [7:0], Intrs [15:8],
//!   Ports [31:24] (`xhci_cap_read`: `(numports<<24)|(numintrs<<8)|numslots`).
//!   CONFIG = min(Slots, 32).
//! * HCRST (USBCMD Bit 1) setzt usbsts=HCH und löscht CRCR/DCBAAP/CONFIG;
//!   RUN (Bit 0) ist erst nach konfigurierten Ringen + CONFIG erlaubt.
//! * Kommando-/Transfer-Ringe brauchen zwingend eine Link-TRE an der
//!   Ring-Endstelle (Toggle TC=1): QEMUs Ring-Folgepointer kennt kein
//!   ringinternes Umlaufen, er folgt nur der Link-TRE (TR_LINK_LIMIT 32).
//! * Der Ereignis-Ring ist bei qemu-xhci ein **flacher** Ringspeicher:
//!   ERSTBA zeigt auf ein Segment {lo, hi, size}, size 16..=4096, ERSTSZ
//!   muss 1 sein (sonst HCE-Tod); Producer umläuft mod size mit
//!   PCS-Toggle — keine Link-TRE, kein Rückschritt.
//! * Ereignisse setzen IMAN.IP und USBSTS.EINT und setzen/erhalten
//!   ERDP.EHB; IP ist Write-1-to-Clear. Ohne Interrupt-Enable (IMAN.IE,
//!   USBCMD.INTE bleiben 0) bleibt der IRQpfad still — Ross pollt.
//! * Steueruebertragung = Kette SETUP(IDT, Länge 8) → DATA(CH=1) →
//!   STATUS; QEMUs Kettenregel: SETUP verkettet implizit, Ende der
//!   Kette ist die erste TRE ohne CH-Bit außerhalb der SETUP-Phase.
//!   Fehler melden auf DER TRE, an der der Fehler hochläuft (ptr-Feld
//!   des Ereignisses), Erfolg auf der STATUS-TRE.
//! * usb-kbd (QEMU): VID 0x0627 PID 0x0001, Full-Speed,
//!   bMaxPacketSize0 8, Interface 0 Klasse 03/01/01 (Boot-Tastatur),
//!   EP 0x81 interrupt-IN mps 8 bInterval 0x0a; Boot-Protokoll-Berichte
//!   sind immer volle 8 Byte (Modifier, 0, sechs Usage-Codes).

#![no_std]
#![forbid(unsafe_code)]

pub mod hid;
mod regs;
mod treiber;

pub use hid::{flanke, Bericht, Taste, Zustand, BERICHT_B, MODIFIER_USAGE_BASIS};
pub use treiber::{Geraet, Geraetekennung, Steuerwerk};

/// Fehler des Treibers — jeder nennt die Stelle, an der er auftrat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fehler {
    /// Capability-Layout nicht wie verifiziert (CAPLENGTH/REVISION) —
    /// das Raster passt nicht zu qemu-xhci, Anschalten endet sofort.
    RasterUnbekannt,
    /// USBSTS.HCE gesetzt — Controllerfehler; der Host meldet seinen
    /// eigenen Fehler, nichts wird erneut versucht.
    Controllerfehler(&'static str),
    /// USBSTS.CNR gesetzt — der Controller verweigert den Betrieb.
    NichtBereit,
    /// HCH ging nach HCRST/RUN im Budget nicht an/aus — der Controller
    /// hält nicht oder startet nicht.
    HaltVerweigert(&'static str),
    /// PAGESIZE bit0 fehlt — 4-KiB-Segmente sind nicht erlaubt.
    Seitengroesse,
    /// Der Seitenallokator gab keine frische Seite heraus.
    KeineSeite,
    /// Kein Gerät an einem Port (CCS fehlt im Scan-Budget).
    KeinGeraet,
    /// Port-Reset brachte PP/PED/PLS=U0 nicht im Budget.
    PortReset,
    /// Ein xHC-Kommando endete mit Fehler-CCODE (Wert aus dem Ereignis).
    Kommando(&'static str, u32),
    /// Steueruebertragung scheiterte (STALL/Transaktion) — CCODE-Wert
    /// aus dem Ereignis, Ort im Namen.
    Steueruebertragung(&'static str, u32),
    /// Descriptor unbrauchbar: zu lang, Kopf/Kette schlief nicht,
    /// deklarierte Länge wurde unterschritten, oder mps0 passt nicht.
    Deskriptor(&'static str),
    /// Der Descriptor ist wohlgeformt, enthält aber keine
    /// Boot-Tastatur-Schnittstelle (Klasse 03, Subklasse 01, Protokoll 01).
    KeinTastaturInterface,
    /// An der Boot-Tastatur-Schnittstelle fehlt ein interrupt-IN-Endpunkt.
    KeinMeldepunkt,
    /// Ereignis ausblieb im Wanduhr-Budget — Gerät antwortet nicht.
    Zeitueberschreitung(&'static str),
    /// Rücklese-Guard: Ring, Kontext oder Register steht nicht so da,
    /// wie hingeschrieben wurde (glauben ist keine Prüfung).
    RingAusDerFassung,
    /// Ereignis meldet einen gekürzten Bericht — Boot-Tastaturen liefern
    /// immer volle 8 Byte; ein Teilstück wird nicht interpretiert (§17).
    VerkuerzterBericht,
    /// Gerät wurde getrennt oder der Endpunkt hielt an — die
    /// USB-Eingabe ist beendet, der Treiber versucht nichts nach.
    GeraetWeg(&'static str, u32),
}
