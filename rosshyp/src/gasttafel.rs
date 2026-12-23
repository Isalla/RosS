//! Gast-Seitentafel (M6-1b): die erste Landkarte, die der Gast selbst sieht.
//!
//! Wie die EPT eine Identität in 2-MiB-Stufen — aber nach dem Recht der
//! normalen Longmode-Tafeln: Eintrag = vorhanden | schreibbar | groß
//! (`0x83`), ohne Ausführungsverbot (NX = 0, der Gast darf seinen Code).
//! Der Speicher-Typ kommt aus dem Gast-PAT (Vorbelegung WB); der echte
//! Zwang setzt die EPT: was dort UC steht, bleibt UC, auch wenn die
//! Gast-Tafel WB malt. Deshalb braucht diese Tafel keine Fenster.

extern crate alloc;
use alloc::vec;
use alloc::vec::Vec;

use crate::ept::{SEITE, STUFE};

/// Blattes-Pflicht: vorhanden | schreibbar | Riesenseite.
pub const EINTRAG: u64 = 0x83;
/// Zwischenstufe: vorhanden | schreibbar.
const STUFE_EINTRAG: u64 = 0x3;

#[derive(Debug, PartialEq, Eq)]
pub enum GastGrund {
    /// Basis nicht seitengerein.
    BasisFalsch,
    /// Obergrenze nicht auf einer 2-MiB-Stufe oder Null.
    BisStufeFalsch,
    /// Zu viel gespiegelt (Deckel: 1024 Seiten — je 1-GiB-Rahmen eine
    /// PD-Seite, dazu PML4 und die PDPT-Seiten).
    ZuViel,
    /// Basis oder Obergrenze über dem 48-Bit-Rahmen.
    PhysikRahmen,
}

/// Die gebaute Tafel: flaches Bild (PML4, PDPT-Seiten je 512 GiB und eine
/// PD-Seite je GiB-Rahmen).
#[derive(Debug, Clone)]
pub struct GastTafel {
    pub bild: Vec<u64>,
    pub seitenanzahl: usize,
    /// Zahl der belegten 1-GiB-Rahmen; sie bestimmt den Rückleseweg.
    pub rahmen_anzahl: usize,
}

impl GastTafel {
    /// Identität für den Gast-Raum `[0, bis)`. `basis` = künftige
    /// physische Lage der Bildseiten (seitengerein).
    pub fn baue(basis: u64, bis: u64) -> Result<GastTafel, GastGrund> {
        if !basis.is_multiple_of(SEITE as u64) {
            return Err(GastGrund::BasisFalsch);
        }
        if bis == 0 || !bis.is_multiple_of(STUFE) {
            return Err(GastGrund::BisStufeFalsch);
        }
        if basis >= 1u64 << 48 || bis > 1u64 << 48 {
            return Err(GastGrund::PhysikRahmen);
        }
        let rahmen_anzahl = ((bis + (1u64 << 30) - 1) >> 30) as usize;
        // PML4 + eine PDPT-Seite je 512 GiB + eine PD-Seite je GiB-Rahmen.
        let pdpt_seiten = rahmen_anzahl.div_ceil(512);
        let seiten = 1 + pdpt_seiten + rahmen_anzahl;
        if seiten > 1024 {
            return Err(GastGrund::ZuViel);
        }
        let mut bild = vec![0u64; seiten * 512];
        let pdpt_seite = |p: usize| basis + (1 + p) as u64 * SEITE as u64;
        let pd_seite = |r: usize| basis + (1 + pdpt_seiten + r) as u64 * SEITE as u64;
        // PML4: ein Eintrag je 512-GiB-Bereich.
        for (p, eintrag) in bild[..pdpt_seiten].iter_mut().enumerate() {
            *eintrag = pdpt_seite(p) | STUFE_EINTRAG;
        }
        // PDPT: 512 Einträge je Seite, einer je 1-GiB-Rahmen.
        for r in 0..rahmen_anzahl {
            let p = r / 512;
            let slot = r % 512;
            bild[(1 + p) * 512 + slot] = pd_seite(r) | STUFE_EINTRAG;
        }
        for stufe in 0..(bis / STUFE) {
            let stoff = stufe * STUFE;
            let r = (stoff >> 30) as usize;
            let slot = ((stoff >> 21) & 511) as usize;
            bild[(1 + pdpt_seiten + r) * 512 + slot] = stoff | EINTRAG;
        }
        Ok(GastTafel {
            bild,
            seitenanzahl: seiten,
            rahmen_anzahl,
        })
    }

    /// Der CR3-Wert fürs VMCS: die nackte PML4-Basis (kein PCID, keine
    /// PSE-Extra-Bits).
    pub fn zeiger(basis: u64) -> u64 {
        basis
    }

    /// Rücklesepfad: der PD-Eintrag für eine gast-physikalische Adresse.
    pub fn stufe_fuer(&self, phys: u64) -> Option<u64> {
        let r = (phys >> 30) as usize;
        if r >= self.rahmen_anzahl {
            return None;
        }
        let pdpt_seiten = self.rahmen_anzahl.div_ceil(512);
        let eintrag = self.bild[(1 + pdpt_seiten + r) * 512 + ((phys >> 21) & 511) as usize];
        if eintrag == 0 {
            None
        } else {
            Some(eintrag)
        }
    }
}
