//! Ross AHCI (M18-1): gepollter SATA-Blocktreiber für den ich9-ahci —
//! reine `no_std`-Logik auf einer einzigen Naht ([`Geraet`]).
//!
//! Datenblatt-Ersatz: es liegt kein freigegebenes ICH9-Datenblatt vor,
//! deshalb ist jede Registerzahl und jedes Protokollverhalten gegen drei
//! gespiegelte Quellen verifiziert (Ablage `.tmp/ross/m18/ahci/referenzen`):
//!
//! * QEMU 10.0.13 `hw/ide/ahci.c` + `hw/ide/ahci-internal.h` — der
//!   Emulator, gegen den der Abnahmetest anläuft;
//! * QEMU 10.0.13 `hw/ide/core.c` — die ATA-Geräteseite (Identify-Bild,
//!   LBA48-Zerlegung, Completion-Status);
//! * Linux `drivers/ata/ahci.h` — die unabhängige Zweitquelle für dasselbe
//!   Raster (beide Spiegel stimmen in jedem Wort überein).
//!
//! Verifizierte Grundlagen (Auswahl, je mit Fundstelle im Spiegel):
//!
//! * Raster: Port-Blocks bei 0x100 mit **Schrittweite 0x80**; PxCI sitzt
//!   bei 0x38, PxSERR/‑SACT bei 0x30/0x34 (`AHCI_PORT_ADDR_OFFSET_LEN`,
//!   Linux `PORT_CMD_ISSUE = 0x38`).
//! * Inbetriebnahme: GHC.Bit 0 resetet und löscht sich selbst; danach
//!   GHC = AE (Bit 31). Port: Kommando-Liste (1 KiB) und FIS-Puffer
//!   (256 B) eintragen, PxCMD FRE|ST — QEMU setzt darauf LIST_ON/FIS_ON
//!   (read-only-Bits) und schickt sofort das erste Reg-D2H-FIS
//!   (`ahci_cond_start_engines`, `ahci_init_d2h`).
//! * Geraeterkennung über **PxSIG**, nicht über PxSSTS: QEMU setzt SSTS
//!   nie (einziges Vorkommen im Spiegel: Reset auf 0), PxSIG wird durch
//!   das erste D2H-FIS auf 0x0000_0101 (Platte) oder 0xEB14_0101 (CD)
//!   gehoben, leer 0 bzw. 0xFFFF_FFFF. Auf echter ICH9-Hardware ist SIG
//!   dieselbe Signaturquelle, deshalb funktioniert beides.
//! * Befehle: Kopf 32 B (opts/prdtl [31:16], C-Feld [4:0] = 16, Bit 6 =
//!   Speicher->Geraet), Command-Tabelle bei `tbl_addr`: 64 B FIS (Typ
//!   0x27, Flag-Byte 0x80, Bytes 4-6/8-10 = LBA, Byte 7 = 0xE0 LBA48,
//!   Bytes 12/13 = Zähler 16 Bit, 0 ⇒ 65536, Byte 2 = Opcode) und ab
//!   +0x80 PRDT-Einträge zu 16 B (Größe 0-basiert, Bit 31 = MAFE).
//!   IDENTIFY (PIO) läuft über dasselbe PRDT (`ahci_pio_transfer`).
//! * Abschluss: QEMU erledigt Nicht-NCQ-Kommandos synchron; PxCI-Bit
//!   geht aus, PxTFD = (Fehler << 8) | Status (Erfolg: 0x50 READY|DSC;
//!   Abbruch: Fehler 4 ABRT, Status ERR|DRDY|DSC). Der Treiber pollt
//!   PxCI/PTFD und ist damit gegen asynchrone Hardware ebenso korrekt.
//!
//! Jeder Port wird nur solange angelassen, wie er erkennt; es läuft
//! stets genau eine Port-Engine, deshalb teilen sich die untersuchten
//!Ports dieselbe Kommando-Liste und denselben FIS-Puffer — ein stehender
//!Engine fasst den Speicher nicht mehr an (QEMU: `ahci_unmap_*` beim
//!Anhalten; AHCI: Freeze nach ST/FRE-Klar).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod regs;
mod treiber;

pub use treiber::{Scheibe, Steuerwerk};

/// Sektorgröße der ATAPI-freien Plattenpfads — ATAPI/CD wird nicht
/// unterstützt und meldet [`Fehler::FremdeSignatur`].
pub const SEKTOR_GROESSE: usize = 512;

/// Geräte-Seite der Naht: MMIO-Worte, Roh-DMA in den Adressraum des
/// Controllers, Seitengabe und Wanduhr — dieselbe Form wie bei
/// `rossnvme`/`rossusb`, damit der Kernel eine einzige Umsetzung pflegt.
///
/// Alle Adressen sind physisch; Übergriffe meldet die Naht durch Panik,
/// der Treiber sendet ausschließlich Seiten, die er selbst geliehen hat.
pub trait Geraet {
    /// 32-Bit-Register lesen (Offset aus `regs`, absolut ab BAR-Basis).
    fn reg_lesen(&mut self, off: u32) -> u32;
    /// 32-Bit-Register schreiben.
    fn reg_schreiben(&mut self, off: u32, wert: u32);
    /// Bytes aus dem Adressraum des Controllers lesen.
    fn phys_lesen(&mut self, adr: u64, ziel: &mut [u8]);
    /// Bytes in den Adressraum des Controllers schreiben.
    fn phys_schreiben(&mut self, adr: u64, quelle: &[u8]);
    /// Gibt eine nullgefüllte, seitengroß ausgerichtete physische Seite
    /// her. Ross gibt Seiten nicht zurück — sie leben bis zum Treiberende.
    fn seite_allozieren(&mut self) -> Result<u64, Fehler>;
    /// Wanduhr in Millisekunden seit Systembeginn.
    fn millis(&mut self) -> u64;
}

/// Fehler des Treibers — jeder nennt die Stelle, an der er auftrat
/// (S-3: kein Pfad endet namenlos).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fehler {
    /// CAP passt nicht zum SATA-Pfad: AHCI-Modus-Bit fehlt oder die
    /// SATA-Geschwindigkeiten stehen auf 0 — Anschalten endet sofort.
    RasterUnbekannt,
    /// GHC.Bit 0 ging im Budget nicht aus — die Steuerung resetet nicht.
    ResetHaeltNicht,
    /// Der Seitenallokator gab keine frische Seite heraus.
    KeineSeite,
    /// Kein implementierter Port trägt eine Platten-Signatur.
    KeinGeraet,
    /// Ein Port antwortete, aber nicht als Platte: CD-Signatur
    /// (0xEB14_0101) oder ein unbekannter Signaturwert — der Wert steht
    /// im Fehler, geraten wird nichts.
    FremdeSignatur(u32),
    /// Die Port-Engines (LIST_ON/FIS_ON) kamen nach Anlassen nicht an —
    /// der Feldname im Fehler sagt, welche ausblieb.
    StartVerweigert(&'static str),
    /// BSY oder DRQ ging vor dem Befehl nicht weg — das Gerät rührt
    /// sich nicht (Ort nennt den wartenden Schritt).
    GeratNichtBereit(&'static str),
    /// Ein Warten lief ins Poll-Budget (Ort im Namen).
    Zeitablauf(&'static str),
    /// Fatalfelder in PxIS (Bus-/Schnittstellenstörung) — der Wert ist
    /// der ausgelesene Status, nichts wird erneut versucht.
    Bus(&'static str, u32),
    /// Das ATA-Gerät meldete ERR im Statuswort: (Ort, Fehlerregister,
    /// Statusregister) — Werte sind ausgelesen, nicht gedeutet.
    Ata(&'static str, u8, u8),
    /// Harte Grenze verletzt (Bereich, Länge, Ausrichtung) — benannt.
    Grenze(&'static str),
}
