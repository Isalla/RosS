//! Ross-Blockebene (M2): Trait fuer blockorientierte Geraete, strenger
//! GPT-Parser/Schreiber, Ross-Partitionierungsplan (Root A/B + Scratch,
//! §8/§13). Der Btrfs-Treiber (M2) und die A/B-Update-Maschine
//! (`rossmod::update`) bauen auf dieser Ebene auf; sie selbst kennt noch
//! keine Treiber, nur Regeln. Baut und testet auf dem HOST-Target ohne
//! Fremd-Crates.
//!
//! Grundhaltung wie im Rest von Ross: ein Parser vertraut keinem Byte, das
//! nicht durch Laenge, Bereich und CRC bestaetigt ist — und die
//! Read-only-Root (§8) ist im Typsystem sichtbar: ein Bild, das nur `&[u8]`
//! haelt, kann nicht schreiben.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod gpt;
pub mod plan;
pub mod probe;
pub mod zustand;

/// Bytes je LBA — GPT-Grundmass (4Kn-Geraete exponieren ihre Sektoren
/// ebenfalls als 512-Byte-LBAs, so wie es die Firmware tut).
pub const LBA_BYTES: usize = 512;

/// Ergebnis eines Blockzugriffs.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum BlockError {
    /// LBA-Bereich ragt ueber das Geraet hinaus.
    OutOfRange,
    /// Pufferlaenge ist kein Vielfaches der Blockgroesse (oder leer).
    BadLength,
    /// Geraet akzeptiert keine Schreibzugriffe (Read-only-Bild, §8).
    ReadOnly,
    /// Der Treiber meldet Hardware-/Medienfehler.
    Io,
}

/// Ein blockorientiertes Geraet in LBAs. Schreibzugriff ist opt-in:
/// Read-only-Geraete erben `ReadOnly`.
pub trait BlockDevice {
    /// Bytes je LBA. Der GPT-Parser laesst nur 512 zu.
    fn block_size(&self) -> usize;

    /// Anzahl LBAs.
    fn block_count(&self) -> u64;

    /// `out.len() / block_size()` LBAs ab `first_lba` lesen.
    fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError>;

    /// LBAs ab `first_lba` schreiben. Wer kann, ueberschreibt; das
    /// Read-only-Systembild (§8) bleibt beim Default.
    fn write_blocks(&mut self, _first_lba: u64, _data: &[u8]) -> Result<(), BlockError> {
        Err(BlockError::ReadOnly)
    }
}

/// 16-Byte-GUID, in Ross-Ansicht als rohe Bytes (die Plan-GUIDs spellen
/// ASCII, §13).
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Guid(pub [u8; 16]);

impl Guid {
    pub const ZERO: Guid = Guid([0u8; 16]);

    pub fn is_zero(self) -> bool {
        self == Guid::ZERO
    }

    /// Aus textueller Schreibweise — gemischte Byte-Reihenfolge wie im
    /// UEFI-Standard: die ersten drei Felder little-endian, der Rest wie
    /// notiert. Fremde Typ-GUIDs (Windows/Linux) werden so korrekte
    /// Vergleichswerte.
    pub const fn gemischt(f1: u32, f2: u16, f3: u16, f4: [u8; 8]) -> Guid {
        let b1 = f1.to_le_bytes();
        let b2 = f2.to_le_bytes();
        let b3 = f3.to_le_bytes();
        Guid([
            b1[0], b1[1], b1[2], b1[3], b2[0], b2[1], b3[0], b3[1], f4[0], f4[1], f4[2], f4[3],
            f4[4], f4[5], f4[6], f4[7],
        ])
    }
}

/// Reines CRC32 (reflektiert, Poly 0xEDB88320 — das GPT-CRC).
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = Crc32::new();
    c.feed(data);
    c.sum()
}

/// CRC32 im Stream-Betrieb (der Eintragsbereich wird sektorweise gefuettert,
/// damit kein Puffer in Groesse des ganzen Bereichs noetig wird).
pub(crate) struct Crc32 {
    crc: u32,
}

impl Crc32 {
    pub fn new() -> Self {
        Crc32 { crc: 0xFFFF_FFFF }
    }

    pub fn feed(&mut self, data: &[u8]) {
        for &b in data {
            self.crc ^= b as u32;
            for _ in 0..8 {
                self.crc = if self.crc & 1 != 0 {
                    (self.crc >> 1) ^ 0xEDB8_8320
                } else {
                    self.crc >> 1
                };
            }
        }
    }

    pub fn sum(self) -> u32 {
        !self.crc
    }
}

/// Ein gemietetes, unveraenderliches Abbild (Host-Tests, Ziel-Selbsttest,
/// Rescue-Mini-Build). Es *kann* nicht schreiben — das entscheidet der
/// Compiler, nicht die Laufzeit.
pub struct ImageDisk<'a> {
    data: &'a [u8],
}

impl<'a> ImageDisk<'a> {
    /// Laenge muss ein Vielfaches der Blockgroesse sein (und nicht leer).
    pub fn new(data: &'a [u8]) -> Option<Self> {
        if data.is_empty() || !data.len().is_multiple_of(LBA_BYTES) {
            return None;
        }
        Some(ImageDisk { data })
    }
}

impl BlockDevice for ImageDisk<'_> {
    fn block_size(&self) -> usize {
        LBA_BYTES
    }

    fn block_count(&self) -> u64 {
        (self.data.len() / LBA_BYTES) as u64
    }

    fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
        if out.is_empty() || !out.len().is_multiple_of(LBA_BYTES) {
            return Err(BlockError::BadLength);
        }
        let n = (out.len() / LBA_BYTES) as u64;
        let ende = first_lba.checked_add(n).ok_or(BlockError::OutOfRange)?;
        if ende > self.block_count() {
            return Err(BlockError::OutOfRange);
        }
        let a = (first_lba as usize) * LBA_BYTES;
        out.copy_from_slice(&self.data[a..a + out.len()]);
        Ok(())
    }
    // write_blocks bleibt beim Default ReadOnly — Read-only-Root, §8.
}

/// Read-only-Sicht durchs dynamische Objekt: Konsumenten wie `rossbtrfs`
/// (generisch ueber `D: BlockDevice`) koennen damit auf `&dyn BlockDevice`
/// mounten, ohne die konkrete Plattenart zu kennen. Schreiben bleibt beim
/// Default (fehlerbehaftet) — die Sicht ist per Bau read-only.
impl BlockDevice for &dyn BlockDevice {
    fn block_size(&self) -> usize {
        (**self).block_size()
    }

    fn block_count(&self) -> u64 {
        (**self).block_count()
    }

    fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
        (**self).read_blocks(first_lba, out)
    }
}

// Kleine Endian-Helfer: alles kopiert, keine Aliasing-Fragen.
pub(crate) fn le16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

pub(crate) fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

pub(crate) fn le64(b: &[u8], at: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[at..at + 8]);
    u64::from_le_bytes(a)
}

pub(crate) fn put_le16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

pub(crate) fn put_le32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

pub(crate) fn put_le64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dyn_sicht_leitet_weiter_und_klemmt_nicht() {
        // Die &dyn-Sicht muss exakt dasselbe lesen wie das Original —
        // und ihre eigene write_blocks bleibt der read-only Default.
        let daten: Vec<u8> = (0..4096u32).map(|i| (i % 251) as u8).collect();
        let bild = ImageDisk::new(&daten).expect("bild");
        let sicht: &dyn BlockDevice = &bild;
        let mut a = [0u8; 1024];
        let mut b = [0u8; 1024];
        sicht.read_blocks(3, &mut a).expect("dyn liest");
        bild.read_blocks(3, &mut b).expect("direkt liest");
        assert_eq!(a, b);
        assert_eq!(sicht.block_count(), bild.block_count());
        assert_eq!(sicht.block_size(), LBA_BYTES);
        assert!(sicht.read_blocks(9, &mut a).is_err()); // ueber das Ende
    }

    #[test]
    fn crc32_bekannter_pruefwert() {
        // Klassischer CRC-32/ISO-HDLC-Pruefwert.
        assert_eq!(crc32(b"123456789"), 0xCB_F4_39_26);
        assert_eq!(crc32(&[]), 0);
    }

    #[test]
    fn crc32_stream_entspricht_einmalig() {
        let daten = [7u8; 1500];
        let mut st = Crc32::new();
        st.feed(&daten[..700]);
        st.feed(&daten[700..]);
        assert_eq!(st.sum(), crc32(&daten));
    }

    #[test]
    fn bilddisk_liest_und_verweigert_schreiben() {
        let daten = [0u8; 4 * LBA_BYTES];
        let dev = ImageDisk::new(&daten).expect("4 LBAs");
        assert_eq!(dev.block_count(), 4);
        let mut puffer = [0u8; LBA_BYTES];
        assert!(dev.read_blocks(3, &mut puffer).is_ok());
        assert_eq!(
            dev.read_blocks(4, &mut puffer).unwrap_err(), // eine LBA ueber das Ende
            BlockError::OutOfRange
        );
        assert_eq!(
            dev.read_blocks(0, &mut []).unwrap_err(),
            BlockError::BadLength
        );
        let mut dev2 = ImageDisk::new(&daten).expect("bild");
        assert_eq!(
            dev2.write_blocks(0, &puffer).unwrap_err(),
            BlockError::ReadOnly
        );
        assert!(ImageDisk::new(&[0u8; 513]).is_none());
    }
}
