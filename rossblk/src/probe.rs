//! Fremde Partitionen erkennen, ohne sie zu lesen — Stufe 1 des
//! Windows-/Linux-Beistands (§13 M0: OS-Erkennung; M3: Explorer).
//!
//! Zwei getrennte Huerfen:
//! 1. [`beschreibung`] ordnet Typ-GUIDs (Windows-/Linux-/Apple-Standardwerte)
//!    lesbare Namen zu — reine Tabelle, kein I/O.
//! 2. [`fs_typ`] liest nur die wenigen Superblock-Magics einer Partition
//!    (NTFS/FAT/exFAT am Bootsektor, ext bei 1024, Swap bei 4084, Btrfs bei
//!    65536). Es wird keine Struktur fremder Dateisysteme interpretiert —
//!    das ist die Angriffsflaeche, vor der diese Stufe bewusst Halt macht.
//!    Wer Inhalte *liest* (ext4/NTFS-Treiber, M3), lebt spaeter als
//!    read-only-Modul in Quarantäne hinter §5/§22, nie im Kern.

use crate::{le16, le32, plan, BlockDevice, Guid, LBA_BYTES};

/// Erkannter Inhalt einer Partition oder Platte — nur Typ, nie Vertrauen.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Fs {
    Fat,
    Exfat,
    Ntfs,
    Ext,
    Btrfs,
    Swap,
    /// Keine Magics, Sektoren null — ungenutzter Raum.
    Leer,
    /// Erkannt wird nichts; das heisst nicht "gefaehrlich", nur "fremd".
    Unknown,
}

impl Fs {
    pub fn name(self) -> &'static str {
        match self {
            Fs::Fat => "FAT",
            Fs::Exfat => "exFAT",
            Fs::Ntfs => "NTFS",
            Fs::Ext => "ext2/3/4",
            Fs::Btrfs => "Btrfs",
            Fs::Swap => "Swap",
            Fs::Leer => "leer",
            Fs::Unknown => "unbekannt",
        }
    }
}

/// Prueft wenige Sektoren am Anfang des Bereichs `first_lba..=last_lba`.
/// Laesst sich nie auf fremde Strukturen ein: nur fixe Bytefolgen, keine
/// Laengen aus dem Medieninhalt.
pub fn fs_typ(dev: &dyn BlockDevice, first_lba: u64, last_lba: u64) -> Fs {
    if last_lba < first_lba {
        return Fs::Unknown;
    }
    let verfuegbar = last_lba - first_lba + 1;
    let mut sektor = [0u8; LBA_BYTES];
    let mut erster_sektor_null = false;

    if dev.read_blocks(first_lba, &mut sektor).is_ok() {
        if sektor.iter().all(|&b| b == 0) {
            erster_sektor_null = true;
        }
        let boot_sig = sektor[510] == 0x55 && sektor[511] == 0xAA;
        if boot_sig && &sektor[3..11] == b"NTFS    " {
            return Fs::Ntfs;
        }
        if boot_sig && &sektor[3..11] == b"EXFAT   " {
            return Fs::Exfat;
        }
        // FAT12/16 traegt seine System-ID bei 54, FAT32 bei 82 (BPB-Feld).
        if boot_sig && matches!(&sektor[54..62], b"FAT16   " | b"FAT     ") {
            return Fs::Fat;
        }
        if boot_sig && &sektor[82..90] == b"FAT32   " {
            return Fs::Fat;
        }
    }

    // ext-Superblock bei Offset 1024 (= LBA +2): Pruefwort 0xEF53,
    // Blockgroessen-Exponent tragfaehig, Inodes vorhanden.
    if verfuegbar > 2
        && dev.read_blocks(first_lba + 2, &mut sektor).is_ok()
        && le16(&sektor, 56) == 0xEF53
        && le32(&sektor, 24) <= 6
        && le32(&sektor, 0) != 0
    {
        return Fs::Ext;
    }

    // Linux-Swap: Magics bei Offset 4084 (Sektor 7, Versatz 500).
    if verfuegbar > 7
        && dev.read_blocks(first_lba + 7, &mut sektor).is_ok()
        && matches!(&sektor[500..510], b"SWAP-SPACE" | b"SWAPSPACE2")
    {
        return Fs::Swap;
    }

    // Btrfs-Superblock bei Offset 65536 (= LBA +128).
    if verfuegbar > 128
        && dev.read_blocks(first_lba + 128, &mut sektor).is_ok()
        && &sektor[0..8] == b"_BHRfS_M"
    {
        return Fs::Btrfs;
    }

    if erster_sektor_null {
        if verfuegbar <= 2 {
            return Fs::Leer;
        }
        if dev.read_blocks(first_lba + 2, &mut sektor).is_ok() && sektor.iter().all(|&b| b == 0) {
            return Fs::Leer;
        }
    }
    Fs::Unknown
}

// --- Typ-GUID-Tabelle (verifiziert: UEFI-Spezifikation + Microsoft-Doku) ---

pub const T_ESP: Guid = Guid::gemischt(
    0xC12A_7328,
    0xF81F,
    0x11D2,
    [0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B],
);
pub const T_MS_BASIC: Guid = Guid::gemischt(
    0xEBD0_A0A2,
    0xB9E5,
    0x4433,
    [0x87, 0xC0, 0x68, 0xB6, 0xB7, 0x26, 0x99, 0xC7],
);
pub const T_MSR: Guid = Guid::gemischt(
    0xE3C9_E316,
    0x0B5C,
    0x4DB8,
    [0x81, 0x7D, 0xF9, 0x2D, 0xF0, 0x02, 0x15, 0xAE],
);
pub const T_MS_RECOVERY: Guid = Guid::gemischt(
    0xDE94_BBA4,
    0x06D1,
    0x4D40,
    [0xA1, 0x6A, 0xBF, 0xD5, 0x01, 0x79, 0xD6, 0xAC],
);
pub const T_LDM_META: Guid = Guid::gemischt(
    0x5808_C8AA,
    0x7E8F,
    0x42E0,
    [0x85, 0xD2, 0xE1, 0xE9, 0x04, 0x34, 0xCF, 0xB3],
);
pub const T_LDM_DATA: Guid = Guid::gemischt(
    0xAF9B_60A0,
    0x1431,
    0x4F62,
    [0xBC, 0x68, 0x33, 0x11, 0x71, 0x4A, 0x69, 0xAD],
);
pub const T_LINFS: Guid = Guid::gemischt(
    0x0FC6_3DAF,
    0x8483,
    0x4772,
    [0x8E, 0x79, 0x3D, 0x69, 0xD8, 0x47, 0x7D, 0xE4],
);
pub const T_LINHOME: Guid = Guid::gemischt(
    0x933A_C7E1,
    0x2EB4,
    0x4F13,
    [0xB8, 0x44, 0x0E, 0x14, 0xE2, 0xAE, 0xF9, 0x15],
);
pub const T_LINSWAP: Guid = Guid::gemischt(
    0x0657_FD6D,
    0xA4AB,
    0x43C4,
    [0x84, 0xE5, 0x09, 0x33, 0xC8, 0x4B, 0x4F, 0x4F],
);
pub const T_LVM: Guid = Guid::gemischt(
    0xE6D6_D379,
    0xF507,
    0x44C2,
    [0xA2, 0x3C, 0x23, 0x8F, 0x2A, 0x3D, 0xF9, 0x28],
);
pub const T_RAID: Guid = Guid::gemischt(
    0xA19D_880F,
    0x05FC,
    0x4D3D,
    [0xA0, 0x06, 0x74, 0x3F, 0x0F, 0x84, 0x91, 0x1E],
);
pub const T_HFSPLUS: Guid = Guid::gemischt(
    0x4846_5300,
    0x0000,
    0x11AA,
    [0xAA, 0x11, 0x00, 0x30, 0x65, 0x43, 0xEC, 0xAC],
);
pub const T_APFS: Guid = Guid::gemischt(
    0x7C34_57EF,
    0x0000,
    0x11AA,
    [0xAA, 0x11, 0x00, 0x30, 0x65, 0x43, 0xEC, 0xAC],
);

const BEKANNTE: [(Guid, &str); 13] = [
    (T_ESP, "EFI System-Partition"),
    (T_MS_BASIC, "MS basic data (Windows)"),
    (T_MSR, "Microsoft reserved (MSR)"),
    (T_MS_RECOVERY, "Windows-Wiederherstellung"),
    (T_LDM_META, "LDM-Metadaten (dynamische Disk)"),
    (T_LDM_DATA, "LDM-Volumen (dynamische Disk)"),
    (T_LINFS, "Linux-Daten (ext/xfs/btrfs ...)"),
    (T_LINHOME, "Linux /home"),
    (T_LINSWAP, "Linux swap"),
    (T_LVM, "LVM-Physical-Volume"),
    (T_RAID, "Linux Software-RAID"),
    (T_HFSPLUS, "Apple HFS+ (nur weitergereicht)"),
    (T_APFS, "Apple APFS (nur weitergereicht)"),
];

/// Lesbarer Name einer fremden Typ-GUID; Ross-eigene Rollen zuerst
/// (`plan::rollen_name`), dann die Tabelle. None = unbekannter Typ.
pub fn beschreibung(typ: Guid) -> Option<&'static str> {
    if let Some(rolle) = plan::rollen_name(typ) {
        return Some(rolle);
    }
    BEKANNTE
        .into_iter()
        .find(|(g, _)| *g == typ)
        .map(|(_, b)| b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlockError, ImageDisk};

    fn probe(bild: &[u8]) -> Fs {
        let dev = ImageDisk::new(bild).expect("bild");
        fs_typ(&dev, 0, (bild.len() / LBA_BYTES) as u64 - 1)
    }

    #[test]
    fn gemischte_byte_reihenfolge_korrekt() {
        // ESP-GUID C12A7328-F81F-11D2-BA4B-00A0C93EC93B — erste drei Felder
        // little-endian, so wie GPT sie speichert (Vergleichswert von Hand).
        assert_eq!(
            T_ESP.0,
            [
                0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E,
                0xC9, 0x3B
            ]
        );
        assert_ne!(T_MS_BASIC, T_ESP);
    }

    #[test]
    fn beschreibung_kennt_fremde_und_eigene_typen() {
        assert_eq!(beschreibung(T_MS_BASIC), Some("MS basic data (Windows)"));
        assert_eq!(
            beschreibung(T_LINFS),
            Some("Linux-Daten (ext/xfs/btrfs ...)")
        );
        assert_eq!(beschreibung(plan::T_ROOT_A), Some("Ross Root A"));
        assert_eq!(beschreibung(Guid(*b"ROSS-irgendwas!?")), None);
    }

    #[test]
    fn bootsektor_magics() {
        let mut bild = [0u8; 3 * LBA_BYTES];
        bild[510] = 0x55;
        bild[511] = 0xAA;
        bild[3..11].copy_from_slice(b"NTFS    ");
        assert_eq!(probe(&bild), Fs::Ntfs);
        bild[3..11].copy_from_slice(b"EXFAT   ");
        assert_eq!(probe(&bild), Fs::Exfat);
        bild[3..11].copy_from_slice(&[0u8; 8]);
        bild[54..62].copy_from_slice(b"FAT16   ");
        assert_eq!(probe(&bild), Fs::Fat);
        bild[54..62].copy_from_slice(&[0u8; 8]);
        bild[82..90].copy_from_slice(b"FAT32   ");
        assert_eq!(probe(&bild), Fs::Fat);
        // Ohne Bootsektor-Signatur traugt das Magic nicht:
        bild[510] = 0;
        bild[511] = 0;
        assert_eq!(probe(&bild), Fs::Unknown);
    }

    #[test]
    fn ext_swap_und_btrfs_magics() {
        let mut bild = [0u8; 200 * LBA_BYTES];
        // ext: Superblock bei 1024 = LBA 2
        bild[2 * LBA_BYTES..][..4].copy_from_slice(&4096u32.to_le_bytes()); // Inodes
        bild[2 * LBA_BYTES + 24..][..4].copy_from_slice(&0u32.to_le_bytes()); // 1024er Bloecke
        bild[2 * LBA_BYTES + 56..][..2].copy_from_slice(&0xEF53u16.to_le_bytes());
        assert_eq!(probe(&bild), Fs::Ext);
        bild[2 * LBA_BYTES + 56..][..2].copy_from_slice(&0u16.to_le_bytes());

        // Swap: Magic bei 4084 = Sektor 7, Versatz 500
        bild[7 * LBA_BYTES + 500..][..10].copy_from_slice(b"SWAP-SPACE");
        assert_eq!(probe(&bild), Fs::Swap);
        bild[7 * LBA_BYTES + 500..][..10].copy_from_slice(&[0u8; 10]);

        // Btrfs: Superblock bei 65536 = LBA 128
        bild[128 * LBA_BYTES..][..8].copy_from_slice(b"_BHRfS_M");
        assert_eq!(probe(&bild), Fs::Btrfs);
    }

    #[test]
    fn ext_prueft_mehr_als_nur_das_magic() {
        let mut bild = [0u8; 3 * LBA_BYTES];
        // Magic ja, aber Blockgroessen-Exponent groeessenwahnsinnig:
        bild[2 * LBA_BYTES + 24..][..4].copy_from_slice(&99u32.to_le_bytes());
        bild[2 * LBA_BYTES + 56..][..2].copy_from_slice(&0xEF53u16.to_le_bytes());
        assert_eq!(probe(&bild), Fs::Unknown);
        // Exponent okay, aber keine Inodes:
        bild[2 * LBA_BYTES + 24..][..4].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(probe(&bild), Fs::Unknown);
    }

    #[test]
    fn leer_und_unbekannt_und_grenzen() {
        let bild = [0u8; 4 * LBA_BYTES];
        assert_eq!(probe(&bild), Fs::Leer);
        let muell = [0xA5u8; 4 * LBA_BYTES];
        assert_eq!(probe(&muell), Fs::Unknown);
        // Rueckwaertz-Bereich: kein Panic, nur Unknown.
        let dev = ImageDisk::new(&bild).expect("bild");
        assert_eq!(fs_typ(&dev, 3, 1), Fs::Unknown);
        // Geraet mit Fehlern: ebenfalls kein Panic.
        struct Kaputt;
        impl BlockDevice for Kaputt {
            fn block_size(&self) -> usize {
                LBA_BYTES
            }
            fn block_count(&self) -> u64 {
                4
            }
            fn read_blocks(&self, _: u64, _: &mut [u8]) -> Result<(), BlockError> {
                Err(BlockError::Io)
            }
        }
        assert_eq!(fs_typ(&Kaputt, 0, 3), Fs::Unknown);
    }
}
