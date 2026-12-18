//! Scheiben-Handwerk (M3-7): der Adapter, den `rossblk::gpt::build` nicht
//! selbst sein darf — GPT aus dem RAM-Bild auf ein echtes Geraet, und
//! Bild-Kopienbrocken mit Ruecklese-Zwang.
//!
//! `gpt::build` schreibt in ein zusammenhaengendes Bild und will die
//! Scheibenlaenge kennen (Sicherungs-GPT am Ende). Fuer Geraete bis zum
//! `BILD_BUDGET` legt dieser Adapter das Bild in den RAM, schreibt und
//! liest zurueck; darueber hinaus waere ein streamingfaehiger GPT-Schreiber
//! noetig — benannte Grenze, nicht heimliche.

use alloc::vec;
use alloc::vec::Vec;
use rossblk::gpt::{self, PartSpec};
use rossblk::{BlockDevice, Guid, LBA_BYTES};

/// Groessenkappe des RAM-Bildes fuer den GPT-Schreibweg (64 MiB).
pub const BILD_BUDGET: usize = 64 << 20;

/// Broekchengroesse fuer Kopiervorgaenge (64 KiB = 128 LBAs).
pub const BROCKEN_B: usize = 64 * 1024;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum ScheibenFehler {
    /// Geraet meldet Hardware-/Medienfehler.
    Io,
    /// Geraet schreibt nicht (Read-only-Bild, §8).
    ReadOnly,
    /// Blocklaenge nicht 512 — GPT und Kopierring rechnen in LBAs.
    Blockgroesse,
    /// Scheibe groesser als `BILD_BUDGET`: der GPT-Schreiber braucht ein
    /// streamingfaehiges Gegenstueck (Rescue, M3-8).
    ScheibeZuGross,
    /// Das geschriebene Bild kam nicht bytegleich zurueck.
    Ruecklese,
    /// Bildlaenge nicht Vielfaches der LBA (oder leer) — kein Ring rund.
    BildLaenge,
    /// Der Bauplan selbst ist ungueltig (rossblk-Grund, als Zahl).
    Plan(u8),
}

fn uebertrage(e: rossblk::BlockError) -> ScheibenFehler {
    match e {
        rossblk::BlockError::ReadOnly => ScheibenFehler::ReadOnly,
        _ => ScheibenFehler::Io,
    }
}

/// Schreib- und Lesepruefung in Brocken: jede geschriebene Scheibe wird
/// zurueckgelesen und verglichen, bevor die Naechste dran ist. Ein Geraet,
/// das Stillstand vorgaukelt, wirft hier `Ruecklese`.
pub fn kopiere(
    dev: &mut dyn BlockDevice,
    quelle: &[u8],
    first_lba: u64,
) -> Result<(), ScheibenFehler> {
    pruefung(dev)?;
    if quelle.is_empty() || !quelle.len().is_multiple_of(LBA_BYTES) {
        return Err(ScheibenFehler::BildLaenge);
    }
    let lbas = (quelle.len() / LBA_BYTES) as u64;
    if first_lba.saturating_add(lbas) > dev.block_count() {
        return Err(ScheibenFehler::Io);
    }
    let mut brocken = vec![0u8; BROCKEN_B];
    let mut von = 0usize;
    let mut ziel = first_lba;
    while von < quelle.len() {
        let n = (quelle.len() - von).min(BROCKEN_B);
        let stueck = &quelle[von..von + n];
        dev.write_blocks(ziel, stueck).map_err(uebertrage)?;
        // Ruecklesen im Arbeitspuffer: identisch, oder der Vorgang ist fehl.
        let rueck = &mut brocken[..n];
        dev.read_blocks(ziel, rueck).map_err(uebertrage)?;
        if rueck != stueck {
            return Err(ScheibenFehler::Ruecklese);
        }
        von += n;
        ziel += (n / LBA_BYTES) as u64;
    }
    Ok(())
}

/// Die fertige GPT auf die Scheibe: Bild im RAM bauen (rossblk `build`
/// prueft den Plan, bevor er ein Byte schreibt), dann ueber `kopiere`
/// auf das Geraet — Ruecklese-Garantie inklusive.
pub fn gpt_schreibe(
    dev: &mut dyn BlockDevice,
    teile: &[PartSpec<'_>],
    disk_guid: Guid,
) -> Result<(), ScheibenFehler> {
    pruefung(dev)?;
    let lbas = dev.block_count();
    let groesse = lbas
        .checked_mul(LBA_BYTES as u64)
        .and_then(|g| usize::try_from(g).ok())
        .ok_or(ScheibenFehler::ScheibeZuGross)?;
    if groesse > BILD_BUDGET {
        return Err(ScheibenFehler::ScheibeZuGross);
    }
    let mut bild: Vec<u8> = vec![0u8; groesse];
    gpt::build(&mut bild, teile, disk_guid).map_err(|e| ScheibenFehler::Plan(e as u8))?;
    // Nicht das ganze Bild blind kopieren — nur die GPT-Raender: schuetzende
    // MBR + Primaerheader + Eintragsbereich vorn, Sicherungseintraege +
    // Sicherungsheader hinten. Dazwischen liegt die Leere, die die Scheibe
    // selbst verwaltet. Bereiche so berechnet wie in rossblk `build`.
    let bereich = (teile.len() * gpt::ENTRY_BYTES).div_ceil(LBA_BYTES) as u64;
    let vorn_lbas = 2 + bereich;
    if lbas <= vorn_lbas + bereich {
        return Err(ScheibenFehler::Plan(1));
    }
    kopiere(dev, &bild[..vorn_lbas as usize * LBA_BYTES], 0)?;
    let hinten_start = lbas - 1 - bereich;
    let off = hinten_start as usize * LBA_BYTES;
    kopiere(dev, &bild[off..], hinten_start)?;
    Ok(())
}

fn pruefung(dev: &dyn BlockDevice) -> Result<(), ScheibenFehler> {
    if dev.block_size() != LBA_BYTES {
        return Err(ScheibenFehler::Blockgroesse);
    }
    Ok(())
}
