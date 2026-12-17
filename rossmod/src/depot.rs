//! Update-Depot (§8, M2-13): rohe Ablage für genau ein signiertes Paket.
//!
//! Die Depot-Partition (`plan::T_DEPOT`) traegt einen 512-Byte-Kopf und
//! dahinter die `.rpp`-Bytes (`crate::container`). Der Kopf verspricht
//! Laenge und Pruefsumme — Transport-Sicherheit; die echte Bindung ist die
//! Paket-Signatur, die der Kernelpruefer zuerst fragt. Zweite
//! Implementierung des Kopfs: `scripts/mkupdate.py` (unabhaengig geschrieben,
//! dieselben Bytes — ein Host-Test haelt beide aneinander fest).
//!
//! Layout des Kopfs (little-endian, ein LBA):
//!
//! ```text
//! 0..8    Magie b"ROSSDEP1"
//! 8..16   paket_len  u64   (Bytes des Pakets, ab dem naechsten LBA)
//! 16..20  paket_crc  u32   (CRC-32/ISO-HDLC ueber die Paketbytes)
//! 20..512 null, muss null sein
//! ```

/// Magie des Depot-Kopfs.
pub const KOPF_MAGIE: &[u8; 8] = b"ROSSDEP1";

/// Groesse des Kopfes: genau ein LBA.
pub const KOPF_GROESSE: usize = 512;

/// Niedrigste glaubwuerdige Paketlaenge: der kurzmoegliche gueltige
/// Container (Magic + zwei u32-Felder) ist 12 Byte.
pub const PAKET_MIN: u64 = 12;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct DepotKopf {
    pub paket_len: u64,
    pub paket_crc: u32,
}

/// CRC-32/ISO-HDLC — dieselbe Regel wie `rossblk::crc32` und Python
/// `zlib.crc32` (bewusst kopiert: rossmod haengt nicht an rossblk).
fn crc32(data: &[u8]) -> u32 {
    let mut tabelle = [0u32; 256];
    for (i, eintrag) in tabelle.iter_mut().enumerate() {
        let mut k = i as u32;
        for _ in 0..8 {
            k = if k & 1 != 0 {
                (k >> 1) ^ 0xEDB8_8320
            } else {
                k >> 1
            };
        }
        *eintrag = k;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = (crc >> 8) ^ tabelle[((crc ^ b as u32) & 0xFF) as usize];
    }
    !crc
}

/// Liest den Kopf streng. Fremde Magie, Null-Laenge, stiller Ueberlauf der
/// Obergrenze oder Gefuelltes im Reservat — alles `None`.
pub fn kopf_lesen(kopf: &[u8], kapazitaet: u64) -> Option<DepotKopf> {
    if kopf.len() < KOPF_GROESSE || &kopf[..8] != KOPF_MAGIE {
        return None;
    }
    let paket_len = u64::from_le_bytes(kopf[8..16].try_into().ok()?);
    let paket_crc = u32::from_le_bytes(kopf[16..20].try_into().ok()?);
    if paket_len < PAKET_MIN {
        return None;
    }
    // Das Paket muss vollstaendig in die Partition passen (Kopf mitgerechnet,
    // ueberlauficher Test).
    let gesamt = paket_len.checked_add(KOPF_GROESSE as u64)?;
    if gesamt > kapazitaet {
        return None;
    }
    if kopf[20..KOPF_GROESSE].iter().any(|&b| b != 0) {
        return None;
    }
    Some(DepotKopf {
        paket_len,
        paket_crc,
    })
}

/// Hat das gelesene Paket die vom Kopf versprochene Pruefsumme?
pub fn paket_passt(kopf: &DepotKopf, paket: &[u8]) -> bool {
    paket.len() as u64 == kopf.paket_len && crc32(paket) == kopf.paket_crc
}

/// Baut den Kopf zu einem Paket ( fuer den kuenftigen Installer; der
/// Host-Bauweg ist `scripts/mkupdate.py`).
pub fn kopf_bauen(paket: &[u8]) -> [u8; KOPF_GROESSE] {
    let mut kopf = [0u8; KOPF_GROESSE];
    kopf[..8].copy_from_slice(KOPF_MAGIE);
    kopf[8..16].copy_from_slice(&(paket.len() as u64).to_le_bytes());
    kopf[16..20].copy_from_slice(&crc32(paket).to_le_bytes());
    kopf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_ist_standard_iso_hdlc() {
        // Derselbe Anker wie in rossblk: der Klassiker.
        assert_eq!(crc32(b"123456789"), 0xCB_F4_39_26);
        assert_eq!(crc32(&[]), 0);
    }

    #[test]
    fn kopf_runderlauf_und_strenge() {
        let paket = [7u8; 4096];
        let kopf_bytes = kopf_bauen(&paket);
        let k = kopf_lesen(&kopf_bytes, 1 << 20).expect("kopf");
        assert_eq!(k.paket_len, 4096);
        assert!(paket_passt(&k, &paket));
        // Eine Byte-Drehung am Paket zerlegt die Pruefsumme.
        let mut entstellt = paket;
        entstellt[100] ^= 1;
        assert!(!paket_passt(&k, &entstellt));
        // Kapazitaet: Kopf + Paket muessen hinein, ueberlauficher Bluff nicht.
        assert!(kopf_lesen(&kopf_bytes, 4096).is_none());
        assert_eq!(
            kopf_lesen(&kopf_bytes, 4096 + 512).map(|k| k.paket_len),
            Some(4096)
        );
        // Fremde Magie und Gefuelltes im Reservat: kein Kopf.
        assert!(kopf_lesen(&[0u8; 512], 1 << 20).is_none());
        let mut voll = kopf_bytes;
        voll[300] = 1;
        assert!(kopf_lesen(&voll, 1 << 20).is_none());
        // u64-Ueberlaufbluff: len = u64::MAX.
        let mut ueber = kopf_bytes;
        ueber[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(kopf_lesen(&ueber, 1 << 20).is_none());
    }
}
