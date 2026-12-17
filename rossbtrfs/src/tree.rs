//! Der Baumleser: jeder Block aus einem Btrfs-Baum laeuft durch diese Nadel.
//!
//! Was hier geprueft wird, ehe ein einziges Feldwort benutzt wird:
//! - Pruefsumme des Blocks (LE32 an [0..4), CRC32C ueber [32..nodesize) —
//!   die Rechenregel des Kernels aus fs/btrfs/{disk-io.c,fs.c}),
//! - dass der Block angibt, genau an der logischen Adresse zu wohnen, die
//!   man fuer ihn hielt (`bytenr`),
//! - FSID-Abstammung (fsid, bei METADATA_UUID: metadata_uuid),
//! - Ebene, Eintragszahl und Eigentuemer passen in die Scheibe und zum Baum,
//! - und ein hartes Lesebudget: ein kaputter Verweiszyklus kann den Leser
//!   nicht laufen lassen, er bricht mit `BaumDefekt` ab.

use crate::chunk::{phys, Chunk};
use crate::sb::csum32_le;
use crate::*;
use alloc::vec;
use alloc::vec::Vec;
use rossblk::BlockDevice;

/// Ein Btrfs-Schluessel (objectid, typ, offset) — total sortiert wie der
/// Kernel seine Blaetter sortiert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Schluessel {
    pub objectid: u64,
    pub typ: u8,
    pub offset: u64,
}

impl Ord for Schluessel {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        (self.objectid, self.typ, self.offset).cmp(&(other.objectid, other.typ, other.offset))
    }
}

impl PartialOrd for Schluessel {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Schluessel {
    pub(crate) fn neu(objectid: u64, typ: u8, offset: u64) -> Self {
        Schluessel {
            objectid,
            typ,
            offset,
        }
    }

    /// Liest einen gepackten btrfs_disk_key aus einer Scheibe.
    pub(crate) fn aus_scheibe(block: &[u8], stelle: usize) -> Option<Schluessel> {
        Some(Schluessel {
            objectid: le64(block, stelle)?,
            typ: *block.get(stelle + 8)?,
            offset: le64(block, stelle + 9)?,
        })
    }
}

/// Ein gelesener, gepruefter Baumblock.
pub(crate) struct Block {
    daten: Vec<u8>,
    /// 0 = Blatt mit Eintraegen, sonst Knoten mit Zeigern.
    pub(crate) ebene: u8,
}

impl Block {
    pub(crate) fn eintragszahl(&self) -> usize {
        // Die Grenzen prueft der Lader; dieser Zugriff kann nicht mehr fehlen.
        le32(&self.daten, KOPF_NRITEAMS).unwrap_or(0) as usize
    }

    /// i-ter Blatt-Eintrag: Schluessel + Daten. None bei jeder Randluege.
    pub(crate) fn eintrag(&self, i: usize) -> Option<(Schluessel, &[u8])> {
        if self.ebene != 0 {
            return None;
        }
        let n = self.eintragszahl();
        if i >= n {
            return None;
        }
        let stelle = KOPF_GROESSE.checked_add(i.checked_mul(EINTRAG_GROESSE)?)?;
        let schluessel = Schluessel::aus_scheibe(&self.daten, stelle)?;
        let ab = le32(&self.daten, stelle + SCHLUESSEL_GROESSE)? as usize;
        let groesse = le32(&self.daten, stelle + SCHLUESSEL_GROESSE + 4)? as usize;
        // Datenflaeche beginnt direkt hinter der Eintragsliste.
        let start = KOPF_GROESSE.checked_add(n.checked_mul(EINTRAG_GROESSE)?)?;
        let von = start.checked_add(ab)?;
        let bis = von.checked_add(groesse)?;
        if bis > self.daten.len() {
            return None;
        }
        Some((schluessel, &self.daten[von..bis]))
    }

    /// i-ter Knoten-Zeiger: Schluessel + logische Adresse des Kindes.
    fn zeiger(&self, i: usize) -> Option<(Schluessel, u64)> {
        if self.ebene == 0 {
            return None;
        }
        let n = self.eintragszahl();
        if i >= n {
            return None;
        }
        let stelle = KOPF_GROESSE.checked_add(i.checked_mul(ZEIGER_GROESSE)?)?;
        let schluessel = Schluessel::aus_scheibe(&self.daten, stelle)?;
        let ziel = le64(&self.daten, stelle + SCHLUESSEL_GROESSE)?;
        Some((schluessel, ziel))
    }
}

/// Der eigentliche Lader haelt Geraet, Partitionsanfang, Chunk-Karte und
/// die Stammbaum-Kennungen des Bildes.
pub(crate) struct Leser<'a, D: BlockDevice> {
    dev: &'a D,
    base_lba: u64,
    karten: &'a [Chunk],
    /// Die FSID, mit der die Baeume schreiben (nach METADATA-Uuid-Zweig).
    baum_fsid: [u8; 16],
    nodesize: usize,
    /// Gelesene Baumboeke in diesem Lesevorgang — das Budget.
    budget: usize,
}

impl<'a, D: BlockDevice> Leser<'a, D> {
    pub(crate) fn neu(
        dev: &'a D,
        base_lba: u64,
        karten: &'a [Chunk],
        baum_fsid: [u8; 16],
        nodesize: u32,
    ) -> Self {
        Leser {
            dev,
            base_lba,
            karten,
            baum_fsid,
            nodesize: nodesize as usize,
            budget: 0,
        }
    }

    /// Liest und nagelt einen logischen Baum-Block fest. `eigentuemer` ist
    /// die Objekt-Id des Baums, in dem man sucht — der Kopf muss sie zeigen.
    pub(crate) fn block(&mut self, log: u64, eigentuemer: u64) -> Ergebnis<Block> {
        self.budget += 1;
        if self.budget > MAX_BAUMLESE {
            return Err(BtrfsError::BaumDefekt);
        }
        let groesse = self.nodesize;
        let physikalisch = phys(self.karten, log, groesse as u64).ok_or(BtrfsError::KeineKarte)?;
        let lba = self
            .base_lba
            .checked_add(physikalisch / LBA_GROESSE as u64)
            .ok_or(BtrfsError::KeineKarte)?;
        let mut daten = vec![0u8; groesse];
        self.dev.read_blocks(lba, &mut daten)?;

        // Kopf-Nagelproben, ehe ein Feldwort geglaubt wird.
        if le64(&daten, KOPF_BYTENR) != Some(log) {
            return Err(BtrfsError::BaumDefekt);
        }
        if le64(&daten, KOPF_EIGENTUEMER) != Some(eigentuemer) {
            return Err(BtrfsError::BaumDefekt);
        }
        if daten[KOPF_FSID..KOPF_FSID + 16] != self.baum_fsid[..] {
            return Err(BtrfsError::BaumDefekt);
        }
        let ebene = *daten.get(KOPF_EBENE).ok_or(BtrfsError::BaumDefekt)?;
        if ebene as usize >= MAX_BAUMSTUFEN {
            return Err(BtrfsError::BaumDefekt);
        }
        let n = le32(&daten, KOPF_NRITEAMS).ok_or(BtrfsError::BaumDefekt)? as usize;
        let eintritts = if ebene == 0 {
            EINTRAG_GROESSE
        } else {
            ZEIGER_GROESSE
        };
        // Liste muss in den Block passen — multiplikativ, ohne Vertrauen.
        // (Wo die Daten eines Blatts liegen und wie lang sie sein wollen,
        // prueft eintrag() an jedem Eintrag einzeln und exakt.)
        let liste = n
            .checked_mul(eintritts)
            .and_then(|x| KOPF_GROESSE.checked_add(x))
            .ok_or(BtrfsError::BaumDefekt)?;
        if liste > groesse {
            return Err(BtrfsError::BaumDefekt);
        }
        // Pruefsumme zuletzt: sie beglaubigt alles andere.
        let gesichert = le32(&daten, 0).ok_or(BtrfsError::Pruefsumme)?;
        if csum32_le(&daten[KOPF_CSUM_FELD..]) != gesichert {
            return Err(BtrfsError::Pruefsumme);
        }
        Ok(Block { daten, ebene })
    }

    /// Besuch alle Blaetter des Baums in Schluesselsortierung, ruft
    /// `besuch(schluessel, daten)` fuer jeden Eintrag. Bricht bei Fehler ab.
    pub(crate) fn vollzug<F>(
        &mut self,
        wurzel_log: u64,
        wurzel_ebene: u8,
        eigentuemer: u64,
        mut besuch: F,
    ) -> Ergebnis<()>
    where
        F: FnMut(Schluessel, &[u8]) -> Ergebnis<()>,
    {
        // Iterativ mit eigenem Stapel — kein Rekursiv, das ein kaputter
        // Baum in die Tiefe treiben koennte.
        let mut stapel = vec![(wurzel_log, wurzel_ebene)];
        while let Some((log, ebene)) = stapel.pop() {
            let block = self.block(log, eigentuemer)?;
            if block.ebene != ebene {
                return Err(BtrfsError::BaumDefekt);
            }
            let n = block.eintragszahl();
            if block.ebene == 0 {
                for i in 0..n {
                    let (schluessel, daten) = block.eintrag(i).ok_or(BtrfsError::BaumDefekt)?;
                    besuch(schluessel, daten)?;
                }
            } else {
                // Ruewaerts stapeln, damit das linke Kind zuerst kommt.
                // Der Stapel selbst ist begrenzt: ein Knoten mit erdichteten
                // Massen kann den Leser nicht zudecken.
                if stapel.len().saturating_add(n) > MAX_BAUMLESE {
                    return Err(BtrfsError::BaumDefekt);
                }
                for i in (0..n).rev() {
                    let (_, kind) = block.zeiger(i).ok_or(BtrfsError::BaumDefekt)?;
                    stapel.push((kind, ebene - 1));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schluessel_ordnen_wie_der_kernel() {
        let a = Schluessel::neu(5, 1, 0);
        let b = Schluessel::neu(5, 84, u64::MAX);
        let c = Schluessel::neu(6, 0, 0);
        assert!(a < b && b < c);
        // Innerhalb derselben objectid entscheidet erst der Typ.
        assert!(Schluessel::neu(5, 12, u64::MAX) < Schluessel::neu(5, 84, 0));
    }

    #[test]
    fn scheibenleser_der_schluessel_prueft_jede_stelle() {
        let mut block = [0u8; 17];
        block[0..8].copy_from_slice(&7u64.to_le_bytes());
        block[8] = 132;
        block[9..17].copy_from_slice(&3u64.to_le_bytes());
        assert_eq!(
            Schluessel::aus_scheibe(&block, 0),
            Some(Schluessel::neu(7, 132, 3))
        );
        // Eine zu kurze Scheibe ist kein Schluessel, sondern None.
        assert_eq!(Schluessel::aus_scheibe(&block[..16], 0), None);
        assert_eq!(Schluessel::aus_scheibe(&block, 1), None);
    }

    #[test]
    fn blattgrenzen_kennen_keine_gnade() {
        // Konstruiere ein Blatt-Header mit einem Eintrag, dessen Daten ueber
        // das Ende zeigen — eintrag() muss None sagen, niemals schneiden.
        let groesse = KOPF_GROESSE + EINTRAG_GROESSE + 8;
        let mut daten = vec![0u8; groesse];
        // nritems = 1, ebene = 0
        daten[KOPF_NRITEAMS..KOPF_NRITEAMS + 4].copy_from_slice(&1u32.to_le_bytes());
        let stelle = KOPF_GROESSE;
        daten[stelle + SCHLUESSEL_GROESSE..stelle + SCHLUESSEL_GROESSE + 4]
            .copy_from_slice(&0u32.to_le_bytes()); // offset 0
        daten[stelle + SCHLUESSEL_GROESSE + 4..stelle + SCHLUESSEL_GROESSE + 8]
            .copy_from_slice(&9999u32.to_le_bytes()); // size = 9999 — Luege
        let block = Block { daten, ebene: 0 };
        assert!(block.eintrag(0).is_none());
        assert!(block.eintrag(1).is_none());
    }
}
