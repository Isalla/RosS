//! Register-Raster und Bit-Konstanten des xHCI — jede Zahl gegen
//! QEMUs `hw/usb/hcd-xhci.c` verifiziert (Crate-Kopf).

/* ---------- Capabilities (absolut ab BAR0) ---------- */

/// CAPLENGTH (Byte 0) + REVISION (Wort ab Byte 2): qemu-xhci meldet
/// exakt 0x0100_0040 (REVISION 1.0, CAPLENGTH 0x40).
pub(crate) const CAP_CAPLAENGE: u32 = 0x00;
/// HCSPARAMS1: Slots [7:0], Interrupter [15:8], Ports [31:24] — wie
/// `bsd-xhcireg.h` (`XHCI_HCS1_N_PORTS(x) = ((x) >> 24) & 0xFF`); bei
/// qemu-xhci die echten Anzahlen (ohne −1).
pub(crate) const CAP_HCS1: u32 = 0x04;

/* ---------- Operational (OFF_OPER = LEN_CAP = 0x40) ---------- */

pub(crate) const USBCMD: u32 = 0x40;
pub(crate) const USBSTS: u32 = 0x44;
pub(crate) const PAGESIZE: u32 = 0x48;
pub(crate) const CRCR_LO: u32 = 0x58;
pub(crate) const CRCR_HI: u32 = 0x5c;
pub(crate) const DCBAAP_LO: u32 = 0x70;
pub(crate) const DCBAAP_HI: u32 = 0x74;
pub(crate) const CONFIG: u32 = 0x78;

pub(crate) const USBCMD_RUN: u32 = 1 << 0;
pub(crate) const USBCMD_HCRST: u32 = 1 << 1;

pub(crate) const USBSTS_HCH: u32 = 1 << 0;
/// W1C-Bits laut QEMU: HSE, EINT, PCD, SRE.
pub(crate) const USBSTS_W1C: u32 = (1 << 2) | (1 << 3) | (1 << 4) | (1 << 10);
pub(crate) const USBSTS_CNR: u32 = 1 << 11;
pub(crate) const USBSTS_HCE: u32 = 1 << 12;

/* ---------- Ports (PORTSC(p) = OFF_OPER + 0x400 + 0x10*(p-1)) ---------- */

pub(crate) const PORTSC_BASIS: u32 = 0x440;
pub(crate) const PORTSC_SCHRITT: u32 = 0x10;

pub(crate) const PORTSC_CCS: u32 = 1 << 0;
pub(crate) const PORTSC_PED: u32 = 1 << 1;
pub(crate) const PORTSC_PR: u32 = 1 << 4;
pub(crate) const PORTSC_PLS_SHIFT: u32 = 5;
pub(crate) const PORTSC_PP: u32 = 1 << 9;
pub(crate) const PORTSC_SCHNELL_SHIFT: u32 = 10;
pub(crate) const PORTSC_SCHNELL_LOW: u32 = 2;
pub(crate) const PORTSC_SCHNELL_FULL: u32 = 1;
/// QEMU `PORTSC_SPEED_HIGH (3<<10)`: das emulierte `usb-kbd` haengt mit
/// `usb_version=2` als **High-Speed (480 Mbit/s)** am Port — erwiesen per
/// `info qtree` im QEMU-10-Beweisaufbau. Das HID-Boot-Protokoll ist eine
/// Klassen-Eigenschaft und linien-unabhaengig; OVMF bindet dasselbe Geraet
/// in diesem Takt als ConIn. SUPER (4) bleibt Absage: USB3 braucht
/// Link-Ausbildung, die kein Boot-Protokoll ist.
pub(crate) const PORTSC_SCHNELL_HIGH: u32 = 3;
/// Änderungs-Bits, die QEMU write-1-to-clear behandelt.
pub(crate) const PORTSC_W1C: u32 =
    (1 << 17) | (1 << 18) | (1 << 19) | (1 << 20) | (1 << 21) | (1 << 22) | (1 << 23);
/// PLS-U0 ist der Code 0 (link aktiv).
pub(crate) const PLS_U0: u32 = 0;

/* ---------- Runtime (OFF_RUNTIME = 0x1000, Interrupter 0) ---------- */

pub(crate) const IMAN: u32 = 0x1020;
pub(crate) const IMAN_IP: u32 = 1 << 0;
pub(crate) const ERSTSZ: u32 = 0x1028;
pub(crate) const ERSTBA_LO: u32 = 0x1030;
pub(crate) const ERSTBA_HI: u32 = 0x1034;
pub(crate) const ERDP_LO: u32 = 0x1038;
pub(crate) const ERDP_HI: u32 = 0x103c;
pub(crate) const ERDP_EHB: u32 = 1 << 3;

/* ---------- Doorbell (OFF_DOORBELL = 0x2000) ---------- */

pub(crate) const DOORBELL_BASIS: u32 = 0x2000;

/* ---------- TRB-Typen (enum TRBType, qemu-xhci-intern.h) ---------- */

pub(crate) const TR_NORMAL: u32 = 1;
pub(crate) const TR_SETUP: u32 = 2;
pub(crate) const TR_DATA: u32 = 3;
pub(crate) const TR_STATUS: u32 = 4;
pub(crate) const TR_LINK: u32 = 6;
pub(crate) const CR_ENABLE_SLOT: u32 = 9;
pub(crate) const CR_ADDRESS_DEVICE: u32 = 11;
pub(crate) const CR_CONFIGURE_ENDPOINT: u32 = 12;
pub(crate) const ER_TRANSFER: u32 = 32;
pub(crate) const ER_COMMAND_COMPLETE: u32 = 33;
pub(crate) const ER_PORT_STATUS_CHANGE: u32 = 34;
pub(crate) const ER_HOST_CONTROLLER: u32 = 37;

/* ---------- Completion-Codes (enum TRBCCode) ---------- */

pub(crate) const CC_SUCCESS: u32 = 1;
pub(crate) const CC_SHORT_PACKET: u32 = 13;

/* ---------- TRB-Felder ---------- */

pub(crate) const TRB_TYP_SHIFT: u32 = 10;
pub(crate) const TRB_C: u32 = 1 << 0;
/// Toggle-Cycle am Link — ohne ihn wechselt der Host sein C nie.
pub(crate) const TRB_LK_TC: u32 = 1 << 1;
pub(crate) const TRB_TR_CHAIN: u32 = 1 << 4;
pub(crate) const TRB_TR_IOC: u32 = 1 << 5;
pub(crate) const TRB_TR_IDT: u32 = 1 << 6;
/// Richtung DES Daten-TRE: gesetzt = IN (Gerät → Host-Puffer).
pub(crate) const TRB_TR_DIR: u32 = 1 << 16;
pub(crate) const TRB_SLOT_SHIFT: u32 = 24;
pub(crate) const TRB_EPID_SHIFT: u32 = 16;
/// Datenlänge im STATUS-Feld der Transfer-TRE.
pub(crate) const TRB_LAENGE_MASKE: u32 = 0x0001_ffff;
/// CCODE im STATUS-Feld ab Bit 24.
pub(crate) const TRB_CC_SHIFT: u32 = 24;

/* ---------- Geräte-Kontext ---------- */

/// EP-Zustand in DW0[2:0] des Endpoint-Kontexts.
pub(crate) const EP_ZUSTAND_MASKE: u32 = 0x7;
pub(crate) const EP_LAEUFT: u32 = 1;
/// EP-Typ in DW1[5:3]; 4 = Steuer, 7 = Interrupt IN.
pub(crate) const EP_TYP_SHIFT: u32 = 3;
pub(crate) const EP_TYP_STEUER: u32 = 4;
pub(crate) const EP_TYP_INTR_IN: u32 = 7;
/// Slot-Zustand in DW3[31:27] bzw. Entries in DW0[31:27].
pub(crate) const SLOT_SHIFT: u32 = 27;
pub(crate) const SLOT_ADDRESSE: u32 = 2;
pub(crate) const SLOT_KONFIGURIERT: u32 = 3;

/* ---------- USB-Klassenanfragen (Boot-Protokoll) ---------- */

pub(crate) const ANFRAGE_LESE: u8 = 6;
pub(crate) const ANFRAGE_SET_KONFIG: u8 = 9;
pub(crate) const BESCHAFFE_GERAET: u8 = 1;
pub(crate) const BESCHAFFE_KONFIG: u8 = 2;
pub(crate) const HID_SET_PROTOKOLL: u8 = 0x0b;
pub(crate) const PROTOKOLL_BOOT: u8 = 0;
