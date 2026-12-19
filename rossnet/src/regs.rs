//! Verifizierte Register- und Descriptor-Zahlen des e1000 (82540EM).
//!
//! Alle Werte gegen den QEMU-Sourcespiegel bestaetigt (siehe Crate-Kopf);
//! offsets sind BYTE-Offsets ins MMIO-Fenster, wie PciIo sie adressiert.

// — Steuerregister —
pub const CTRL: u32 = 0x0000;
pub const STATUS: u32 = 0x0008;
pub const EERD: u32 = 0x0014;
pub const RCTL: u32 = 0x0100;
pub const TCTL: u32 = 0x0400;
pub const RAL0: u32 = 0x0050;
pub const RAH0: u32 = 0x0054;

pub const CTRL_SLU: u32 = 0x0000_0040; // Set Link Up
pub const CTRL_SPD_1000: u32 = 0x0000_0200;
pub const CTRL_SWDPIN0: u32 = 0x0004_0000;
pub const CTRL_SWDPIN2: u32 = 0x0010_0000;

pub const STATUS_LU: u32 = 0x0000_0002; // Bit 1: Link Up

pub const EERD_START: u32 = 1 << 0;
/// DONE ist bei Legacy-e1000 Bit 4 (QEMU: E1000_EEPROM_RW_REG_DONE 0x10),
/// nicht Bit 1 — die Boot-Diagnose hat es auf echtem Blech bewiesen.
pub const EERD_DONE: u32 = 1 << 4;
pub const EERD_ADRESSE_SHIFT: u32 = 8;
pub const EERD_DATEN_SHIFT: u32 = 16;
pub const EEPROM_MAX_INDEX: u32 = 0x3f; // EEPROM_CHECKSUM_REG

pub const RCTL_EN: u32 = 0x0000_0002;
/// 2048 Byte RX-Puffer: nach QEMU-Sitte die **Nullstellung** des
/// BSIZE-Feldes (e1000x_rxbufsize: ohne BSEX und ohne BSIZE-Bits sind
/// 2048 gemeint — die 0x0002_0000 waeren 512!). Der 256er-Puffer (M3)
/// liess keine 1514er-Rahmen durch — ganze HTTP-Rahmen brauchen 2048.
pub const RCTL_SZ_2048: u32 = 0x0000_0000;
pub const RCTL_SECRC: u32 = 0x0400_0000; // CRC abziehen — Laenge ohne FCS
/// Broadcast annehmen: das QEMU-Modell (e1000x_rx_group_filter) liest
/// Bit 15, das 82540EM-Datenblatt definiert Bit 27 — Ross setzt beide
/// und haelt damit Modell- wie Hardware-Sitte. Ohne dieses Bit verwirft
/// der Empfaenger jede Broadcast-Rundfrage (ARP `who-has`) — und ohne
/// Antwort darauf kann kein fremder Rechner Ross je adressieren.
pub const RCTL_BAM: u32 = 0x0000_8000 | 0x0800_0000;
/// Broadcast-Suchlauf im RA-Filter (RAH bit 30, Datenblatt): nimmt die
/// Broadcast-Zieladresse ueber die eigene Adresszeile an. QEMU kennt
/// nur den RCTL-Pfad (BAM) — das Bit ist dort wirkungslos, auf echter
/// Karte aber die zweite moegliche Tuer.
pub const RAH_BSE: u32 = 0x4000_0000;

pub const TCTL_EN: u32 = 0x0000_0002;
pub const TCTL_PSP: u32 = 0x0000_0008; // kurze Rahmen aufpolstern
/// Kollisions schaellen: Feld 0xff0, Ross setzt 15 Versuche (15<<4).
pub const TCTL_CT: u32 = 0x0000_00f0;
/// Kollisions distanz: Feld 0x3ff000, Ross setzt 63 (63<<12).
pub const TCTL_COLD: u32 = 0x0003_f000;

// — RX-Ring (Legacy) —
pub const RDBAL: u32 = 0x2800;
pub const RDBAH: u32 = 0x2804;
pub const RDLEN: u32 = 0x2808;
pub const RDT: u32 = 0x2818;
/// Receive Descriptor Head — hardware-verwaltet, aber beim Aufschalten
/// vom Treiber genullt (Linux-Sitte): sonst holte ein zweiter Besuch
/// desselben Controllers die Rahmen ab, wo der erste stehen blieb.
pub const RDH: u32 = 0x2810;

// — TX-Ring (Legacy) —
pub const TDBAL: u32 = 0x3800;
pub const TDBAH: u32 = 0x3804;
pub const TDLEN: u32 = 0x3808;
pub const TDT: u32 = 0x3818;

// TDLEN/RDLEN maskiert QEMU mit 0xfff80 — nur Vielfache von 128 B
// (LAENGEN_RASTER); 8 Descriptor sind das kleinste rasterfeste Ringmass.

// — Legacy-Descriptors, Byte-Layouts —
/// TX: buffer_addr u64@0 | laenge u16@8 | cso u8@10 | cmd u8@11 |
///     status u8@12 | css u8@13 | special u16@14
pub const BESCH_LENGTH: usize = 16;
pub const TXD_ADR: usize = 0;
pub const TXD_LOWER: usize = 8; // u32: laenge | cso<<16 | cmd<<24
pub const TXD_UPPER: usize = 12; // u32: status byte@12
pub const TXD_CMD_EOP: u32 = 0x01; // im cmd-Byte (Bit 24 des lower-Wortes)
pub const TXD_CMD_IFCS: u32 = 0x02; // CRC einsetzen
pub const TXD_CMD_RS: u32 = 0x08; // Rueckmeldung — sonst kein DD
pub const TXD_DD: u8 = 0x01; // Status byte@12: Descriptor Done

/// RX: buffer_addr u64@0 | laenge u16@8 | csum u16@10 | status u8@12
pub const RXD_LAENGE: usize = 8;
pub const RXD_STATUS: usize = 12;
pub const RXD_DD: u8 = 0x01;
pub const RXD_EOP: u8 = 0x02;

/// Ethernet-Rahmen: Ether-Typ ARP; ARP-Body-Felder (Request und Reply
/// gleich gebaut): op u16@20, sha@22, spa@28, tha@32, tpa@36.
pub const ETHERTYP_ARP: u16 = 0x0806;
pub const ARP_OP_ANFRAGE: u16 = 1;
pub const ARP_OP_ANTWORT: u16 = 2;
pub const RAHMEN_KOPF_B: usize = 14;
pub const ARP_LAENGE_B: usize = 28;
/// Ethernet-Mindestlaenge ohne FCS — Hardware/QEMU polstern sonst.
pub const RAHMEN_MIN_B: usize = 60;
