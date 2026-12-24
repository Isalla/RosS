//! Steuerungslehre (M6-1): was die Capability-Hälften erlauben.
//!
//! Jedes Steuerungs-MSR trägt zwei Hälften: **nieder 32 Bit** sind die
//! Pflichtmenge — wo dort eine Eins steht, MUSS das Steuerbit eins sein.
//! **Ober 32 Bit** sagen, welche Bits eins sein *dürfen*; wo die obere
//! Hälfte Null zeigt, muss das Steuerbit null bleiben. Ein Wunsch, der ein
//! verbotenes Eins will, wird abgewiesen; fehlende Pflichten werden
//! ergänzt. So entsteht aus Wunsch + Erlaubnis die einzige gültige Setzung
//! — geraten wird nichts. (Wortgetreu nach Linux `vmx.c`,
//! `adjust_vmx_controls`: `bit == 1 in low word ==> must be one`,
//! `bit == 0 in high word ==> must be zero`.)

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
    /// Die Hardware widerspricht sich: diese Bits sollen Pflicht-Einsen
    /// sein, stehen aber in der oberen Hälfte auf Null (dürfen nie eins
    /// sein). Für diese Steuerung gibt es keine gültige Setzung.
    Widerspruch(u32),
}

impl SteuerZiel {
    /// Zerlege ein Capability-MSR in Pflicht und Erlaubnis: die untere
    /// Hälfte trägt die Pflicht-Einsen direkt, die obere die erlaubten.
    pub fn zerlege(msr: u64) -> SteuerZiel {
        SteuerZiel {
            pflicht1: msr as u32,
            darf1: (msr >> 32) as u32,
        }
    }

    /// Der gültige Wert aus einem Wunsch: Pflicht-Einsen werden gesetzt,
    /// verbotene Einsen weisen den Wunsch ab. Prüft zuerst die Erlaubnis
    /// selbst — eine Pflicht, die die obere Hälfte verbietet, ist ein
    /// Widerspruch der Hardware und wird benannt, nicht übertüncht.
    pub fn setze(&self, wunsch: u32) -> Result<u32, SteuerGrund> {
        let widerspruch = self.pflicht1 & !self.darf1;
        if widerspruch != 0 {
            return Err(SteuerGrund::Widerspruch(widerspruch));
        }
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
    /// Secondary-Controls aktivieren (primary, Bit 31 — vmx.h:
    /// `CPU_BASED_ACTIVATE_SECONDARY_CONTROLS` = `VMCS_CONTROL_BIT(
    /// SEC_CONTROLS)` = `VMX_FEATURE_SEC_CONTROLS` = 31). Ohne dieses Bit
    /// ignoriert der Wirt die gesamte Sekundärsteuerung des Gastes: KVM
    /// verwirft EPT und `UNRESTRICTED_GUEST` stillschweigend (nested.c
    /// `nested_cpu_has2` verlangt Bit 31 zuerst) und prüft den Gast auf
    /// der Restricted-Guest-Bahn — der Anlauf endet als „ungültiger
    /// Gastzustand". Lehre aus M6-1b(3): Bit 25 (TSC-Offsetting) war ein
    /// Blindgänger, der alle Feldwerte gültig aussehen ließ.
    pub const TRIEB_ZWEIT_AKTIV: u32 = 1 << 31;
    /// HLT als Exit (primary, Bit 7) — der Gast darf den Wirt nie einfrieren.
    pub const TRIEB_HLT: u32 = 1 << 7;
    /// EPT (secondary, Bit 1 — vmx.h: `SECONDARY_EXEC_ENABLE_EPT`).
    pub const ZWEIT_EPT: u32 = 1 << 1;
    /// Unbeschränkter Gast (secondary, Bit 7 — vmx.h:
    /// `SECONDARY_EXEC_UNRESTRICTED_GUEST`): der Wirt prüft den
    /// Gast-Zustand dann nicht mehr selbst durch (`nested.c
    /// is_unrestricted_guest`), sondern verlässt sich auf die hardware-
    /// eigene Einlassprüfung. Kostet nichts und nimmt Blindschleifen aus
    /// der Gasteinlass-Prüfung — deshalb Wunsch, nie Pflicht.
    pub const ZWEIT_UG: u32 = 1 << 7;
    /// VM-exit: host address-space size (64-Bit-Wirt, Bit 9).
    pub const AUSE_WIRT_GROESSE: u32 = 1 << 9;
    /// Use I/O bitmaps (processor-based, Bit 24 — vmx.h
    /// `CPU_BASED_USE_IO_BITMAPS` = 0x0100_0000): mit zwei Null-Seiten
    /// als Bitmap A/B wird jedes `in`/`out` der Gast-CPU zum Ausstieg
    /// Grund 30 — Ross beantwortet die Ports seines Tongeräts selbst,
    /// kein Gast-Zugriff erreicht je die virtualisierte Chipgruppe
    /// (M6-3, docs/22 §M6-3).
    pub const TRIEB_IO_BITMAPS: u32 = 1 << 24;
    /// VM-exit: IA32_PAT und IA32_EFER laden (Bits 19/21).
    pub const AUSE_PAT_LADEN: u32 = 1 << 19;
    pub const AUSE_EFER_LADEN: u32 = 1 << 21;
    /// VM-entry: IA-32e (64-Bit-Gast).
    pub const EIN_IA32E: u32 = 1 << 9;
    /// VMX-Preemption-Timer (pin-based, Bit 6 — vmx.h:
    /// `PIN_BASED_VMX_PREEMPTION_TIMER`, vmxfeatures.h `0*32+6`) — holt
    /// einen drehenden Gast zurueck, wenn er den Postkasten nicht mehr
    /// fuerchtet.
    pub const NADEL_PREEMPT: u32 = 1 << 6;
}

impl SteuerSaetze {
    /// Die Ross-Demo-Gast-Setzung: EPT trägt den Gast-Speicher, die zweite
    /// Hand ist mit Bit 31 der ersten Hand scharf geschaltet, UG ist
    /// Wunsch, HLT und Preemption holen den Gast zurück, Ein- und Ausgang
    /// sind 64 Bit. Ist HLT-Exit oder UG nicht erlaubt (seltene
    /// Verschachtelung), fällt der Wunsch ehrlich ohne ihn aus — alles
    /// andere bleibt Pflicht.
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
        // Die zweite Hand zwingt Bit 31 der ersten Hand: ohne
        // `CPU_BASED_ACTIVATE_SECONDARY_CONTROLS` liest der Wirt die
        // Sekundärsteuerung gar nicht (KVMs `nested_cpu_has2` prüft Bit 31
        // zuerst) — EPT und UG wären Blindgänger.
        let zweit_ziel = SteuerZiel::zerlege(m.trieb_zweitens);
        let trieb_zweitens = match zweit_ziel.setze(muster::ZWEIT_EPT | muster::ZWEIT_UG) {
            Ok(v) => v,
            // UG ist Wunsch, keine Pflicht: fehlt es (seltene
            // Verschachtelung), trägt der Gast als beschränkter Gast
            // weiter — er ist IA-32e mit Seitenübersetzung und besteht
            // damit die Zustandsprüfung des Wirts.
            Err(SteuerGrund::Verboten(verbot)) if verbot & muster::ZWEIT_UG != 0 => {
                zweit_ziel.setze(muster::ZWEIT_EPT)?
            }
            Err(f) => return Err(f),
        };
        // M6-3b: HLT-Ausstieg und IO-Bitmap als Wünsche, bitgenau. Wo der
        // Wirt sie erlaubt (natives Blech, und auch der verschachtelte
        // Nachweis-Rechner — gemessene Erlaubnisseite 0xFFF9_FFFE von
        // 0x48E traegt beide Bits), wird jedes `in`/`out` zum Ausstieg:
        // der Kaefig ist dicht und der Herzschlag gastfreundlich. Was der
        // Wirt verweigert, darf Ross nicht erzwingen — es faellt einzeln
        // weg, nicht der ganze Wunschzettel. Der Tonblob haengt seit
        // M6-3b an keiner E/A mehr: sein Geraet wohnt auf MMIO (GPA-Loch
        // in der EPT, EPT-Verletzung Grund 48, docs/22 §M6-3) — wo die
        // Bitmap faellt, antwortet Ross still, aber der Kaefig bleibt
        // fur den Blob doch geschlossen: ohne EPT-Pfad fuehrt kein Weg
        // zum Geraet.
        const WUNSCH: u32 =
            muster::TRIEB_ZWEIT_AKTIV | muster::TRIEB_HLT | muster::TRIEB_IO_BITMAPS;
        let mut trieb_wunsch = WUNSCH;
        let trieb = loop {
            match trieb_ziel.setze(trieb_wunsch) {
                Ok(v) => break v,
                Err(SteuerGrund::Verboten(verbot)) if verbot & trieb_wunsch != 0 => {
                    trieb_wunsch &= !verbot;
                }
                Err(f) => return Err(f),
            }
        };

        let ause = SteuerZiel::zerlege(ause_msr)
            .setze(muster::AUSE_WIRT_GROESSE | muster::AUSE_PAT_LADEN | muster::AUSE_EFER_LADEN)?;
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
