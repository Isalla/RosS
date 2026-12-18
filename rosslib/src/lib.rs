//! Ross-Kernlogik, unabhaengig von Ziel-Platform und Treibern (M0/M1).
//! Baut und testet auf dem HOST-Target ohne Fremd-Crates oder Toolchain-Eingriff.
//! Siehe docs/00-zielbild-de.md §5 (Schutzklassen), §8 (A/B).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

/// Schutzklassen (§5). `core`/`system` sind geschuetzt, nicht deinstallierbar.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Class {
    Core,
    System,
    Standard,
    Optional,
}

/// Install-Scope (§5): systemweit (nur Admin) oder im Nutzerordner.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Scope {
    System,
    User,
}

/// Ergebnis einer Deinstall-Anfrage.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Deinstall {
    Allowed,
    AllowedWithWarning,
    RefusedProtected,
}

/// Darf ein Modul gemaess Klasse und Rueckwaerts-Abhaengigkeiten entfernt werden?
/// Fiele eine `core`/`system`-Komponente weg -> harte Sperre.
pub fn deinstallierbar(klasse: Class, haengt_dran: bool) -> Deinstall {
    match klasse {
        Class::Core | Class::System => Deinstall::RefusedProtected,
        Class::Standard if haengt_dran => Deinstall::AllowedWithWarning,
        Class::Standard | Class::Optional => Deinstall::Allowed,
    }
}

/// A/B-Boot-Slot (§8).
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Slot {
    A,
    B,
}

/// Boot-Satz mit aktivem und zuletzt-gutem Slot (Rettungsstand, §5/§8).
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Bootset {
    pub active: Slot,
    pub good: Slot,
}

impl Bootset {
    /// Rueckfall auf den guten Slot, wenn der aktive nicht bootet.
    pub fn fallback(&self) -> Slot {
        self.good
    }
    /// Der jeweils andere (inaktive) Slot — Ziel eines Hintergrund-Updates.
    pub fn inactive(&self) -> Slot {
        match self.active {
            Slot::A => Slot::B,
            Slot::B => Slot::A,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_und_core_sind_geschuetzt() {
        assert_eq!(
            deinstallierbar(Class::System, false),
            Deinstall::RefusedProtected
        );
        assert_eq!(
            deinstallierbar(Class::Core, false),
            Deinstall::RefusedProtected
        );
    }

    #[test]
    fn optionale_app_erlaubt() {
        assert_eq!(deinstallierbar(Class::Optional, false), Deinstall::Allowed);
    }

    #[test]
    fn standard_mit_abhaengigkeit_nur_warnung() {
        assert_eq!(
            deinstallierbar(Class::Standard, true),
            Deinstall::AllowedWithWarning
        );
        assert_eq!(deinstallierbar(Class::Standard, false), Deinstall::Allowed);
    }

    #[test]
    fn ab_slot_fallback_und_inactive() {
        let b = Bootset {
            active: Slot::A,
            good: Slot::B,
        };
        assert_eq!(b.fallback(), Slot::B);
        assert_eq!(b.inactive(), Slot::B);
        let a = Bootset {
            active: Slot::B,
            good: Slot::B,
        };
        assert_eq!(a.inactive(), Slot::A);
    }
}
