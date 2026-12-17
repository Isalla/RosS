//! Das eigentliche Mount: Superblock nageln, Karten legen, Wurzeln suchen —
//! und dann Verzeichnisse zaehlen und Dateien lesen, immer gegen die
//! Pruefsummen. Dieser Reader kennt kein Schreiben und keine Tricks:
//! was er nicht sicher versteht, weist er benannt zurueck.

use crate::chunk::{baum_karten, sys_karten, Chunk};
use crate::csum::crc32c;
use crate::sb::{Superblock, SB_LBA};
use crate::tree::{Leser, Schluessel};
use crate::*;
use alloc::vec;
use alloc::vec::Vec;
use rossblk::BlockDevice;

/// Was hinter einem Pfad liegt — nach dem Inode-Modus, nie nach dem
/// dir_item-Schmuesselkind, das die Tabelle nur fuer die Optik fuehrt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Art {
    Datei,
    Verzeichnis,
    Symlink,
    Geraet,
    Pipe,
    Socket,
    Unbekannt,
}

impl Art {
    fn aus_modus(modus: u32) -> Art {
        match modus & S_IFMT {
            S_IFDIR => Art::Verzeichnis,
            S_IFREG => Art::Datei,
            S_IFLNK => Art::Symlink,
            0x2000 | 0x6000 => Art::Geraet, // CHR | BLK
            0x1000 => Art::Pipe,
            0xC000 => Art::Socket,
            _ => Art::Unbekannt,
        }
    }
}

/// Ein Verzeichniseintrag: Name (Rohe Bytes), Ziel-Inode, Art, Groesse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Direintrag {
    pub name: Vec<u8>,
    pub ino: u64,
    pub art: Art,
    pub groesse: u64,
}

/// Die Stat-Auskunft ueber einen Pfad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Info {
    pub ino: u64,
    pub art: Art,
    pub groesse: u64,
    pub nlink: u32,
    pub modus: u32,
    pub generation: u64,
}

/// Ein gelesener, gepruefter Inode.
struct Inode {
    groesse: u64,
    nlink: u32,
    modus: u32,
    generation: u64,
}

impl Inode {
    fn art(&self) -> Art {
        Art::aus_modus(self.modus)
    }
}

/// Ein Dateidatensatz aus dem FILE_EXTENT-Baum.
#[derive(Debug, PartialEq, Eq)]
struct Extent {
    /// Erster Byte des Dateibereichs, den dieser Eintrag deckt.
    datei_ab: u64,
    /// Null fuer Luecke (Prealloc/Loch), sonst logische Disk-Adresse.
    disk_bytenr: u64,
    /// Bytes auf der Scheibe inklusive mitgebrachtem Versatz.
    disk_num_bytes: u64,
    /// Versatz innerhalb des Disk-Extents, an dem die Dateibyte-Region liegt.
    innerer_versatz: u64,
    /// Dateibytes, die dieser Eintrag traegt.
    num_bytes: u64,
    /// Inline-Reste (Typ INLINE) wohnen direkt im Eintrag.
    inline: Option<Vec<u8>>,
}

/// Das geoeffnete, read-only Bild.
pub struct Btrfs<D: BlockDevice> {
    dev: D,
    base_lba: u64,
    sb: Superblock,
    karten: Vec<Chunk>,
    fs_wurzel: (u64, u8),
    csum_wurzel: (u64, u8),
}

impl<D: BlockDevice> Btrfs<D> {
    /// Mountet das Bild bei `base_lba` (Partitionsanfang) read-only.
    ///
    /// Kette: Superblock-Kopie -> Seed-Karten aus dem Sys-Array ->
    /// Chunk-Baum als Landkarte -> Root-Baum -> Subvolume-5-Wurzel und
    /// Csum-Wurzel. Jede Stufe ist geprueft, ehe die naechste ein Feldwort
    /// glaubt.
    pub fn oeffnen(dev: D, base_lba: u64) -> Ergebnis<Btrfs<D>> {
        if dev.block_size() != LBA_GROESSE {
            // Alle Adresserechnung im Leser steht auf 512-Byte-Fueszen.
            return Err(BtrfsError::KeinBtrfs);
        }
        let superblock = Self::kopf(&dev, base_lba)?;

        // Seed-Landkarte: das Sys-Array im Superblock-Block.
        let lba = base_lba.checked_add(SB_LBA).ok_or(BtrfsError::KeinBtrfs)?;
        let mut block = vec![0u8; SUPER_INFO_GROESSE];
        dev.read_blocks(lba, &mut block)?;
        let sys_groesse = le32(&block, SB_SYS_CHUNK_SIZE).ok_or(BtrfsError::KeinBtrfs)? as usize;
        let sys = &block[SB_SYS_CHUNKS..SB_SYS_CHUNKS + SB_SYS_CHUNKS_GROESSE];
        let anker = sys_karten(sys, sys_groesse)?;

        // Der Chunk-Baum selbst ist die Landkarte; der Seed muss nur ihn
        // tragen koennen (System-Chunks wohnen per Bauvorschrift im Sys-Array).
        let karten = {
            let mut leser = Leser::neu(
                &dev,
                base_lba,
                &anker,
                superblock.baum_fsid,
                superblock.nodesize,
            );
            baum_karten(
                &mut leser,
                superblock.chunk_root_bytenr,
                superblock.chunk_root_level,
            )?
        };

        // Root-Baum: (5,132,*) hoechste Generation = unsere Subvolume-Wurzel,
        // (7,132,*) = Pruefsummen-Baum. Beides Pflicht.
        let (fs_wurzel, csum_wurzel) = {
            let mut leser = Leser::neu(
                &dev,
                base_lba,
                &karten,
                superblock.baum_fsid,
                superblock.nodesize,
            );
            let mut fs: Option<(u64, u8, u64)> = None;
            let mut csum: Option<(u64, u8)> = None;
            leser.vollzug(
                superblock.root_bytenr,
                superblock.root_level,
                1,
                |schluessel, scheibe| {
                    if schluessel.typ != T_ROOT_ITEM {
                        return Ok(());
                    }
                    if scheibe.len() < WURZELITEM_MIN {
                        return Err(BtrfsError::BaumDefekt);
                    }
                    let bytenr = le64(scheibe, WURZELITEM_BYTENR).ok_or(BtrfsError::BaumDefekt)?;
                    let ebene = *scheibe
                        .get(WURZELITEM_EBENE)
                        .ok_or(BtrfsError::BaumDefekt)?;
                    if ebene as usize >= MAX_BAUMSTUFEN {
                        return Err(BtrfsError::BaumDefekt);
                    }
                    match schluessel.objectid {
                        OBJ_FS_WURZEL => {
                            // Mehrere ROOT_ITEM je Subvolume (Generationen):
                            // der hoechste Zaehler traegt, wie im Kernel.
                            if fs.is_none_or(|(_, _, gen)| schluessel.offset > gen) {
                                fs = Some((bytenr, ebene, schluessel.offset));
                            }
                        }
                        OBJ_CSUM_BAUM => csum = Some((bytenr, ebene)),
                        _ => {}
                    }
                    Ok(())
                },
            )?;
            let fs = fs.ok_or(BtrfsError::KeinBtrfs)?;
            let csum = csum.ok_or(BtrfsError::KeinBtrfs)?;
            ((fs.0, fs.1), csum)
        };

        Ok(Btrfs {
            dev,
            base_lba,
            sb: superblock,
            karten,
            fs_wurzel,
            csum_wurzel,
        })
    }

    /// Laest und prueft die primäre Superblock-Kopie.
    fn kopf(dev: &D, base_lba: u64) -> Ergebnis<Superblock> {
        let lba = base_lba.checked_add(SB_LBA).ok_or(BtrfsError::KeinBtrfs)?;
        let mut block = vec![0u8; SUPER_INFO_GROESSE];
        dev.read_blocks(lba, &mut block)?;
        Superblock::parse(&block, SUPER_INFO_OFFSET)
    }

    /// Die ausgelegten Superblock-Felder (Etikett, Groessen, Generation).
    pub fn superblock(&self) -> &Superblock {
        &self.sb
    }

    /// Anzahl der Landkarten-Abschnitte — fuer Protokoll und Einstellungen.
    pub fn chunk_anzahl(&self) -> usize {
        self.karten.len()
    }

    /// Frischer Baumleser auf diesem Geraet (Lesebudget gilt pro Vorgang).
    fn leser(&self) -> Leser<'_, D> {
        Leser::neu(
            &self.dev,
            self.base_lba,
            &self.karten,
            self.sb.baum_fsid,
            self.sb.nodesize,
        )
    }

    /* ---------------- Inode- und Pfadwerk ---------------- */

    /// Liest den Inode-Eintrag (ino,1,0) — ein Vollauf durch den Baum,
    /// denn Blattsortierung ist ein Wunsch, keine Vergewisserung (M2-Latte,
    /// Index folgt mit M3).
    fn inode(&self, ino: u64) -> Ergebnis<Inode> {
        let wurzel = self.fs_wurzel;
        let mut fund = None;
        self.leser()
            .vollzug(wurzel.0, wurzel.1, OBJ_FS_WURZEL, |schluessel, scheibe| {
                if schluessel == Schluessel::neu(ino, T_INODE, 0) {
                    if scheibe.len() < INODE_GROESSE {
                        return Err(BtrfsError::BaumDefekt);
                    }
                    fund = Some(Inode {
                        groesse: le64(scheibe, INODE_GROESSE_FELD).ok_or(BtrfsError::BaumDefekt)?,
                        nlink: le32(scheibe, INODE_NLINK).ok_or(BtrfsError::BaumDefekt)?,
                        modus: le32(scheibe, INODE_MODUS).ok_or(BtrfsError::BaumDefekt)?,
                        generation: le64(scheibe, 0).ok_or(BtrfsError::BaumDefekt)?,
                    });
                }
                Ok(())
            })?;
        fund.ok_or(BtrfsError::PfadNichtGefunden)
    }

    /// Sucht in einem Verzeichnis den DIR_INDEX-Eintrag mit exakt `name`
    /// und liefert die Ziel-Inode.
    fn kind(&self, verzeichnis: u64, name: &[u8]) -> Ergebnis<u64> {
        let wurzel = self.fs_wurzel;
        let mut fund = None;
        self.leser()
            .vollzug(wurzel.0, wurzel.1, OBJ_FS_WURZEL, |schluessel, scheibe| {
                if schluessel.objectid != verzeichnis || schluessel.typ != T_DIR_INDEX {
                    return Ok(());
                }
                if let Some((hat, ino)) = dir_item_les(scheibe) {
                    if hat == name {
                        fund = Some(ino);
                    }
                }
                Ok(())
            })?;
        fund.ok_or(BtrfsError::PfadNichtGefunden)
    }

    /// Elterneiode eines Verzeichnisses ueber den INODE_REF-Schluessel
    /// (kind,12,elternteil). Die Wurzel (256) hat kein Eltern-Ref.
    fn elter(&self, ino: u64) -> Option<u64> {
        let wurzel = self.fs_wurzel;
        let mut fund = None;
        let fuend =
            self.leser()
                .vollzug(wurzel.0, wurzel.1, OBJ_FS_WURZEL, |schluessel, _scheibe| {
                    if schluessel.objectid == ino && schluessel.typ == T_INODE_REF {
                        fund = Some(schluessel.offset);
                    }
                    Ok(())
                });
        fuend.ok()?;
        fund
    }

    /// Loest einen Pfad (relativ zur Subvolume-Wurzel, fuehrender Slash
    /// erlaubt und bedeutungslos) zur Inode auf. Alle Zwischenstufen
    /// muessen Verzeichnisse sein; die letzte darf alles sein — die
    /// Aufrufer pruefen ihre Art selbst.
    fn aufloesen(&self, pfad: &str) -> Ergebnis<u64> {
        // Die Wurzel selbst muss ein Verzeichnis sein — kein kaputtes
        // Bild ueberlebt diese Pruefung.
        if self.inode(INO_WURZEL)?.art() != Art::Verzeichnis {
            return Err(BtrfsError::KeinVerzeichnis);
        }
        let teile: Vec<&str> = pfad
            .split('/')
            .filter(|teil| !teil.is_empty() && *teil != ".")
            .collect();
        let letzte = teile.len().saturating_sub(1);
        let mut ino = INO_WURZEL;
        for (nr, teil) in teile.iter().enumerate() {
            if *teil == ".." {
                ino = if ino == INO_WURZEL {
                    INO_WURZEL
                } else {
                    self.elter(ino).ok_or(BtrfsError::PfadNichtGefunden)?
                };
                continue;
            }
            let ziel = self.kind(ino, teil.as_bytes())?;
            if nr != letzte && self.inode(ziel)?.art() != Art::Verzeichnis {
                // Zwischenstufe, die keins ist: der Rest des Pfads existiert
                // in dieser Lesart nicht.
                return Err(BtrfsError::KeinVerzeichnis);
            }
            ino = ziel;
        }
        Ok(ino)
    }

    /* ---------------- Oeffentliche Lesezugriffe ---------------- */

    /// Verzeichnisanzeige: alle Eintragungen mit Ziel-Art und Groesse.
    /// Reihenfolge: wachsender DIR_INDEX — stabil fuer die Oberflaeche.
    pub fn liste(&self, pfad: &str) -> Ergebnis<Vec<Direintrag>> {
        let ino = self.aufloesen(pfad)?;
        if self.inode(ino)?.art() != Art::Verzeichnis {
            return Err(BtrfsError::KeinVerzeichnis);
        }
        // Erste Stufe: alle (name, ziel) dieses Verzeichnisses.
        let wurzel = self.fs_wurzel;
        let mut raw = Vec::<(u64, Vec<u8>, u64)>::new();
        self.leser()
            .vollzug(wurzel.0, wurzel.1, OBJ_FS_WURZEL, |schluessel, scheibe| {
                if schluessel.objectid != ino || schluessel.typ != T_DIR_INDEX {
                    return Ok(());
                }
                let Some((name, ziel)) = dir_item_name(scheibe) else {
                    return Err(BtrfsError::BaumDefekt);
                };
                raw.push((schluessel.offset, name, ziel));
                Ok(())
            })?;
        raw.sort_by_key(|(index, _, _)| *index);
        // Pruefschritt gegen Dopplungen: derselbe Name zweimal in einem
        // Verzeichnis ist Korruption, keine Reihenfolge.
        for fenster in raw.windows(2) {
            if fenster[0].1 == fenster[1].1 {
                return Err(BtrfsError::BaumDefekt);
            }
        }
        // Zweite Stufe: Art und Groesse aus den Inodes der Ziele.
        let mut ausgabe = Vec::with_capacity(raw.len());
        for (_, name, ziel) in raw {
            let inode = self.inode(ziel)?;
            ausgabe.push(Direintrag {
                name,
                ino: ziel,
                art: inode.art(),
                groesse: inode.groesse,
            });
        }
        Ok(ausgabe)
    }

    /// Stat-Auskunft fuer einen Pfad.
    pub fn info(&self, pfad: &str) -> Ergebnis<Info> {
        let ino = self.aufloesen(pfad)?;
        let inode = self.inode(ino)?;
        Ok(Info {
            ino,
            art: inode.art(),
            groesse: inode.groesse,
            nlink: inode.nlink,
            modus: inode.modus,
            generation: inode.generation,
        })
    }

    /// Liest die Datei unter `pfad` vollstaendig in `ziel`.
    ///
    /// Dateiluecken (Holes, geloeschte Bytes) werden zu Null gefuellt, wie
    /// es der Kernel beim Lesen auch tut. ueber `ziel.len()` hinausgehende
    /// Dateien werden mit `ZuGross` abgewiesen, ehe ein Byte gelesen ist.
    /// Die Pruefsummen der Datenbaeume (Csum-Baum) werden steckbriefscharf
    /// gegen jeden gelesenen Sektor geprueft.
    pub fn lies_datei(&self, pfad: &str, ziel: &mut [u8]) -> Ergebnis<usize> {
        let ino = self.aufloesen(pfad)?;
        let inode = self.inode(ino)?;
        if inode.art() != Art::Datei {
            // Symlinks, Pipes, Geraete: kein M2-Lesestoff.
            return Err(BtrfsError::Kodierung);
        }
        if inode.groesse as usize > ziel.len() {
            return Err(BtrfsError::ZuGross);
        }
        let laenge = inode.groesse as usize;
        ziel[..laenge].fill(0);

        let mut extens = Vec::new();
        let wurzel = self.fs_wurzel;
        self.leser()
            .vollzug(wurzel.0, wurzel.1, OBJ_FS_WURZEL, |schluessel, scheibe| {
                if schluessel.objectid != ino || schluessel.typ != T_EXTENT_DATA {
                    return Ok(());
                }
                extens.push(extent_lese(schluessel.offset, scheibe)?);
                Ok(())
            })?;
        extens.sort_by_key(|e| e.datei_ab);

        let sektoren = self.sb.sectorsize as usize;
        for fenster in extens.windows(2) {
            let a = &fenster[0];
            let ende = a
                .datei_ab
                .checked_add(a.num_bytes)
                .ok_or(BtrfsError::BaumDefekt)?;
            if fenster[1].datei_ab < ende {
                return Err(BtrfsError::BaumDefekt);
            }
        }
        for e in extens {
            let ab = e.datei_ab as usize;
            // Ein Extent, der ueber die Dateigrenze ragt, wird an der Grenze
            // beschnitten — der Rest ist Bildmuell, kein Grund fuer Panik.
            let bis = (ab as u64 + e.num_bytes).min(laenge as u64) as usize;
            let n = bis.saturating_sub(ab);
            match (&e.inline, e.disk_bytenr) {
                (Some(dat), _) => {
                    if dat.len() != e.num_bytes as usize {
                        return Err(BtrfsError::BaumDefekt);
                    }
                    ziel[ab..ab + n].copy_from_slice(&dat[..n]);
                }
                (None, 0) => { /* Loch: Nullen bleiben stehen */ }
                (None, disk) => {
                    let start = disk
                        .checked_add(e.innerer_versatz)
                        .ok_or(BtrfsError::KeineKarte)?;
                    let brocken = e.num_bytes as usize;
                    if !brocken.is_multiple_of(sektoren) {
                        return Err(BtrfsError::BaumDefekt);
                    }
                    let daten = self.scheibe(start, brocken)?;
                    for (brocken_nr, block) in daten.chunks(sektoren).enumerate() {
                        let erwartet = self.csum(start + brocken_nr as u64 * sektoren as u64)?;
                        if crc32c(block) != erwartet {
                            return Err(BtrfsError::Pruefsumme);
                        }
                    }
                    ziel[ab..ab + n].copy_from_slice(&daten[..n]);
                }
            }
        }
        Ok(laenge)
    }

    /* ---------------- Scheiben- und Pruefsummenwerk ---------------- */

    /// Liest `laenge` Bytes ab einer logischen Adresse (Vielfaches der
    /// Sektor- wie LBA-Groesse, karten-gedeckt).
    fn scheibe(&self, log: u64, laenge: usize) -> Ergebnis<Vec<u8>> {
        if laenge == 0 || !laenge.is_multiple_of(LBA_GROESSE) {
            return Err(BtrfsError::BaumDefekt);
        }
        let physikalisch =
            crate::chunk::phys(&self.karten, log, laenge as u64).ok_or(BtrfsError::KeineKarte)?;
        let lba = self
            .base_lba
            .checked_add(physikalisch / LBA_GROESSE as u64)
            .ok_or(BtrfsError::KeineKarte)?;
        let mut daten = vec![0u8; laenge];
        self.dev.read_blocks(lba, &mut daten)?;
        Ok(daten)
    }

    /// Die gespeicherte Daten-Pruefsumme (LE32) fuer den Sektor bei `log`;
    /// gesucht im Csum-Baum, steckbriefartig: der Eintrag muss den Sektor
    /// auch wirklich decken.
    fn csum(&self, log: u64) -> Ergebnis<u32> {
        let sektoren = self.sb.sectorsize as u64;
        let wurzel = self.csum_wurzel;
        let mut fund = None;
        self.leser()
            .vollzug(wurzel.0, wurzel.1, OBJ_CSUM_BAUM, |schluessel, scheibe| {
                if schluessel.typ != T_EXTENT_CSUM {
                    return Ok(());
                }
                // Ein Csum-Stein deckt (scheibe.len()/4) Sektoren ab.
                let deckung = (scheibe.len() / 4) as u64 * sektoren;
                let ende = schluessel
                    .offset
                    .checked_add(deckung)
                    .ok_or(BtrfsError::BaumDefekt)?;
                if log < schluessel.offset || log >= ende {
                    return Ok(());
                }
                let stelle = ((log - schluessel.offset) / sektoren) as usize * 4;
                fund = le32(scheibe, stelle);
                Ok(())
            })?;
        fund.ok_or(BtrfsError::Pruefsumme)
    }
}

/// (name, ziel-ino) aus einem dir_item — streng begrenzt, Name vor dem
/// Zielwort je geprueft.
fn dir_item_name(scheibe: &[u8]) -> Option<(Vec<u8>, u64)> {
    if scheibe.len() < DIRITEM_GROESSE {
        return None;
    }
    let name_laenge = le16(scheibe, DIRITEM_NAME_LAENGE)? as usize;
    let ende = DIRITEM_GROESSE.checked_add(name_laenge)?;
    if ende > scheibe.len() {
        return None;
    }
    let ziel = le64(scheibe, 0)?; // location.objectid
    Some((scheibe[DIRITEM_GROESSE..ende].to_vec(), ziel))
}

/// Name-only-Variante fuer den Vergleich.
fn dir_item_les(scheibe: &[u8]) -> Option<(&[u8], u64)> {
    if scheibe.len() < DIRITEM_GROESSE {
        return None;
    }
    let name_laenge = le16(scheibe, DIRITEM_NAME_LAENGE)? as usize;
    let ende = DIRITEM_GROESSE.checked_add(name_laenge)?;
    if ende > scheibe.len() {
        return None;
    }
    let ziel = le64(scheibe, 0)?;
    Some((&scheibe[DIRITEM_GROESSE..ende], ziel))
}

#[cfg(test)]
fn name_ok(scheibe: &[u8], name: &[u8]) -> bool {
    dir_item_les(scheibe).is_some_and(|(hat, _)| hat == name)
}

/// FILE_EXTENT-Eintrag -> unsere Extent-Struktur, mit allen Toren:
/// keine Kompression, keine Verschluesselung, saubere Laengenordnungen.
fn extent_lese(datei_ab: u64, scheibe: &[u8]) -> Ergebnis<Extent> {
    let art = *scheibe.get(EXTENT_ART).ok_or(BtrfsError::BaumDefekt)?;
    if scheibe.get(EXTENT_KOMPRESSION).copied().unwrap_or(1) != 0 {
        return Err(BtrfsError::Kodierung);
    }
    if scheibe.get(EXTENT_VERSCHLUESSELUNG).copied().unwrap_or(1) != 0 {
        return Err(BtrfsError::Kodierung);
    }
    match art {
        0 => {
            // INLINE: Daten stecken hinter dem festen Rahmen im Eintrag.
            if scheibe.len() < EXTENT_INLINE_AB {
                return Err(BtrfsError::BaumDefekt);
            }
            let dat = scheibe[EXTENT_INLINE_AB..].to_vec();
            Ok(Extent {
                datei_ab,
                disk_bytenr: 0,
                disk_num_bytes: 0,
                innerer_versatz: 0,
                num_bytes: dat.len() as u64,
                inline: Some(dat),
            })
        }
        1 | 2 => {
            // REG/PREALLOC: fester Rahmen bis EXTENT_FIX.
            if scheibe.len() < EXTENT_FIX {
                return Err(BtrfsError::BaumDefekt);
            }
            let disk_bytenr = le64(scheibe, EXTENT_DISK_BYTENR).ok_or(BtrfsError::BaumDefekt)?;
            let disk_num_bytes =
                le64(scheibe, EXTENT_DISK_NUM_BYTES).ok_or(BtrfsError::BaumDefekt)?;
            let innerer_versatz = le64(scheibe, EXTENT_OFFSET).ok_or(BtrfsError::BaumDefekt)?;
            let num_bytes = le64(scheibe, EXTENT_NUM_BYTES).ok_or(BtrfsError::BaumDefekt)?;
            if disk_bytenr != 0 {
                // Gelochte Extents (bytenr 0) haben keine Scheibenlast.
                let bedarf = innerer_versatz
                    .checked_add(num_bytes)
                    .ok_or(BtrfsError::BaumDefekt)?;
                if num_bytes == 0 || bedarf > disk_num_bytes {
                    return Err(BtrfsError::BaumDefekt);
                }
            } else if num_bytes > disk_num_bytes {
                // Loch: Dateiraum darf nicht groesser sein als die
                // vorgemerkte, noch unbeschriebene Scheibe.
                return Err(BtrfsError::BaumDefekt);
            }
            Ok(Extent {
                datei_ab,
                disk_bytenr,
                disk_num_bytes,
                innerer_versatz,
                num_bytes,
                inline: None,
            })
        }
        _ => Err(BtrfsError::Kodierung),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn art_aus_dem_modus() {
        assert_eq!(Art::aus_modus(S_IFDIR | 0o755), Art::Verzeichnis);
        assert_eq!(Art::aus_modus(S_IFREG | 0o644), Art::Datei);
        assert_eq!(Art::aus_modus(S_IFLNK | 0o777), Art::Symlink);
        assert_eq!(Art::aus_modus(0x2000 | 0o666), Art::Geraet);
        assert_eq!(Art::aus_modus(0x1000), Art::Pipe);
        assert_eq!(Art::aus_modus(0xC000), Art::Socket);
        assert_eq!(Art::aus_modus(0), Art::Unbekannt);
    }

    fn dir_brocken(name: &[u8], ziel: u64, art: u8) -> Vec<u8> {
        let mut s = vec![0u8; DIRITEM_GROESSE + name.len()];
        s[0..8].copy_from_slice(&ziel.to_le_bytes());
        s[DIRITEM_NAME_LAENGE..DIRITEM_NAME_LAENGE + 2]
            .copy_from_slice(&(name.len() as u16).to_le_bytes());
        s[29] = art; // dir_item.type (Schmuck, s. lib.rs)
        s[DIRITEM_GROESSE..].copy_from_slice(name);
        s
    }

    #[test]
    fn dir_item_grenzt_namen_exakt_ab() {
        let s = dir_brocken(b"hallo.txt", 258, 1);
        assert_eq!(dir_item_name(&s), Some((b"hallo.txt".to_vec(), 258)));
        assert!(name_ok(&s, b"hallo.txt"));
        assert!(!name_ok(&s, b"hallo.txtx"));
        // Abgeschnittener Name: die Laenge luegt ueber das Ende.
        assert!(dir_item_name(&s[..s.len() - 1]).is_none());
        // Zu kurz fuer den Kopf ueberhaupt.
        assert!(dir_item_les(&[0u8; 12]).is_none());
        // Kopf mit erdichteter Riesenlaenge.
        let mut bose = dir_brocken(b"x", 1, 1);
        bose[DIRITEM_NAME_LAENGE..DIRITEM_NAME_LAENGE + 2].copy_from_slice(&9999u16.to_le_bytes());
        assert!(dir_item_name(&bose).is_none());
    }

    #[test]
    fn extent_tore_lesen() {
        // INLINE mit Daten.
        let mut s = vec![0u8; EXTENT_INLINE_AB + 3];
        s[EXTENT_ART] = 0;
        s[EXTENT_INLINE_AB..].copy_from_slice(b"abc");
        let e = extent_lese(0, &s).expect("inline");
        assert_eq!(e.inline.as_deref(), Some(&b"abc"[..]));
        assert_eq!(e.num_bytes, 3);
        // Komprimiert -> Kodierung.
        let mut s = vec![0u8; EXTENT_FIX];
        s[EXTENT_ART] = 1;
        s[EXTENT_KOMPRESSION] = 3;
        assert_eq!(extent_lese(0, &s), Err(BtrfsError::Kodierung));
        // REG ohne Scheibenlast, aber Bedarf ueber Scheibe -> Defekt.
        let mut s = vec![0u8; EXTENT_FIX];
        s[EXTENT_ART] = 1;
        s[EXTENT_DISK_BYTENR..EXTENT_DISK_BYTENR + 8].copy_from_slice(&4096u64.to_le_bytes());
        s[EXTENT_DISK_NUM_BYTES..EXTENT_DISK_NUM_BYTES + 8].copy_from_slice(&4096u64.to_le_bytes());
        s[EXTENT_OFFSET..EXTENT_OFFSET + 8].copy_from_slice(&1u64.to_le_bytes());
        s[EXTENT_NUM_BYTES..EXTENT_NUM_BYTES + 8].copy_from_slice(&4096u64.to_le_bytes());
        assert_eq!(extent_lese(0, &s), Err(BtrfsError::BaumDefekt));
        // Unbekannte Extent-Art -> Kodierung.
        let mut s = vec![0u8; EXTENT_FIX];
        s[EXTENT_ART] = 7;
        assert_eq!(extent_lese(0, &s), Err(BtrfsError::Kodierung));
    }
}
