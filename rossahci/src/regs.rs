//! Register-Raster und Bit-Konstanten des AHCI — jede Zahl gegen QEMUs
//! `hw/ide/ahci.c` + `hw/ide/ahci-internal.h` (10.0.13) und Linux'
//! `drivers/ata/ahci.h` verifiziert; beide Spiegel sind sich einig
//! (Crate-Kopf in `lib.rs`).

/* ---------- Globalsteuerung (absolut ab BAR-Basis) ---------- */

/// CAP: Fähigkeiten. QEMU (`ahci_reg_init`): Nummernfelder
/// Slots [12:8] (Plätze − 1), max. Geschwindigkeit [23:20],
/// Bit 18 „AHCI-only".
pub(crate) const CAP: u32 = 0x00;
/// CAP.Bit 18 (`HOST_CAP_AHCI`/`HOST_CAP_ONLY`): Steuerung spricht den
/// AHCI-Registerblock — ohne dieses Bit ist sie Legacy-IDE und der
/// Treiber endet sofort (`RasterUnbekannt`).
pub(crate) const CAP_NUR_AHCI: u32 = 1 << 18;
/// CAP [23:20]: unterstützte SATA-Generation; 0 heißt „keine" und ist
/// für einen SATA-Blockpfad ein Ausschlussgrund.
pub(crate) const CAP_SCHNELL_SHIFT: u32 = 20;
/// CAP [12:8]: Kommandoplätze − 1 (AHCI meldet immer 31 → 32 Plätze).
pub(crate) const CAP_PLATZE_SHIFT: u32 = 8;
/// GHC: Global Host Control. QEMU: Bit 0 resetet und löscht sich selbst,
/// Bit 31 (`HOST_AHCI_EN`) schaltet den Controller in den AHCI-Modus.
pub(crate) const GHC: u32 = 0x04;
pub(crate) const GHC_RESET: u32 = 1 << 0;
pub(crate) const GHC_AE: u32 = 1 << 31;
/// IS: zusammengefasstes Port-Störungsbit (Bit 0), nur für die
/// Orientierung — der Treiber pollt je Port.
#[allow(dead_code)]
pub(crate) const IS: u32 = 0x08;
/// PI: Ports Implemented — Bitmap der ausgebauten Ports (QEMU: 0x3f für
/// sechs Ports). Die Port-Suche folgt ausschließlich diesem Feld.
pub(crate) const PI: u32 = 0x0c;
/// VS: AHCI-Konformitätsstand, BCD (QEMU 10.0: 0x0001_0000 = 1.0).
pub(crate) const VS: u32 = 0x10;

/* ---------- Port-Block (Basis 0x100, Schrittweite 0x80) ---------- */

/// Beginn des ersten Port-Blocks. Die Schrittweite ist 0x80, nicht 0x100
/// — verifiziert an QEMUs `AHCI_PORT_ADDR_OFFSET_LEN 0x80` und Linux'
/// Port-Register-Tafel.
pub(crate) const PORT_BASIS: u32 = 0x100;
/// Abstand zweier Port-Blöcke.
pub(crate) const PORT_STRIDE: u32 = 0x80;

pub(crate) const PORT_CLB: u32 = 0x00; // PxCLB:  Kommando-Liste, unten
pub(crate) const PORT_CLBU: u32 = 0x04; // PxCLBU: Kommando-Liste, oben
pub(crate) const PORT_FB: u32 = 0x08; // PxFB:   FIS-Empfangspuffer
pub(crate) const PORT_FBU: u32 = 0x0c; // PxFBU
pub(crate) const PORT_IS: u32 = 0x10; // PxIS:   schreiben 1 = loeschen
pub(crate) const PORT_IE: u32 = 0x14; // PxIE:   Maske 0xfdc0_00ff
pub(crate) const PORT_CMD: u32 = 0x18; // PxCMD
pub(crate) const PORT_TFD: u32 = 0x20; // PxTFD:  Fehler [15:8], Status [7:0]
pub(crate) const PORT_SIG: u32 = 0x24; // PxSIG:  ATA-Signatur des Geraets
#[allow(dead_code)]
pub(crate) const PORT_SSTS: u32 = 0x28; // PxSSTS: SATA-Link-Status (DET 3:0 == 3 => Geraet da)
#[allow(dead_code)]
pub(crate) const PORT_SCTL: u32 = 0x2c; // PxSCTL (DET 1->0 loest Reset aus)
pub(crate) const PORT_SERR: u32 = 0x30; // PxSERR: schreiben 1 = loeschen
#[allow(dead_code)]
pub(crate) const PORT_SACT: u32 = 0x34; // PxSACT (NCQ — unbenutzt)
pub(crate) const PORT_CI: u32 = 0x38; // PxCI:   schreiben 1 = Platz bewaffnen

/* PxCMD-Bits — QEMU `PORT_CMD_*` */
pub(crate) const PORT_CMD_START: u32 = 1 << 0;
#[allow(dead_code)]
pub(crate) const PORT_CMD_SPIN_UP: u32 = 1 << 1;
#[allow(dead_code)]
pub(crate) const PORT_CMD_POWER_ON: u32 = 1 << 2;
pub(crate) const PORT_CMD_FIS_RX: u32 = 1 << 4;
/// Nur lesend: FIS-Empfang laeuft (setzt QEMU, wenn PxFB giltig und FRE).
pub(crate) const PORT_CMD_FIS_ON: u32 = 1 << 14;
/// Nur lesend: Kommando-Liste-DMA laeuft (setzt QEMU, wenn PxCLB und ST).
pub(crate) const PORT_CMD_LIST_ON: u32 = 1 << 15;
pub(crate) const PORT_CMD_RO_MASK: u32 = 0x007d_ffe0;
#[allow(dead_code)]
pub(crate) const PORT_CMD_ICC_MASK: u32 = 0xf << 28;

/* PxIS-Bits — QEMU `PORT_IRQ_*` */
/// Neues D2H-FIS eingetroffen (w1c wie alle PxIS-Bits).
#[allow(dead_code)]
pub(crate) const PORT_IS_D2H_FIS: u32 = 1 << 0;
/// Abgeschlossen-Eintrag (nur in PxIS interessant, wenn NCQ laeuft).
#[allow(dead_code)]
pub(crate) const PORT_IS_SG_DONE: u32 = 1 << 5;
/// PHY-Ready — der Treiber pollt PxSIG statt dieses Bits.
#[allow(dead_code)]
pub(crate) const PORT_IS_PHYRDY: u32 = 1 << 22;
/// Für den Treiber fatale Störungen: Überlauf, Schnittstellenfehler,
/// Busfehler (tödlich), Bus-Datenfehler, Task-Fehler (TFES),
/// Kälte-Trennung. TFES hebt QEMU bei jedem ERR-Status
/// (`ahci_write_fis_d2h`: „TFES IRQ is always raised if ERR_STAT is
/// set"); Linux rechnet `PORT_IRQ_TF_ERR` ebenso zur Fatal-Maske.
pub(crate) const PORT_IS_FATAL: u32 =
    (1 << 24) | (1 << 26) | (1 << 27) | (1 << 28) | (1 << 29) | (1 << 30) | (1 << 31);

/* PxSIG-Werte — QEMU `SATA_SIGNATURE_*` */
pub(crate) const SIG_PLATTE: u32 = 0x0000_0101;
/// ATAPI/CD — wird nicht unterstuetzt; die Port-Suche meldet die
/// Signatur als [`crate::Fehler::FremdeSignatur`], weil sie einem
/// fremden Geraet gehoert (dokumentarisch, der Vergleich laeuft
/// generisch ueber "nicht null, nicht unbekannt leer").
#[allow(dead_code)]
pub(crate) const SIG_CD: u32 = 0xeb14_0101;

/* ---------- ATA-Ebene (Feld-Werte aus QEMUs `handle_reg_h2d_fis`) ---------- */

/// Register-H2D-FIS: Typbyte 0x27, Bit 7 in Byte 1 = UPDATE_COMMAND;
/// Bytes 0-6 des Flag-Bytes müssen 0 sein, sonst verwirft QEMU das FIS.
pub(crate) const FIS_TYP_H2D: u8 = 0x27;
pub(crate) const FIS_BEFEHL_UPDATE: u8 = 0x80;

/// PxTFD Status-Bits (ATA): ERR, DRQ, BSY.
pub(crate) const ATA_ERR: u8 = 1 << 0;
pub(crate) const ATA_DRQ: u8 = 1 << 3;
pub(crate) const ATA_BSY: u8 = 1 << 7;

/// ATA-Befehle: IDENTIFY (PIO, antwortet im PRDT), READ/WRITE DMA EXT
/// (LBA48). QEMU `cmd_identify`, `ide_exec_command`.
pub(crate) const ATA_IDENTIFY: u8 = 0xec;
/// ATA `READ DMA EXT` (LBA48) — 0x25, nicht 0xC8 (das wäre 28-Bit).
pub(crate) const ATA_LESE_DMA48: u8 = 0x25;
/// ATA `WRITE DMA EXT` (LBA48) — 0x35.
pub(crate) const ATA_SCHREIB_DMA48: u8 = 0x35;
