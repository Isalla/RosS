//! Die Chunk-Karte: logische Adressen des Dateisystems sind die Sprache der
//! Baeume, physikalische Sektoren die des Geraets. Ohne diese Karte fuehrt
//! kein Weg durchs Bild.
//!
//! Der Bootstrap folgt dem Kernel: zuerst das Sys-Chunk-Array im Superblock
//! (es enthaelt die SYSTEM-Chunks und damit den Weg zum Chunk-Baum), dann
//! der Chunk-Baum selbst als Massstab. Beide Quellen werden mit denselben
//! harten Toren gelesen: nur SINGLE (null Profil-Bits), genau ein Stripe,
//! dieses Geraet, Pruefsumme vor jedem Feldwort.

use crate::tree::{Leser, Schluessel};
use crate::*;
use alloc::vec::Vec;
use rossblk::BlockDevice;

/// Ein Chunk: der Abschnitt [start, start+laenge) der logischen Adresse
/// wohnt, stripe-eindeutig, bei `phys`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Chunk {
    pub(crate) start: u64,
    pub(crate) laenge: u64,
    pub(crate) phys: u64,
    /// Die Typ-Bits (Funktion DATA/SYSTEM/METADATA; Profil muss NULL sein).
    pub(crate) typ: u64,
}

/// Logische Adresse [log, log+len) -> physikalischer Byte-Offset. None, wenn
/// sie in keinem Chunk liegt oder ueber Chunk-Grenzen reicht.
pub(crate) fn phys(karten: &[Chunk], log: u64, laenge: u64) -> Option<u64> {
    if laenge == 0 {
        return None;
    }
    let ende = log.checked_add(laenge)?;
    // lineare Suche: Karten sind kurz (System-Images: handvoll Chunks)
    for k in karten {
        if log >= k.start && ende <= k.start.checked_add(k.laenge)? {
            let abstand = log - k.start;
            return k.phys.checked_add(abstand);
        }
    }
    None
}

/// Ladet einen einzelnen Chunk aus einer Eintragsscheibe (Sys-Array wie
/// Chunk-Baum nutzen denselben btrfs_chunk-Rahmen).
fn parsing_chunk(start: u64, scheibe: &[u8]) -> Ergebnis<Chunk> {
    let laenge = le64(scheibe, CHUNK_LAENGE).ok_or(BtrfsError::BaumDefekt)?;
    let typ = le64(scheibe, CHUNK_TYP).ok_or(BtrfsError::BaumDefekt)?;
    let anzahl = le16(scheibe, CHUNK_STRIPE_ANZAHL).ok_or(BtrfsError::BaumDefekt)?;
    // Tore: jedes Profil-Bit (RAID0..RAID1C4, DUP, REMAPPED) muss draussen
    // bleiben; uebrig darf nur die Funktion (DATA/SYSTEM/METADATA) sein.
    if typ & !BLOCKGRP_FUNKTION != 0 {
        return Err(BtrfsError::Profil(typ));
    }
    if typ == 0 {
        return Err(BtrfsError::Profil(typ));
    }
    if laenge == 0 || anzahl != 1 {
        return Err(BtrfsError::Profil(typ));
    }
    // Der eine Stripe: fest eingeplant in der Groessenordnung des Eintrags.
    let streifen_stelle = CHUNK_STREIFEN_AB;
    let ende = streifen_stelle
        .checked_add(STREIFEN_GROESSE)
        .ok_or(BtrfsError::BaumDefekt)?;
    if scheibe.len() != ende {
        // Eintrag exakt: Kopf + ein Stripe. Fremde Laengen sind Muell.
        return Err(BtrfsError::BaumDefekt);
    }
    let devid = le64(scheibe, streifen_stelle + STREIFEN_DEVID).ok_or(BtrfsError::BaumDefekt)?;
    if devid != 1 {
        return Err(BtrfsError::MehrGeraete);
    }
    let offset = le64(scheibe, streifen_stelle + STREIFEN_OFFSET).ok_or(BtrfsError::BaumDefekt)?;
    offset.checked_add(laenge).ok_or(BtrfsError::BaumDefekt)?;
    Ok(Chunk {
        start,
        laenge,
        phys: offset,
        typ,
    })
}

/// Die Seed-Karten aus dem Superblock-Sys-Array (Schluessel + Chunk je
/// Eintrag, hintereinander, Groesse am Superblock geprueft).
pub(crate) fn sys_karten(sys: &[u8], groesse: usize) -> Ergebnis<Vec<Chunk>> {
    let daten = sys.get(..groesse).ok_or(BtrfsError::KeinBtrfs)?;
    let mut karten = Vec::new();
    let mut stelle = 0usize;
    while stelle < daten.len() {
        let schluessel = Schluessel::aus_scheibe(daten, stelle).ok_or(BtrfsError::KeinBtrfs)?;
        stelle = stelle
            .checked_add(SCHLUESSEL_GROESSE)
            .ok_or(BtrfsError::KeinBtrfs)?;
        if schluessel.typ != T_CHUNK_ITEM {
            return Err(BtrfsError::KeinBtrfs);
        }
        // Die Eintragslaenge steht am festen Rahmen: 48 + ein Stripe.
        let brocken = daten
            .get(stelle..)
            .ok_or(BtrfsError::KeinBtrfs)?
            .get(..CHUNK_STREIFEN_AB + STREIFEN_GROESSE)
            .ok_or(BtrfsError::KeinBtrfs)?;
        let karte = parsing_chunk(schluessel.offset, brocken)?;
        karten.push(karte);
        stelle = stelle
            .checked_add(brocken.len())
            .ok_or(BtrfsError::KeinBtrfs)?;
    }
    ordne_und_pruefe(karten)
}

/// Laedt den Chunk-Baum vollstaendig und prueft jede Karte.
pub(crate) fn baum_karten<D: BlockDevice>(
    leser: &mut Leser<'_, D>,
    wurzel_log: u64,
    wurzel_ebene: u8,
) -> Ergebnis<Vec<Chunk>> {
    let mut karten = Vec::new();
    leser.vollzug(
        wurzel_log,
        wurzel_ebene,
        OBJ_CHUNK_BAUM,
        |schluessel, scheibe| {
            if schluessel.objectid != OBJ_CHUNK_BAUM || schluessel.typ != T_CHUNK_ITEM {
                return Err(BtrfsError::BaumDefekt);
            }
            karten.push(parsing_chunk(schluessel.offset, scheibe)?);
            Ok(())
        },
    )?;
    ordne_und_pruefe(karten)
}

/// Sortiert nach Startadresse und verbietet Ueberschneidungen — zwei Chunks
/// auf demselben Grund kann es ehrlich nicht geben.
fn ordne_und_pruefe(mut karten: Vec<Chunk>) -> Ergebnis<Vec<Chunk>> {
    karten.sort_by_key(|k| k.start);
    for fenster in karten.windows(2) {
        let a = &fenster[0];
        let b = &fenster[1];
        let ende = a
            .start
            .checked_add(a.laenge)
            .ok_or(BtrfsError::BaumDefekt)?;
        if b.start < ende {
            return Err(BtrfsError::Profil(a.typ | b.typ));
        }
    }
    if karten.is_empty() {
        return Err(BtrfsError::KeineKarte);
    }
    Ok(karten)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brocken(laenge: u64, typ: u64, anzahl: u16, devid: u64, offset: u64) -> Vec<u8> {
        let mut s = vec![0u8; CHUNK_STREIFEN_AB + STREIFEN_GROESSE];
        s[CHUNK_LAENGE..CHUNK_LAENGE + 8].copy_from_slice(&laenge.to_le_bytes());
        s[CHUNK_TYP..CHUNK_TYP + 8].copy_from_slice(&typ.to_le_bytes());
        s[CHUNK_STRIPE_ANZAHL..CHUNK_STRIPE_ANZAHL + 2].copy_from_slice(&anzahl.to_le_bytes());
        s[CHUNK_STREIFEN_AB..CHUNK_STREIFEN_AB + 8].copy_from_slice(&devid.to_le_bytes());
        s[CHUNK_STREIFEN_AB + 8..CHUNK_STREIFEN_AB + 16].copy_from_slice(&offset.to_le_bytes());
        s
    }

    #[test]
    fn single_chunk_wird_angenommen_und_profil_abgewiesen() {
        let ok = parsing_chunk(1 << 20, &brocken(1 << 20, 3, 1, 1, 1 << 20)).expect("SINGLE");
        assert_eq!((ok.start, ok.laenge, ok.phys), (1 << 20, 1 << 20, 1 << 20));
        // RAID1 (bit 4) im Profil -> Tor.
        assert_eq!(
            parsing_chunk(0, &brocken(4096, 2 | 16, 1, 1, 0)),
            Err(BtrfsError::Profil(18))
        );
        // DUP (bit 5) -> Tor.
        assert!(parsing_chunk(0, &brocken(4096, 2 | 32, 1, 1, 0)).is_err());
        // Zwei Streifen -> Tor.
        assert!(parsing_chunk(0, &brocken(4096, 3, 2, 1, 0)).is_err());
        // Fremd-Geraet -> Tor.
        assert!(parsing_chunk(0, &brocken(4096, 3, 1, 2, 0)).is_err());
        // Funktion null -> Tor.
        assert!(parsing_chunk(0, &brocken(4096, 0, 1, 1, 0)).is_err());
        // Laenge null -> Tor.
        assert!(parsing_chunk(0, &brocken(0, 3, 1, 1, 0)).is_err());
    }

    #[test]
    fn karte_rechnet_grenzen_exakt() {
        let karten = vec![
            Chunk {
                start: 1 << 20,
                laenge: 1 << 20,
                phys: 1 << 20,
                typ: 3,
            },
            Chunk {
                start: 2 << 20,
                laenge: 1 << 20,
                phys: 9 << 20,
                typ: 1,
            },
        ];
        assert_eq!(phys(&karten, 1 << 20, 4096), Some(1 << 20));
        assert_eq!(
            phys(&karten, (2 << 20) - 4096, 4096),
            Some((2 << 20) - 4096)
        );
        // Ueber die Chunkgrenze hinweg: keine Antwort, keine halbe Wahrheit.
        assert_eq!(phys(&karten, (2 << 20) - 2048, 4096), None);
        // Ueberhaupt nicht auf der Karte.
        assert_eq!(phys(&karten, 0, 512), None);
        assert_eq!(phys(&karten, 3 << 20, 512), None);
        // Leere Laenge ist kein Leserauftrag.
        assert_eq!(phys(&karten, 1 << 20, 0), None);
        // Rechenueberlauf darf nicht suchen, sondern muss scheitern.
        assert_eq!(phys(&karten, u64::MAX, 4096), None);
    }

    #[test]
    fn ueberschneidende_karten_sind_ein_abbruch() {
        let karten = vec![
            Chunk {
                start: 0,
                laenge: 2 << 20,
                phys: 0,
                typ: 3,
            },
            Chunk {
                start: 1 << 20,
                laenge: 1 << 20,
                phys: 5 << 20,
                typ: 1,
            },
        ];
        assert!(ordne_und_pruefe(karten).is_err());
        assert!(ordne_und_pruefe(Vec::new()).is_err());
    }

    #[test]
    fn sys_array_liest_ketten_und_prueft_jeden_brocken() {
        // Ein Eintrag: Schluessel (3, 228, 1MiB) + Chunk-Rahmen.
        let mut sys = Vec::new();
        sys.extend_from_slice(&OBJ_CHUNK_BAUM.to_le_bytes());
        sys.push(T_CHUNK_ITEM);
        sys.extend_from_slice(&(1u64 << 20).to_le_bytes());
        sys.extend_from_slice(&brocken(1 << 20, 3, 1, 1, 1 << 20));
        let groesse = sys.len();
        sys.resize(2048, 0);
        let karten = sys_karten(&sys, groesse).expect("eine Karte");
        assert_eq!(karten.len(), 1);
        assert_eq!(karten[0].phys, 1 << 20);
        // Abgeschnittener Schluessel oder Brocken -> KeinBtrfs, nie eine Panik.
        assert!(sys_karten(&sys[..16], 16).is_err());
        assert!(sys_karten(&sys, groesse - 1).is_err());
        assert!(sys_karten(&sys[..groesse - 1], groesse).is_err());
    }
}
