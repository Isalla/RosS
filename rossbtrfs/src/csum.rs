//! CRC32C (Castagnoli, reflektiert, Poly 0x82F63B78) — die Pruefsumme, die
//! Btrfs standardmaessig unter Typ 0 meint (der Typname `CRC32` ist ein
//! historisches Erbe; der Kernel nutzt dafuer crc32c). Bewusst ein eigener
//! Code zum GPT-CRC32 von rossblk: anderer Pol, anderes Ergebnis.
//!
//! Tabelle wird const generiert — kein statischer Datenblock, kein Heap.

const fn tabelle() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut c = i as u32;
        let mut j = 0;
        while j < 8 {
            c = if c & 1 != 0 {
                (c >> 1) ^ 0x82F6_3B78
            } else {
                c >> 1
            };
            j += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

static TBL: [u32; 256] = tabelle();

/// CRC32C ueber `daten` (init 0xFFFF_FFFF, Final-Xor — wie iSCSI/Btrfs).
pub fn crc32c(daten: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in daten {
        c = TBL[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    !c
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn standard_vektor_und_leer() {
        // Der kanonische CRC32C-Testwert (iSCSI): "123456789" -> 0xE3069283.
        assert_eq!(crc32c(b"123456789"), 0xE306_9283);
        assert_eq!(crc32c(&[]), 0);
        // Und ausdruecklich NICHT das GPT-CRC32 (0xCBD4AC0D fuer denselben Text).
        assert_ne!(crc32c(b"123456789"), rossblk::crc32(b"123456789"));
    }

    #[test]
    fn ein_einzelnes_byte_vektor() {
        // Referenz (nachgerechnete CRC32C-Tabelle): 0x00 -> 0x527D5351,
        // 0xFF -> 0xFF000000.
        assert_eq!(crc32c(&[0x00]), 0x527D_5351);
        assert_eq!(crc32c(&[0xFF]), 0xFF00_0000);
    }

    #[test]
    fn einzelne_bytes_unterscheiden_sich() {
        assert_ne!(crc32c(&[0]), crc32c(&[1]));
        // Aenderung an jeder Position eines Frames aendert die Pruefsumme.
        let base = vec![0xA5u8; 4096];
        let vor = crc32c(&base);
        for at in [0usize, 1, 511, 512, 2048, 4095] {
            let mut ander = base.clone();
            ander[at] ^= 0x01;
            assert_ne!(crc32c(&ander), vor, "Bitflip bei {at} blieb unbemerkt");
        }
    }
}
