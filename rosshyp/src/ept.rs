//! Extended Page Tables (M6-1): die Gast-Speicher-Landkarte.
//!
//! Ross mappt den Gast-Speicher **identisch** (Gast-Physik = Wirt-Physik)
//! in Stufen von 2 MiB — groß genug für den Beweispfad, klein genug für
//! ehrliche Grenzen. RAM-Seiten tragen WB und Recht(e); die Fenster für
//! Postkasten und Bildstreifen tragen UC **ohne** Ausführung — der Gast
//! malt in Speicher, er springt nicht hinein.
//!
//! Die Tafel liegt als flaches Bild vor (PML4, dann je genutztem 1-GiB-
//! Rahmen eine PDPT- und eine PD-Seite), damit der Kernel sie auf einen
//! Schwung in seitengereine Blätter schreiben kann und der Host jede
//! Stufe nachprüfen kann.

extern crate alloc;
use alloc::vec;
use alloc::vec::Vec;

/// Größe einer Tafelseite.
pub const SEITE: usize = 4096;
/// 2 MiB — die Stufe der Identität.
pub const STUFE: u64 = 2 * 1024 * 1024;

/// Eintrags-Bits (Sourcespiegel `vmx.h`/SDM Vol 3C).
pub mod eintrag {
    pub const LESEN: u64 = 1;
    pub const SCHREIBEN: u64 = 2;
    pub const AUSFUEHREN: u64 = 4;
    /// Speicher-Typ-Bits (5:3): Write Back.
    pub const WB: u64 = 6 << 3;
    /// Ignore-PAT (Bit 6) — bei UC Pflicht.
    pub const IPAT: u64 = 1 << 6;
    /// Riesige Seite (Bit 7) — nur in der PD-Stufe.
    pub const RIESEN: u64 = 1 << 7;
    pub const RWX: u64 = 7;
}

/// Ein UC-Fenster (2 MiB) ohne Ausführung: Postkasten, Bildstreifen.
pub const FENSTER: u64 = eintrag::LESEN | eintrag::SCHREIBEN | eintrag::IPAT | eintrag::RIESEN;
/// RAM: WB, lesend, schreibend, ausführend.
pub const RAM: u64 = eintrag::WB | eintrag::RWX | eintrag::RIESEN;

#[derive(Debug, PartialEq, Eq)]
pub enum EptGrund {
    /// Basis nicht seitengerein.
    BasisFalsch,
    /// Die RAM-Obergrenze ist Null oder liegt nicht auf einer 2-MiB-Stufe.
    RamStufeFalsch,
    /// Ein Fenster liegt nicht auf einer Stufe.
    FensterFalsch,
    /// Fenster und RAM überlappen — zweierlei Recht auf einer Seite.
    Ueberlappung,
    /// Die Tafel würde den Rahmen sprengen (Deckel: 512 GiB, 1024 Seiten).
    ZuViel,
    /// Gast-Physik oder Basis überragen den 48-Bit-Rahmen.
    PhysikRahmen,
}

/// Die gebaute Tafel: flaches Bild aus `seitenanzahl` Seiten zu je 512
/// Einträgen; Seite 0 ist die PML4.
#[derive(Debug, Clone)]
pub struct Ept {
    pub bild: Vec<u64>,
    pub seitenanzahl: usize,
}

/// Zahl der 1-GiB-Rahmen, die bis `bis` (ausschließlich) gebraucht werden.
fn rahmen_bis(bis: u64) -> usize {
    ((bis + (1u64 << 30) - 1) >> 30) as usize
}

impl Ept {
    /// Baue die Identitäts-Tafel für RAM `[0, ram_bis)` plus UC-Fenster
    /// (je 2 MiB, ab seitenrein). `basis` ist die künftige physische Lage
    /// der Bildseiten (seitengerein).
    pub fn baue(basis: u64, ram_bis: u64, fenster: &[u64]) -> Result<Ept, EptGrund> {
        if !basis.is_multiple_of(SEITE as u64) {
            return Err(EptGrund::BasisFalsch);
        }
        if ram_bis == 0 || !ram_bis.is_multiple_of(STUFE) {
            return Err(EptGrund::RamStufeFalsch);
        }
        if ram_bis > 1u64 << 48 || basis >= 1u64 << 48 {
            return Err(EptGrund::PhysikRahmen);
        }

        let ram_rahmen = rahmen_bis(ram_bis);
        let mut rahmen_anzahl = ram_rahmen;
        for &ab in fenster {
            if !ab.is_multiple_of(STUFE) {
                return Err(EptGrund::FensterFalsch);
            }
            if ab == 0 || ab < ram_bis {
                return Err(EptGrund::Ueberlappung);
            }
            if ab >= 1u64 << 48 {
                return Err(EptGrund::PhysikRahmen);
            }
            rahmen_anzahl = rahmen_anzahl.max((ab >> 30) as usize + 1);
        }
        if rahmen_anzahl > 512 {
            return Err(EptGrund::ZuViel);
        }
        // PML4 + je Rahmen eine PDPT- und eine PD-Seite.
        let seiten = 1 + 2 * rahmen_anzahl;
        if seiten > 1024 {
            return Err(EptGrund::ZuViel);
        }

        let mut bild = vec![0u64; seiten * 512];
        let pdpt_seite = |r: usize| basis + (1 + r) as u64 * SEITE as u64;
        let pd_seite = |r: usize| basis + (1 + rahmen_anzahl + r) as u64 * SEITE as u64;

        // PML4: jeder Rahmen zeigt auf seine PDPT.
        for (r, slot) in bild[..rahmen_anzahl].iter_mut().enumerate() {
            *slot = pdpt_seite(r) | eintrag::RWX;
        }
        // PDPT: je Rahmen eine PD (512 × 2 MiB = ein voller GiB-Schritt).
        for r in 0..rahmen_anzahl {
            bild[(1 + r) * 512] = pd_seite(r) | eintrag::RWX;
        }
        // PD: RAM-Stufen lückenlos, Fenster als UC.
        let stufen = ram_bis / STUFE;
        for stufe in 0..stufen {
            lege(bild.as_mut_slice(), rahmen_anzahl, stufe * STUFE, RAM);
        }
        for &ab in fenster {
            lege(bild.as_mut_slice(), rahmen_anzahl, ab, FENSTER);
        }
        Ok(Ept {
            bild,
            seitenanzahl: seiten,
        })
    }

    /// Der EPT-Pointer fürs VMCS: PML4-Basis | WB (Bits 2:0 = 6) |
    /// Page-Walk 4 (Bits 5:3 = 3) — zusammen `basis | 0x1E`. Er ist eine
    /// reine Zahl; `self` braucht er nicht, aber die Form hält den Kern.
    pub fn zeiger(basis: u64) -> u64 {
        basis | 0x1E
    }

    /// Rücklesepfad: der PD-Eintrag für eine gast-physische Adresse
    /// (`None`, wenn die Stelle außerhalb der Tafel oder ungenutzt ist).
    pub fn stufe_fuer(&self, phys: u64) -> Option<u64> {
        let rahmen_anzahl = (self.seitenanzahl - 1) / 2;
        let r = (phys >> 30) as usize;
        if r >= rahmen_anzahl {
            return None;
        }
        let eintrag = self.pd_eintrag(phys);
        if eintrag == 0 {
            None
        } else {
            Some(eintrag)
        }
    }

    /// Der rohe PD-Eintrag (0 = ungenutzt).
    fn pd_eintrag(&self, phys: u64) -> u64 {
        let rahmen_anzahl = (self.seitenanzahl - 1) / 2;
        let r = (phys >> 30) as usize;
        let slot = ((phys >> 21) & 511) as usize;
        self.bild[(1 + rahmen_anzahl + r) * 512 + slot]
    }
}

/// Schreibe einen PD-Eintrag für eine Stufenadresse.
fn lege(bild: &mut [u64], rahmen_anzahl: usize, phys: u64, flags: u64) {
    let r = (phys >> 30) as usize;
    let slot = ((phys >> 21) & 511) as usize;
    bild[(1 + rahmen_anzahl + r) * 512 + slot] = phys | flags;
}
