//! Ross-Lesefundament für Btrfs (M2, §13/§8): ein Read-only-Betrachter für
//! das Dateisystem des Linux-Nachbarn — gebaute Bilder, nie Fremdgut-Code.
//!
//! Bewusste Grenzen (dokumentierte Lücken, keine Überraschungen):
//! - Nur PROFILE SINGLE mit einem Stripe, nur unkomprimierte/unkryptierte
//!   Extents, nur ein Gerät, nur CRC32C. Alles andere wird beim Mount oder
//!   am Extent mit einer benannten Ursache abgewiesen — niemals geraten.
//! - Nur Metadata-Prüfsummen (Kopf + Baumblöcke) und Daten-Prüfsummen über
//!   den Csum-Baum; die Logik der freien Räume wird nie angefasst.
//! - Fremde Partitionen bleiben bis zur Quarantäne (M3) unerforscht; dieses
//!   Crate ist der Reader für Bilder, die Ross selbst anlegt oder pruefend
//!   einhaengt.
//!
//! Vertrauensregel durchgehend: Laengen, Zahlen und Adressen aus dem Bild
//! werden erst geprueft, dann benutzt. Der Leser folgt keinem Wert, bevor er
//! nicht weis, dass er in die Scheibe passt.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod csum;

mod chunk;
mod sb;
mod tree;
mod vol;

pub use sb::Superblock;
pub use tree::Schluessel;
pub use vol::{Art, Btrfs, Direintrag, Info};

pub use rossblk::BlockError;

/// Alles, was beim Oeffnen oder Lesen schieflaufen kann — benannt, damit der
/// Aufrufer unterscheiden kann, ob das Bild fremd, neu oder beschadigt ist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BtrfsError {
    /// Das Geraet meldet Fehler.
    Io(BlockError),
    /// Pruefsumme paß nicht — Bild ist an dieser Stelle beschadigt.
    Pruefsumme,
    /// Kein Btrfs (Magic fehlt, Kopfpaß nicht, ebenerdiger Muell).
    KeinBtrfs,
    /// Unbekanntes Feature-Bit am Superblock: `Kompat`, `KompatRo(n)` oder
    /// `Incompat(n)` — Ross kennt den Leser dafuer nicht und laesst es sein.
    UnbekanntesBit(u64),
    /// Unbekannter Checksummentyp — nur CRC32C (Typ 0) wird geoffnet.
    Checksummentyp(u16),
    /// Mehr als ein Geraet, oder Stripe zeigt auf fremde Gerate-Id.
    MehrGeraete,
    /// Chunk-Profil, das dieser Reader nicht kann (RAID, DUP, gemischte
    /// Gruppen) oder sich mit einem anderen Chunk ueberschneidet.
    Profil(u64),
    /// Baumstruktur defekt: Groessen, Ebenen, Verweise oder die
    /// Leseschritte laufen aus dem Ruder.
    BaumDefekt,
    /// Logische Adresse liegt in keinem Chunk.
    KeineKarte,
    /// Extent ist komprimiert oder verschluesselt — hier endet der M2-Leser.
    Kodierung,
    /// Pfad existiert nicht (oder fuehrt durch eine Datei/Symlink).
    PfadNichtGefunden,
    /// Der Pfadabschnitt, der ein Verzeichnis sein sollte, ist keines.
    KeinVerzeichnis,
    /// Fuer eine Datei wurde ein Verzeichnis angefordert (und umgekehrt).
    IstVerzeichnis,
    /// Die Datei ist groesser als der Zielpuffer.
    ZuGross,
}

impl From<BlockError> for BtrfsError {
    fn from(fehler: BlockError) -> Self {
        BtrfsError::Io(fehler)
    }
}

pub type Ergebnis<T> = core::result::Result<T, BtrfsError>;

/* ---------- Offsets und Zauberzahlen: verbriefte Konstanten ----------
Alle Werte aus include/uapi/linux/{btrfs_tree.h,btrfs.h} des aktuellen
Kernel-Master (Niederschrift im Arbeitsverzeichnis, 2026-12-17) — und
aus fs/btrfs/{disk-io.c,fs.c} die Pruefsummen-Regel:
Stored = LE32 an Byte [0..4), CRC32C ueber [32..laenge) des Blocks. */

/// Byte-Offset der primären Superblock-Kopie.
pub(crate) const SUPER_INFO_OFFSET: u64 = 65_536;
/// Groesse des Superblock-Blocks.
pub(crate) const SUPER_INFO_GROESSE: usize = 4096;
/// Bytes je LBA — das Geraet muss 512 liefern (wie GPT-Parser).
pub(crate) const LBA_GROESSE: usize = 512;

pub(crate) const MAGIE: u64 = 0x4D5F_5366_5248_425F;

// Superblock-Feld-Offsets.
pub(crate) const SB_CSUM: usize = 0;
pub(crate) const SB_FSID: usize = 32;
pub(crate) const SB_BYTENR: usize = 48;
pub(crate) const SB_MAGIC: usize = 64;
pub(crate) const SB_GENERATION: usize = 72;
pub(crate) const SB_ROOT: usize = 80;
pub(crate) const SB_CHUNK_ROOT: usize = 88;
pub(crate) const SB_TOTAL_BYTES: usize = 112;
pub(crate) const SB_BYTES_USED: usize = 120;
pub(crate) const SB_NUM_DEVICES: usize = 136;
pub(crate) const SB_SECTORSIZE: usize = 144;
pub(crate) const SB_NODESIZE: usize = 148;
pub(crate) const SB_STRIPE_SIZE: usize = 156;
pub(crate) const SB_SYS_CHUNK_SIZE: usize = 160;
pub(crate) const SB_CHUNK_ROOT_GEN: usize = 164;
pub(crate) const SB_COMPAT: usize = 172;
pub(crate) const SB_COMPAT_RO: usize = 180;
pub(crate) const SB_INCOMPAT: usize = 188;
pub(crate) const SB_CSUM_TYPE: usize = 196;
pub(crate) const SB_ROOT_LEVEL: usize = 198;
pub(crate) const SB_CHUNK_ROOT_LEVEL: usize = 199;
// (struct btrfs_dev_item bei 201, 98 Bytes: devid u64 an +0, uuid an +66 —
//  das Multi-Geraet-Tor sitzt am Superblock-Feld num_devices, 136.)
pub(crate) const SB_LABEL: usize = 299;
pub(crate) const SB_LABEL_GROESSE: usize = 256;
pub(crate) const SB_METADATA_UUID: usize = 571;
pub(crate) const SB_SYS_CHUNKS: usize = 811;
pub(crate) const SB_SYS_CHUNKS_GROESSE: usize = 2048;

// Baumkopf (struct btrfs_header, gepackt).
pub(crate) const KOPF_GROESSE: usize = 101;
pub(crate) const KOPF_CSUM_FELD: usize = 32;
pub(crate) const KOPF_FSID: usize = 32;
pub(crate) const KOPF_BYTENR: usize = 48;
// (flags @56, chunk_tree_uuid @64, generation @80 — hier unbenutzt.)
pub(crate) const KOPF_EIGENTUEMER: usize = 88;
pub(crate) const KOPF_NRITEAMS: usize = 96;
pub(crate) const KOPF_EBENE: usize = 100;

/// struct btrfs_item: Schluessel (17) + offset (4) + size (4).
pub(crate) const EINTRAG_GROESSE: usize = 25;
/// struct btrfs_key_ptr: Schluessel (17) + blockptr (8) + generation (8).
pub(crate) const ZEIGER_GROESSE: usize = 33;
/// struct btrfs_disk_key gepackt: objectid (8) + typ (1) + offset (8).
pub(crate) const SCHLUESSEL_GROESSE: usize = 17;

// Schluesseltypen.
pub(crate) const T_INODE: u8 = 1;
pub(crate) const T_INODE_REF: u8 = 12;
// (DIR_ITEM 84 fuehrt denselben Namen wie DIR_INDEX 96, nur hashed —
//  der Leser nimmt den Index, er ist sortiert und eindeutig.)
pub(crate) const T_DIR_INDEX: u8 = 96;
pub(crate) const T_EXTENT_DATA: u8 = 108;
pub(crate) const T_EXTENT_CSUM: u8 = 128;
pub(crate) const T_ROOT_ITEM: u8 = 132;
pub(crate) const T_CHUNK_ITEM: u8 = 228;

// Objekt-Ids der Systembaeume.
pub(crate) const OBJ_CHUNK_BAUM: u64 = 3;
pub(crate) const OBJ_FS_WURZEL: u64 = 5;
pub(crate) const OBJ_CSUM_BAUM: u64 = 7;
/// Inode-Nummer des Wurzelverzeichnisses jedes Subvolumes.
pub(crate) const INO_WURZEL: u64 = 256;

// struct btrfs_inode_item-Offsets.
pub(crate) const INODE_GROESSE: usize = 160;
pub(crate) const INODE_GROESSE_FELD: usize = 16;
pub(crate) const INODE_NLINK: usize = 40;
pub(crate) const INODE_MODUS: usize = 52;
// (generation @0, transid @8, rdev @56, flags @64.)

// struct btrfs_root_item: inode (160) | generation | root_dirid | bytenr.
pub(crate) const WURZELITEM_MIN: usize = 239;
pub(crate) const WURZELITEM_BYTENR: usize = 176;
pub(crate) const WURZELITEM_EBENE: usize = 238;

// struct btrfs_dir_item (30) — Name folgt, dann Zieldaten.
// (location-Schluessel @0..17, transid @17, data_len @25, art @29.)
pub(crate) const DIRITEM_GROESSE: usize = 30;
pub(crate) const DIRITEM_NAME_LAENGE: usize = 27;

// struct btrfs_file_extent_item: generation | ram_bytes | compression |
// encryption | other_encoding | type | [Inline-Daten ab 21].
// (ram_bytes @8 — fuers Entpacken da, der Roh-Leser braucht ihn nicht.)
pub(crate) const EXTENT_KOMPRESSION: usize = 16;
pub(crate) const EXTENT_VERSCHLUESSELUNG: usize = 17;
pub(crate) const EXTENT_ART: usize = 20;
pub(crate) const EXTENT_INLINE_AB: usize = 21;
pub(crate) const EXTENT_DISK_BYTENR: usize = 21;
pub(crate) const EXTENT_DISK_NUM_BYTES: usize = 29;
pub(crate) const EXTENT_OFFSET: usize = 37;
pub(crate) const EXTENT_NUM_BYTES: usize = 45;
pub(crate) const EXTENT_FIX: usize = 53;

// struct btrfs_chunk: length | owner | stripe_len | type (u64!) |
// io_align | io_width | sector_size | num_stripes | sub_stripes | stripes.
pub(crate) const CHUNK_LAENGE: usize = 0;
pub(crate) const CHUNK_TYP: usize = 24;
pub(crate) const CHUNK_STRIPE_ANZAHL: usize = 44;
pub(crate) const CHUNK_STREIFEN_AB: usize = 48;
pub(crate) const STREIFEN_GROESSE: usize = 32;
pub(crate) const STREIFEN_DEVID: usize = 0;
pub(crate) const STREIFEN_OFFSET: usize = 8;

// Block-/Chunk-Typ-Bits (struct btrfs_chunk.type).
pub(crate) const BLOCKGRP_FUNKTION: u64 = 0b111; // DATA | SYSTEM | METADATA

// Feature-Bits (btrfs.h, Kernel-Master 2026-12): die MASKEN, die dieser
// Reader kennt. Unbekannte Bits werden abgewiesen, bekannte Luecken am
// Extent erst recht.
pub(crate) const COMPAT_RO_BEKANNT: u64 = (1 << 0) | (1 << 1) | (1 << 2) | (1 << 3); // FREE_SPACE_TREE, _VALID, VERITY, BLOCK_GROUP_TREE
                                                                                     // Die INCOMPAT-Maske unten ist der bekannte Kern; alles ausserhalb — etwa
                                                                                     // MIXED_GROUPS (1<<2), RAID56 (1<<7), RAID1C34 (1<<11), ZONED (1<<12),
                                                                                     // EXTENT_TREE_V2 (1<<13), RAID_STRIPE_TREE (1<<14), SIMPLE_QUOTA (1<<16),
                                                                                     // REMAP_TREE (1<<17) — weist der Mount ab, solange der Leser sie nicht kann.
pub(crate) const INCOMPAT_BEKANNT: u64 = (1 << 0) // MIXED_BACKREF — nurExtent-Baum, hier ungelesen
	| (1 << 1) // DEFAULT_SUBVOL — nur Root-Wahl, wir nehmen immer 5
	| (1 << 3) // COMPRESS_LZO — Flag erlaubt, extents werden geprueft
	| (1 << 4) // COMPRESS_ZSTD — dito
	| (1 << 5) // BIG_METADATA — Groessen sind am Kopf geprueft
	| (1 << 6) // EXTENDED_IREF — nur Extent-Baum
	| (1 << 8) // SKINNY_METADATA — nur Extent-Baum
	| (1 << 9) // NO_HOLES — Luecken werden zu Nullfuellern
	| (1 << 10); // METADATA_UUID — Kopf-FSID ist dann metadata_uuid

// Inode-Modus-Bits (POSIX).
pub(crate) const S_IFMT: u32 = 0xF000;
pub(crate) const S_IFDIR: u32 = 0x4000;
pub(crate) const S_IFREG: u32 = 0x8000;
pub(crate) const S_IFLNK: u32 = 0xA000;

// (dir_item.type fuehrt BTRFS_FT-* Schmuckkind fuer die Optik — der Leser
//  glaubt ausschliesslich dem inode-Modus, deshalb ist hier nichts definiert.)

/// Hartes Lesebudget pro Baumlauf: ein kaputter Baum (Zyklus im Verweis)
/// darf den Reader nie in eine Endlosschleife ziehen — Abstieg wie Vollzug.
pub(crate) const MAX_BAUMSTUFEN: usize = 9;
pub(crate) const MAX_BAUMLESE: usize = 4096;

/* ---------- Kleiner Lesehelfer: Laengen geprueft, Zahlen in Scheibe ---------- */

/// laenge gepruefter LE-Lesezugriff: None, wenn die Scheibe zu kurz ist.
pub(crate) fn le(block: &[u8], stelle: usize, breite: usize) -> Option<u64> {
    let ende = stelle.checked_add(breite)?;
    if ende > block.len() || !(1..=8).contains(&breite) {
        return None;
    }
    let mut wert = 0u64;
    for (i, &b) in block[stelle..ende].iter().enumerate() {
        wert |= (b as u64) << (8 * i);
    }
    Some(wert)
}

pub(crate) fn le16(block: &[u8], stelle: usize) -> Option<u16> {
    le(block, stelle, 2).map(|w| w as u16)
}

pub(crate) fn le32(block: &[u8], stelle: usize) -> Option<u32> {
    le(block, stelle, 4).map(|w| w as u32)
}

pub(crate) fn le64(block: &[u8], stelle: usize) -> Option<u64> {
    le(block, stelle, 8)
}

/// Zweierpotenz und im Rahmen?
pub(crate) fn potzwei(block: u32, kleinste: u32, groesste: u32) -> bool {
    block >= kleinste && block <= groesste && block.is_power_of_two()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feldverschiebungen_stimmen_in_scheibe_und_kopf() {
        // Die ersten vier Felder des Superblocks und des Baumkopfs sind
        // identisch (csum, fsid, bytenr, flags) — die Konstanten paaren.
        assert_eq!(SB_FSID, KOPF_FSID);
        assert_eq!(SB_BYTENR, KOPF_BYTENR);
        assert_eq!(SCHLUESSEL_GROESSE, 8 + 1 + 8);
        assert_eq!(EINTRAG_GROESSE, SCHLUESSEL_GROESSE + 8);
        assert_eq!(ZEIGER_GROESSE, SCHLUESSEL_GROESSE + 16);
        assert_eq!(KOPF_EBENE, KOPF_NRITEAMS + 4);
        assert_eq!(EXTENT_FIX, EXTENT_NUM_BYTES + 8);
    }

    #[test]
    fn le_liest_kleine_endianness_und_wehrt_ab() {
        let block = [0x01, 0x02, 0x03, 0x04, 0x05];
        assert_eq!(le16(&block, 0), Some(0x0201));
        assert_eq!(le32(&block, 1), Some(0x05040302));
        assert_eq!(le64(&block, 0), None); // zu kurz fuer 8 Bytes
        assert_eq!(le(&block, 3, 4), None); // ragt ueber das Ende
        assert_eq!(le(&block, 0, 0), None); // Breite 0 ist Quatsch
        assert_eq!(le(&block, 0, 9), None); // und Breite 9 auch
    }

    #[test]
    fn potenzen_werden_erkannt() {
        assert!(potzwei(4096, 4096, 65536));
        assert!(potzwei(65536, 4096, 65536));
        assert!(!potzwei(6000, 4096, 65536));
        assert!(!potzwei(2048, 4096, 65536));
    }
}
