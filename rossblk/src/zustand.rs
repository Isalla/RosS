//! Persistenter Boot-Zustand der A/B-Bahn (§8, M2-13).
//!
//! Ross' Update-Maschinerie (`rossmod::update`) entscheidet im RAM; damit
//! die Entscheidung den naechsten Boot ueberlebt, liegt sie in einem
//! 48-Byte-Datensatz in der State-Partition (`plan::T_STATE`). Wenig Feld,
//! harte Pruefung: Magie, Formatversion, Slot-Bytes, Versuchs-Kappe und ein
//! CRC-32 ueber die ersten 32 Byte. Alles andere ist `None` — kein Default
//! im Puffer, keine halbe Wahrheit.
//!
//! Layout (little-endian, 48 Byte, zweite Implementierung:
//! `scripts/mkstate.py`):
//!
//! ```text
//! 0..4    Magie b"OZT1"        4     Formatversion = 1
//! 5       aktiv    (0=A 1=B)   6     gut      (0=A 1=B)
//! 7       versuche (0..3)      8..16 boden_nonce   u64 (Anti-Rollback)
//! 16..24  anhaenge_nonce u64   24..32 generation   u64 (Schreibzaehler)
//! 32..36  crc32 ueber 0..32    36..48 reserviert, muss null sein
//! ```

use crate::{crc32, BlockDevice, BlockError};
use rosslib::Slot;

/// Magie des Zustanddatensatzes (kurz, fest, pruefbar).
const MAGIE: &[u8; 4] = b"OZT1";
const FASSUNG: u8 = 1;

/// Groessen-Grenze des Records (Puffer bleibt ein LBA).
pub const GROESSE: usize = 48;

/// Obergrenze des Versuchszaehlers — spiegelt `BOOT_ATTEMPTS` aus
/// `rossmod::update` (drei Anlaeufe, dann Rettungsstand).
pub const MAX_VERSUCHE: u8 = 3;

/// Was persistent gilt: welcher Slot bootet, welcher im Notfall uebernimmt,
/// wie viele Versuche das angehaengte Bild noch hat, und dieNonce-Schranken.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Bootzustand {
    pub aktiv: Slot,
    pub gut: Slot,
    pub versuche: u8,
    pub boden_nonce: u64,
    pub anhaenge_nonce: u64,
    pub generation: u64,
}

impl Bootzustand {
    /// Neutraler Anfang: Slot A bootet, A ist der Rettungsstand, nichts
    /// haengt an, Boden 0 — der Zustand eines medium, das nie beschrieben
    /// wurde.
    pub fn anfang() -> Bootzustand {
        Bootzustand {
            aktiv: Slot::A,
            gut: Slot::A,
            versuche: 0,
            boden_nonce: 0,
            anhaenge_nonce: 0,
            generation: 0,
        }
    }

    /// Serialisiert in den 48-Byte-Record.
    pub fn in_bytes(&self) -> [u8; GROESSE] {
        let mut b = [0u8; GROESSE];
        b[..4].copy_from_slice(MAGIE);
        b[4] = FASSUNG;
        b[5] = slot_byte(self.aktiv);
        b[6] = slot_byte(self.gut);
        b[7] = self.versuche;
        b[8..16].copy_from_slice(&self.boden_nonce.to_le_bytes());
        b[16..24].copy_from_slice(&self.anhaenge_nonce.to_le_bytes());
        b[24..32].copy_from_slice(&self.generation.to_le_bytes());
        let crc = crc32(&b[..32]);
        b[32..36].copy_from_slice(&crc.to_le_bytes());
        b
    }

    /// Parst streng: jede Abweichung (Magie, Fassung, Slotbyte, Kappe, CRC,
    /// gefuelltes Reservat) ist `None`. Ein halbgeschriebener Datensatz darf
    /// keinen Slot wuehlen koennen.
    pub fn aus_bytes(b: &[u8]) -> Option<Bootzustand> {
        if b.len() != GROESSE || &b[..4] != MAGIE || b[4] != FASSUNG {
            return None;
        }
        let aktiv = slot_aus(b[5])?;
        let gut = slot_aus(b[6])?;
        if b[7] > MAX_VERSUCHE {
            return None;
        }
        if crc32(&b[..32]) != u32::from_le_bytes([b[32], b[33], b[34], b[35]]) {
            return None;
        }
        if b[36..] != [0u8; GROESSE - 36] {
            return None;
        }
        Some(Bootzustand {
            aktiv,
            gut,
            versuche: b[7],
            boden_nonce: u64::from_le_bytes(b[8..16].try_into().ok()?),
            anhaenge_nonce: u64::from_le_bytes(b[16..24].try_into().ok()?),
            generation: u64::from_le_bytes(b[24..32].try_into().ok()?),
        })
    }

    /// Liest den Record vom ersten LBA der State-Partition ab `base_lba`.
    /// Kein Zustand (leeres Medium, Muell, halber Schreibvorgang) ist `None`
    /// — der Aufrufer faellt auf `anfang()` zurueck und sagt es.
    pub fn lies(dev: &dyn BlockDevice, base_lba: u64) -> Option<Bootzustand> {
        if dev.block_size() != crate::LBA_BYTES {
            return None;
        }
        let mut puffer = [0u8; crate::LBA_BYTES];
        dev.read_blocks(base_lba, &mut puffer).ok()?;
        Bootzustand::aus_bytes(&puffer[..GROESSE])
    }

    /// Schreibt den Record (ein LBA) und bestaetigt durch Ruecklesung:
    /// erst wenn die Bytes zurueckkommen, gilt der Zustand als gemerkt.
    /// Die Scheibe spricht nur ganze LBAs — hinter dem 48-Byte-Datensatz
    /// steht Nullpuffer bis zur Blocklaenge. Halbe Schreibvorgaetze erkennt
    /// die naechste `lies`-Pruefung am CRC.
    pub fn schreibe(&self, dev: &mut dyn BlockDevice, base_lba: u64) -> Result<(), BlockError> {
        if dev.block_size() != crate::LBA_BYTES {
            return Err(BlockError::BadLength);
        }
        let mut lba = [0u8; crate::LBA_BYTES];
        lba[..GROESSE].copy_from_slice(&self.in_bytes());
        dev.write_blocks(base_lba, &lba)?;
        let mut zurueck = [0u8; crate::LBA_BYTES];
        dev.read_blocks(base_lba, &mut zurueck)?;
        if zurueck != lba {
            return Err(BlockError::Io);
        }
        Ok(())
    }
}

fn slot_byte(s: Slot) -> u8 {
    match s {
        Slot::A => 0,
        Slot::B => 1,
    }
}

fn slot_aus(b: u8) -> Option<Slot> {
    match b {
        0 => Some(Slot::A),
        1 => Some(Slot::B),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Geraet, das — wie die echte Scheibe — nur ganze LBAs schreibt und
    /// jeden anderen Puffer mit `BadLength` abweist. Ohne ihn rutschte der
    /// 48-Byte-Direktschreibversuch durch (M2-13, docs/07-Lektion).
    struct RamPlatte {
        data: Vec<u8>,
    }
    impl BlockDevice for RamPlatte {
        fn block_size(&self) -> usize {
            crate::LBA_BYTES
        }
        fn block_count(&self) -> u64 {
            (self.data.len() / crate::LBA_BYTES) as u64
        }
        fn read_blocks(&self, first: u64, out: &mut [u8]) -> Result<(), BlockError> {
            let anfang = first as usize * crate::LBA_BYTES;
            if out.is_empty() || !out.len().is_multiple_of(crate::LBA_BYTES) {
                return Err(BlockError::BadLength);
            }
            if anfang + out.len() > self.data.len() {
                return Err(BlockError::OutOfRange);
            }
            out.copy_from_slice(&self.data[anfang..anfang + out.len()]);
            Ok(())
        }
        fn write_blocks(&mut self, first: u64, data: &[u8]) -> Result<(), BlockError> {
            let anfang = first as usize * crate::LBA_BYTES;
            if data.is_empty() || !data.len().is_multiple_of(crate::LBA_BYTES) {
                return Err(BlockError::BadLength);
            }
            if anfang + data.len() > self.data.len() {
                return Err(BlockError::OutOfRange);
            }
            self.data[anfang..anfang + data.len()].copy_from_slice(data);
            Ok(())
        }
    }

    #[test]
    fn schreiben_und_wiederlesen_ueber_das_geraet() {
        let mut dev = RamPlatte {
            data: vec![0u8; 4 * crate::LBA_BYTES],
        };
        assert!(
            Bootzustand::lies(&dev, 0).is_none(),
            "leeres Medium ist kein Zustand"
        );
        let z = Bootzustand {
            aktiv: Slot::B,
            gut: Slot::A,
            versuche: 3,
            boden_nonce: 7,
            anhaenge_nonce: 7,
            generation: 1,
        };
        z.schreibe(&mut dev, 2).expect("geschrieben");
        assert_eq!(Bootzustand::lies(&dev, 2), Some(z));
        // Überschriebener Datensatz: der alte gilt nicht mehr.
        Bootzustand::anfang()
            .schreibe(&mut dev, 2)
            .expect("uebergeschrieben");
        assert_eq!(Bootzustand::lies(&dev, 2), Some(Bootzustand::anfang()));
    }

    #[test]
    fn runderlauf_durch_die_bytes() {
        let z = Bootzustand {
            aktiv: Slot::B,
            gut: Slot::A,
            versuche: 3,
            boden_nonce: 7,
            anhaenge_nonce: 9,
            generation: 42,
        };
        assert_eq!(Bootzustand::aus_bytes(&z.in_bytes()), Some(z));
        assert_eq!(
            Bootzustand::aus_bytes(&Bootzustand::anfang().in_bytes()),
            Some(Bootzustand::anfang())
        );
    }

    #[test]
    fn jede_manipulation_ist_kein_zustand() {
        let z = Bootzustand {
            aktiv: Slot::B,
            gut: Slot::A,
            versuche: 1,
            boden_nonce: 5,
            anhaenge_nonce: 5,
            generation: 1,
        };
        let b = z.in_bytes();
        for i in 0..GROESSE {
            let mut entstellt = b;
            entstellt[i] ^= 0xFF;
            assert_eq!(
                Bootzustand::aus_bytes(&entstellt),
                None,
                "Byte {i} durchgelassen"
            );
        }
        // Fremde Magie, falsche Fassung, falsches LBA-Format, zu lang.
        assert_eq!(Bootzustand::aus_bytes(&[0u8; GROESSE]), None);
        assert!(Bootzustand::aus_bytes(&b[..GROESSE - 1]).is_none());
        assert!(Bootzustand::aus_bytes(&[0u8; 0]).is_none());
    }

    #[test]
    fn unheile_felder_wehren_ab() {
        let mut b = Bootzustand::anfang().in_bytes();
        b[7] = 4; // Versuche ueber der Kappe
        let crc = crc32(&b[..32]);
        b[32..36].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(Bootzustand::aus_bytes(&b), None);
        for bose in [2u8, 255] {
            let mut b = Bootzustand::anfang().in_bytes();
            b[5] = bose; // Slot-Byte abseits von A/B
            let crc = crc32(&b[..32]);
            b[32..36].copy_from_slice(&crc.to_le_bytes());
            assert_eq!(
                Bootzustand::aus_bytes(&b),
                None,
                "Slot-Byte {bose} durchgelassen"
            );
        }
        // Stille Fuellwoerter im reservierten Feld sind kein Zustand.
        let mut b = Bootzustand::anfang().in_bytes();
        b[40] = 1;
        let crc = crc32(&b[..32]);
        b[32..36].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(Bootzustand::aus_bytes(&b), None);
    }
}
