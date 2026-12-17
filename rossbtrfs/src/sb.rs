//! Der Superblock: erste Stufe jedes Mounts. Hier faellt die Entscheidung,
//! ob Ross dieses Bild ueberhaupt anfasst — nach Pruefsumme, Magic und den
//! Feature-Bits, nie nach gutem Zureden.

use crate::csum::crc32c;
use crate::*;
use alloc::vec::Vec;

/// Die gelesenen, geprueften Felder des primären Superblocks.
#[derive(Debug, Clone)]
pub struct Superblock {
    /// Transaktionsnummer des Bildes.
    pub generation: u64,
    pub total_bytes: u64,
    pub bytes_used: u64,
    /// Byte-Zahl je Sektor (Daten-Grundmaß, auch der Csum-Steine).
    pub sectorsize: u32,
    /// Byte-Groesse eines Baumblocks.
    pub nodesize: u32,
    pub stripesize: u32,
    /// Logische Adresse des Root-Baums (Subvolume-Baum von 5).
    pub root_bytenr: u64,
    pub root_level: u8,
    /// Logische Adresse des Chunk-Baums.
    pub chunk_root_bytenr: u64,
    pub chunk_root_level: u8,
    /// Transaktionsnummer, unter der der Chunk-Baum zuletzt beglaubigt wurde.
    pub chunk_root_generation: u64,
    pub num_devices: u64,
    pub fsid: [u8; 16],
    /// FSID, mit dem die Baumkoepfe schreiben (METADATA_UUID-Zweig).
    pub baum_fsid: [u8; 16],
    /// Etikett als Rohe Bytes (UTF-8 sein kann, aber nicht muss).
    pub label: Vec<u8>,
    pub compat: u64,
    pub compat_ro: u64,
    pub incompat: u64,
}

impl Superblock {
    /// Prueft eine 4096-Byte-Kopie auf magische und maßliche Ehrlichkeit.
    ///
    /// Die Reihenfolge ist die Sicherheitsreihenfolge: erst die Pruefsumme
    /// ueber alles ausser ihrem eigenen Feld (LE32 an [0..4), CRC32C ueber
    /// [32..4096) — so rechnet der Kernel, fs/btrfs/fs.c), dann Magic und
    /// Zauberzahlen, dann die Feature-Gates. Ein Feld wird nie vor seiner
    /// Pruefung benutzt.
    pub(crate) fn parse(roh: &[u8], expected_bytenr: u64) -> Ergebnis<Superblock> {
        if roh.len() != SUPER_INFO_GROESSE {
            return Err(BtrfsError::KeinBtrfs);
        }
        // Pruefsumme: gespeichert als LE32 an [0..4), berechnet ueber
        // [32..4096).
        let gesichert = le32(roh, SB_CSUM).ok_or(BtrfsError::KeinBtrfs)?;
        if csum32_le(&roh[KOPF_CSUM_FELD..]) != gesichert {
            return Err(BtrfsError::Pruefsumme);
        }
        if le64(roh, SB_MAGIC) != Some(MAGIE) {
            return Err(BtrfsError::KeinBtrfs);
        }
        if le64(roh, SB_BYTENR) != Some(expected_bytenr) {
            // Die Kopie luegt ueber ihren eigenen Platz.
            return Err(BtrfsError::KeinBtrfs);
        }
        let csum_typ = le16(roh, SB_CSUM_TYPE).ok_or(BtrfsError::KeinBtrfs)?;
        if csum_typ != 0 {
            // Nur CRC32C (Kernel-Name "CRC32") — XXhash/SHA256/Blake offen.
            return Err(BtrfsError::Checksummentyp(csum_typ));
        }

        let sectorsize = le32(roh, SB_SECTORSIZE).ok_or(BtrfsError::KeinBtrfs)?;
        let nodesize = le32(roh, SB_NODESIZE).ok_or(BtrfsError::KeinBtrfs)?;
        let stripesize = le32(roh, SB_STRIPE_SIZE).ok_or(BtrfsError::KeinBtrfs)?;
        if !potzwei(sectorsize, 512, 65536) || stripesize != sectorsize {
            return Err(BtrfsError::KeinBtrfs);
        }
        // Baum blocks: Zweierpotenz, groesster erlaubter Metadata-Block.
        if !potzwei(nodesize, 4096, 65536) {
            return Err(BtrfsError::KeinBtrfs);
        }
        // Der Kopf darf nie groesser sein als ein Baumblock selbst.
        if (KOPF_GROESSE + EINTRAG_GROESSE) as u32 > nodesize {
            return Err(BtrfsError::KeinBtrfs);
        }

        let sys_chunk_groesse = le32(roh, SB_SYS_CHUNK_SIZE).ok_or(BtrfsError::KeinBtrfs)?;
        if sys_chunk_groesse as usize > SB_SYS_CHUNKS_GROESSE {
            return Err(BtrfsError::KeinBtrfs);
        }

        let compat = le64(roh, SB_COMPAT).ok_or(BtrfsError::KeinBtrfs)?;
        let compat_ro = le64(roh, SB_COMPAT_RO).ok_or(BtrfsError::KeinBtrfs)?;
        let incompat = le64(roh, SB_INCOMPAT).ok_or(BtrfsError::KeinBtrfs)?;
        // Kernel-Lesart fuer Read-only: unbekanntes Bit = Finger weg.
        if compat != 0 {
            // Der Kernel prueft compat beim Mount nicht — hier gilt Strenge:
            // unbekanntes Bit, unbekannter Reader.
            return Err(BtrfsError::UnbekanntesBit(compat));
        }
        if compat_ro & !COMPAT_RO_BEKANNT != 0 {
            return Err(BtrfsError::UnbekanntesBit(compat_ro & !COMPAT_RO_BEKANNT));
        }
        if incompat & !INCOMPAT_BEKANNT != 0 {
            return Err(BtrfsError::UnbekanntesBit(incompat & !INCOMPAT_BEKANNT));
        }

        let num_devices = le64(roh, SB_NUM_DEVICES).ok_or(BtrfsError::KeinBtrfs)?;
        if num_devices != 1 {
            return Err(BtrfsError::MehrGeraete);
        }

        let root_level = roh[SB_ROOT_LEVEL];
        let chunk_root_level = roh[SB_CHUNK_ROOT_LEVEL];
        if root_level as usize >= MAX_BAUMSTUFEN || chunk_root_level as usize >= MAX_BAUMSTUFEN {
            return Err(BtrfsError::KeinBtrfs);
        }

        let mut fsid = [0u8; 16];
        fsid.copy_from_slice(&roh[SB_FSID..SB_FSID + 16]);
        // Mit METADATA_UUID schreiben die Baeume die metadata_uuid.
        let mut baum_fsid = fsid;
        if incompat & (1 << 10) != 0 {
            baum_fsid.copy_from_slice(&roh[SB_METADATA_UUID..SB_METADATA_UUID + 16]);
        }

        // Etikett: bis zum ersten Nullbyte, Rohe Bytes ohne Umweg.
        let roh_label = &roh[SB_LABEL..SB_LABEL + SB_LABEL_GROESSE];
        let ende = roh_label
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(roh_label.len());
        let label = roh_label[..ende].to_vec();

        Ok(Superblock {
            generation: le64(roh, SB_GENERATION).ok_or(BtrfsError::KeinBtrfs)?,
            total_bytes: le64(roh, SB_TOTAL_BYTES).ok_or(BtrfsError::KeinBtrfs)?,
            bytes_used: le64(roh, SB_BYTES_USED).ok_or(BtrfsError::KeinBtrfs)?,
            sectorsize,
            nodesize,
            stripesize,
            root_bytenr: le64(roh, SB_ROOT).ok_or(BtrfsError::KeinBtrfs)?,
            root_level,
            chunk_root_bytenr: le64(roh, SB_CHUNK_ROOT).ok_or(BtrfsError::KeinBtrfs)?,
            chunk_root_level,
            chunk_root_generation: le64(roh, SB_CHUNK_ROOT_GEN).ok_or(BtrfsError::KeinBtrfs)?,
            num_devices,
            fsid,
            baum_fsid,
            label,
            compat,
            compat_ro,
            incompat,
        })
    }
}

/// Die Pruefsummen-Form, die Btrfs in Kopf und Superblock speichert: das
/// kanonische CRC32C (Init Invertierung, Final Invertierung), abgelegt als
/// little-endian-u32. Der Wert ist ein gewoehnliches u32 — die Ordnung
/// stecken Kopf und Superblock beim Vergleichen selbst hinein.
pub(crate) fn csum32_le(daten: &[u8]) -> u32 {
    crc32c(daten)
}

/// Superblock-Position in LBAs (Geraet mit 512 Bytes je LBA): 64 KiB.
pub(crate) const SB_LBA: u64 = SUPER_INFO_OFFSET / LBA_GROESSE as u64;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helfer_ist_das_kanonische_crc32c() {
        assert_eq!(csum32_le(b"123456789"), 0xE306_9283);
    }
}
