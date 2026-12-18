//! Registerkarte des HDA-Controllers (MMIO-Bar-Null).
//!
//! Alle Offsets und Bitfelder gegen drei Quellen verifiziert: QEMU
//! `intel-hda-defs.h`/`intel-hda.c`, FreeBSD `hdac_reg.h`, Linux
//! `hda_intel.c` (dessen Spickzettel der QEMU-Header ist). Breite in
//! Klammern: 8/16/32 Bit — HDARegister sind NICHT austauschbar breit,
//! ein 32-Bit-Griff auf `CORBWP` (0x48) wuerfe Muell in `CORBRP` (0x4A)!

/// Global Capabilities (16 Bit, read-only): Felder sind ROHE Anzahlen
/// (QEMU-Geraet meldet 0x4401 und legt Ausgaenge bei 0x80 + iss*0x20 ab).
pub const GCAP: u32 = 0x00;
pub const GCAP_64OK: u16 = 1 << 0;
pub const GCAP_BSS_MASK: u16 = 0x00f8;
pub const GCAP_BSS_SHIFT: u32 = 3;
pub const GCAP_ISS_MASK: u16 = 0x0f00;
pub const GCAP_ISS_SHIFT: u32 = 8;
pub const GCAP_OSS_MASK: u16 = 0xf000;
pub const GCAP_OSS_SHIFT: u32 = 12;

/// Version Major (8 Bit): 1 == HDA-Spec 1.0.
pub const VMAJ: u32 = 0x03;

/// Global Control (32 Bit): Reset und Sonderrechte.
pub const GCTL: u32 = 0x08;
pub const GCTL_CRST: u32 = 1 << 0;
pub const GCTL_FCNTRL: u32 = 1 << 1;
pub const GCTL_UNSOL: u32 = 1 << 8;

/// Wake-Enabled (16 Bit) / State State (16 Bit, Codec-Presenz-Bitmaske;
/// QEMU setzt sie NICHT — Ross meldet sie, wartet aber nicht darauf).
pub const WAKEEN: u32 = 0x0c;
pub const STATESTS: u32 = 0x0e;

/// Global Status (16 Bit): Flush-Status-Bit.
pub const GSTS: u32 = 0x10;
pub const GSTS_FSTS: u16 = 1 << 1;

/// Interrupt Control / Status (32 Bit). Rosspollt — beide bleiben null.
pub const INTCTL: u32 = 0x20;
pub const INTSTS: u32 = 0x24;

/// Wall Clock (32 Bit, 24 MHz): der einzige ehrliche Taktgeber des
/// Bootfensters (Warteschleifen und Verzehrsnachweise).
pub const WALLCLK: u32 = 0x30;

/// DMA Position Base (32 Bit, Bit 0 = Positionsrueckgabe ein; 128-B-byte
/// ausgerichtet) und ihr hoher Bruder (32 Bit).
pub const DPLBASE: u32 = 0x70;
pub const DPUBASE: u32 = 0x74;

/// ——— CORB: Command Output Ring Buffer ———
/// Eintrag = ein 32-Bit-Verb, Eintragsbreite 4 Byte (NICHT 8!),
/// Basis 128-B-byte ausgerichtet (Masken 0xffffff80).
pub const CORBLBASE: u32 = 0x40;
pub const CORBUBASE: u32 = 0x44;
pub const CORBWP: u32 = 0x48; // 16 Bit, schreibbar Maske 0x00ff
pub const CORBRP: u32 = 0x4a; // 16 Bit, Maske 0x80ff; Bit 15 = RST (klebt bei QEMU!)
pub const CORBRP_RST: u16 = 1 << 15;
pub const CORBCTL: u32 = 0x4c; // 8 Bit
pub const CORBCTL_CMEIE: u8 = 1 << 0;
pub const CORBCTL_RUN: u8 = 1 << 1; // verifiziert: BIT 1, nicht Bit 0!
pub const CORBSTS: u32 = 0x4d; // 8 Bit, Bit 0 = Memory-Error (loschbar)
pub const CORBSIZE: u32 = 0x4e; // 8 Bit, read-only (QEMU: 0x42)

/// ——— RIRB: Response Input Ring Buffer ———
/// Eintrag = Antwort u32 + Zusatzwort u32, Eintragsbreite 8 Byte.
pub const RIRBLBASE: u32 = 0x50;
pub const RIRBUBASE: u32 = 0x54;
pub const RIRBWP: u32 = 0x58; // 16 Bit; nur Bit 15 (RST) beschreibbar!
pub const RIRBWP_RST: u16 = 1 << 15;
/// Zaehltor: nach so vielen Antworten pausiert die CORB-Verarbeitung.
/// QEMU/Linux legen es auf 0x5A („RINTCNT", 16 Bit, Maske 0xff) — die
/// Spec nannte dafuer frueher 0x5E; Ross folgt dem gemessem Verhalten.
pub const RINTCNT: u32 = 0x5a;
pub const RIRBCTL: u32 = 0x5c; // 8 Bit
pub const RIRBCTL_RINTEN: u8 = 1 << 0;
pub const RIRBCTL_DMAEN: u8 = 1 << 1;
pub const RIRBCTL_OVREN: u8 = 1 << 2;
pub const RIRBSTS: u32 = 0x5d; // 8 Bit, Bit 0 IRQ und Bit 2 Uberlauf sind loeschbar
pub const RIRBSTS_IRQ: u8 = 1 << 0;
pub const RIRBSTS_OVERRUN: u8 = 1 << 2;
pub const RIRBSIZE: u32 = 0x5e; // 8 Bit, read-only (QEMU: 0x42)

/// Zusatzwort-Bitmaske: Bit 4 gesetzt == unaufgeforderte Antwort;
/// Untermaske Bits 3:0 == Codec-Adresse. (QEMU `intel_hda_response`.)
pub const RIRB_EX_UNSORTE: u32 = 1 << 4;
pub const RIRB_EX_CAD: u32 = 0xf;

/// ——— Stream Descriptor Block ———
/// Basis 0x80, Stride 0x20 je Strom; Eingangsstroeme zuerst,
/// Ausgangsstroeme dahinter (QEMU regtab + FreeBSD `_HDAC_OSDOFFSET`).
pub const SD_BASIS: u32 = 0x80;
pub const SD_STRIDE: u32 = 0x20;
/// Offsete im Block (gegen FreeBSD ISD/OSD-Makros UND QEMU-Feldnamen
/// verifiziert — das FORMAT-Wort liegt bei 0x12, das Fifo-Mass bei 0x10!):
pub const SD_CTL: u32 = 0x00; // 32 Bit
pub const SD_SRST: u32 = 1 << 0; // Reset (Selbstloeschung auf echt; QEMU loescht NICHT)
pub const SD_RUN: u32 = 1 << 1;
pub const SD_IOCE: u32 = 1 << 2;
pub const SD_STS: u32 = 0x03; // 8 Bit (im CTL-Wort: Bit 26 = Puffergrenze)
pub const SD_BCLE: u32 = 1 << 26; // Buffer-Cycle-Locale-Event im CTL-Wort
pub const SD_LPIB: u32 = 0x04; // 32 Bit, Link-Position-in-Buffer
pub const SD_CBL: u32 = 0x08; // 32 Bit, Circular Buffer Length
pub const SD_LVI: u32 = 0x0c; // 16 Bit, Last Valid Index (BDL-Eintraege = LVI+1)
pub const SD_FIFOS: u32 = 0x10; // 16 Bit, read-only Fifo-Groesse
pub const SD_FMT: u32 = 0x12; // 16 Bit
pub const SD_BDLPL: u32 = 0x18; // 32 Bit, Maske 0xffffff80
pub const SD_BDLPU: u32 = 0x1c; // 32 Bit
/// Stream-Tag-Feld in SD_CTL: Bits 23:20 (QEMU `>> 20`, FreeBSD
/// `HDAC_SDCTL2_STRM_SHIFT 4`). NICHT Bits 31:24.
pub const SD_TAG_SHIFT: u32 = 20;
pub const SD_TAG_MASK: u32 = 0xf << SD_TAG_SHIFT;

/// Die ganze Bar ist 4 KiB; der Streamblock muss hineinpassen.
pub const MMIO_GRENZE: u32 = 0x4000;

/// ——— Ross-Ringseite: Speicherbild des Steuerwerks ———
/// Eine 4-KiB-Seite traegt alle Steuer-Ringe, 128-B-byte ausgerichtet
/// (Masken 0xffffff80 erzwingen das ohnehin):
/// ```text
/// 0x0000  CORB   256 * 4 B  = 1024 B
/// 0x0400  RIRB   256 * 8 B  = 2048 B
/// 0x0c00  BDL     16 * 16 B =  256 B   (Eintrag: adr u64 | len u32 | flaggen u32)
/// 0x0d00  POS     8 * 8 B   =   64 B   (LPIB-Rueckgabe je Strom)
/// ```
pub const KOR_BASIS: u64 = 0x0000;
pub const RIR_BASIS: u64 = 0x0400;
pub const BDL_BASIS: u64 = 0x0c00;
pub const POS_BASIS: u64 = 0x0d00;
/// Ring-Laenge in Eintraegen (beide Ringe: 256; Zeigermaske 0xff).
pub const RING_EINTRAEGE: u64 = 256;
pub const ZEIGER_MASKE: u16 = 0xff;

/// Audio-Puffer: eine Seite, zwei Perioden, ein BDL-Eintrag.
pub const PUFFER_B: u32 = 4096;
pub const PERIODE_B: u32 = 2048;

/// BDL-Flagge Interrupt-on-Completion: QEMU liest sie im Reserverwort
/// bei +12 (`parse_bdl` liest die Adresse als volles u64 ohne Bit-0-
/// Maske — der Spec-Schalter in Adress-Bit 0 wuerfe den DMA um ein Byte
/// verschoben). Ross pollt und braucht den Interrupt nicht; die Flagge
/// bleibt im Reserverwort, die Adresse bleibt rein.
pub const BDL_IOC: u32 = 1;
/// BDL-Eintrag: 16 Byte (adr u64 bei +0, len u32 bei +8, reserver u32
/// bei +12) — genau so liest QEMU `parse_bdl` (Zeile 480: `addr += 16`).
pub const BDL_EINTRAG_B: u64 = 16;
