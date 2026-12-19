//! Steuerungslehre (M6-1): was die Capability-Hälften erlauben.
//!
//! Jedes Steuerungs-MSR trägt zwei Hälften: **nieder 32 Bit** sagen, welche
//! Bits Null sein *dürfen* — eine Null in dieser Hälfte heißt: dieses
//! Steuerbit MUSS eins sein. **Ober 32 Bit** sagen, welche Bits eins sein
//! *dürfen*. Ein Wunsch, der ein verbotenes Eins will, wird abgewiesen;
//! fehlende Pflichten werden ergänzt. So entsteht aus Wunsch + Erlaubnis
//! die einzige gültige Setzung — geraten wird nichts.

use crate::faehigkeiten::MsrSatz;

/// Die zwei Hälften eines Steuerungs-MSRs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SteuerZiel {
    /// Pflicht-Einsen: Bits, die nicht nullbar sind (`!untere Hälfte`).
    pub pflicht1: u32,
    /// Erlaubte Einsen: Bits aus der oberen Hälfte.
    pub darf1: u32,
}

/// Grund eines Absturzes an der Erlaubnis.
#[derive(Debug, PartialEq, Eq)]
pub enum SteuerGrund {
    /// Gewünscht, aber nicht erlaubt — die genannten Bits.
    Verboten(u32),
}

impl SteuerZiel {
    /// Zerlegele ein Capability-MSR in Pflicht und Erlaubnis.
    pub fn zerlege(msr: u64) -> SteuerZiel {
        SteuerZiel {
            pflicht1: !(msr as u32),
            darf1: (msr >> 32) as u32,
        }
    }

    /// Der gültige Wert aus einem Wunsch: Pflicht-Einsen werden gesetzt,
    /// verbotene Einsen weisen den Wunsch ab.
    pub fn setze(&self, wunsch: u32) -> Result<u32, SteuerGrund> {
        let verbot = wunsch & !self.darf1;
        if verbot != 0 {
            return Err(SteuerGrund::Verboten(verbot));
        }
        Ok(wunsch | self.pflicht1)
    }
}

/// Die fünf gesetzten Steuerfelder des Gast-Betriebs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SteuerSaetze {
    pub nadel: u32,
    pub trieb: u32,
    pub trieb_zweitens: u32,
    pub ause: u32,
    pub ein: u32,
}

/// Bits aus dem Sourcespiegel (`vmx.h`).
mod muster {
    /// Secondary-Controls aktivieren (primary, Bit 26).
    pub const TRIEB_ZWEIT_AKTIV: u32 = 1 << 26;
    /// HLT als Exit (primary, Bit 7) — der Gast darf den Wirt nie einfrieren.
    pub const TRIEB_HLT: u32 = 1 << 7;
    /// EPT (secondary, Bit 0).
    pub const ZWEIT_EPT: u32 = 1 << 0;
    /// VM-exit: host address-space size (64-Bit-Wirt).
    pub const AUSE_GAST_GROESSE: u32 = 1 << 9;
    /// VM-exit: IA32_PAT und IA32_EFER laden (Bits 19/21).
    pub const AUSE_PAT_LADEN: u32 = 1 << 19;
    pub const AUSE_EFER_LADEN: u32 = 1 << 21;
    /// VM-entry: IA-32e (64-Bit-Gast).
    pub const EIN_IA32E: u32 = 1 << 9;
    /// VMX-Preemption-Timer (pin-based, Bit 5) — holt einen drehenden
    /// Gast zurueck, wenn er den Postkasten nicht mehr fuerchtet.
    pub const NADEL_PREEMPT: u32 = 1 << 5;
}

impl SteuerSaetze {
    /// Die Ross-Demo-Gast-Setzung: EPT trägt den Gast-Speicher, HLT und
    /// Preemption holen den Gast zurück, Ein- und Ausgang sind 64 Bit.
    /// Ist HLT-Exit nicht erlaubt (seltene Verschachtelung), fällt der
    /// Wunsch ehrlich ohne ihn aus — alles andere bleibt Pflicht.
    pub fn demo(m: &MsrSatz) -> Result<SteuerSaetze, SteuerGrund> {
        let (nadel_msr, trieb_msr, ause_msr, ein_msr) = if super::faehigkeiten::echte_form(m) {
            (m.echt_nadel, m.echt_trieb, m.echt_ause, m.echt_ein)
        } else {
            (m.anker_nadel, m.anker_trieb, m.anker_ause, m.anker_ein)
        };
        let nadel_ziel = SteuerZiel::zerlege(nadel_msr);
        let nadel = match nadel_ziel.setze(muster::NADEL_PREEMPT) {
            Ok(v) => v,
            Err(SteuerGrund::Verboten(verbot)) if verbot & muster::NADEL_PREEMPT != 0 => {
                nadel_ziel.setze(0)?
            }
            Err(f) => return Err(f),
        };

        let trieb_ziel = SteuerZiel::zerlege(trieb_msr);
        let trieb_zweitens = SteuerZiel::zerlege(m.trieb_zweitens).setze(muster::ZWEIT_EPT)?;
        let wunsch = muster::TRIEB_ZWEIT_AKTIV | muster::TRIEB_HLT;
        let trieb = match trieb_ziel.setze(wunsch) {
            Ok(v) => v,
            Err(SteuerGrund::Verboten(verbot)) if verbot & muster::TRIEB_HLT != 0 => {
                trieb_ziel.setze(muster::TRIEB_ZWEIT_AKTIV)?
            }
            Err(f) => return Err(f),
        };

        let ause = SteuerZiel::zerlege(ause_msr)
            .setze(muster::AUSE_GAST_GROESSE | muster::AUSE_PAT_LADEN | muster::AUSE_EFER_LADEN)?;
        let ein = SteuerZiel::zerlege(ein_msr).setze(muster::EIN_IA32E)?;
        Ok(SteuerSaetze {
            nadel,
            trieb,
            trieb_zweitens,
            ause,
            ein,
        })
    }
}
