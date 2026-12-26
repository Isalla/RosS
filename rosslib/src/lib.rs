//! Ross-Kernlogik, unabhaengig von Ziel-Platform und Treibern (M0/M1).
//! Baut und testet auf dem HOST-Target ohne Fremd-Crates oder Toolchain-Eingriff.
//! Siehe docs/00-zielbild-de.md §5 (Schutzklassen), §8 (A/B).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

/// SHA-2-Familie (M13-1, S-1): `sha256`/`sha512`, handimplementiert, `no_std`,
/// kein `unsafe`, keine Fremd-Crates. Foundation der echten Krypto-Wurzel.
pub mod sha;
pub use sha::{sha256, sha512};

/// Ed25519 (M13-2, S-1): `keypair`/`sign`/`verify` nach RFC 8032,
/// handimplementiert, `no_std`, kein `unsafe`, keine Fremd-Crates. Baut auf
/// [`sha512`] (M13-1) als interner Hash-Funktion `H` auf.
pub mod ed25519;
pub use ed25519::{
    public_key, sign as ed25519_sign, verify as ed25519_verify, PublicKey, SecretKey, Signature,
};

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

/// Zweck einer Datei im Paket (docs/29 §2.1, M12). Beschreibt, *was* eine Datei
/// ist — **nicht**, *was sie darf* (das bleibt bei den Manifest-`capabilities`).
/// Nur `Einstieg` ist ausführbar; alles andere ist Daten. Der deklarierte Zweck
/// **ersetzt das Raten nach Endung** und erbt so die §17-Lehre (nie der Endung
/// vertrauen). Die Kleinschreibungs-Kennungen sind die Manifest-Syntax.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Dateizweck {
    /// Die startbare Datei (die `.rex`). Die einzige, die ausgeführt wird.
    Einstieg,
    /// Mitgeführter Code — wird geladen, nicht direkt gestartet.
    Bibliothek,
    /// Asset (Bild, Ton, Mesh, Textur).
    Ressource,
    /// KI-Modell-Gewichte.
    Modell,
    /// GPU-Programm (nur über die Grafik-Pipeline).
    Shader,
    /// Vorgaben des Pakets.
    Konfiguration,
    /// Locale-/Übersetzungstexte.
    Uebersetzung,
    /// Anzeigebild für Desktop/Raster.
    Icon,
    /// Rechts-/Quellennachweis.
    Lizenz,
    /// Spielstand-/Cache-Schema, Datendatei.
    Daten,
    /// Deklariert, aber ohne Sonderbehandlung.
    Sonstiges,
}

impl Dateizweck {
    /// Kanonische Kleinschreibungs-Kennung (Manifest-Wert).
    pub fn as_str(self) -> &'static str {
        match self {
            Dateizweck::Einstieg => "einstieg",
            Dateizweck::Bibliothek => "bibliothek",
            Dateizweck::Ressource => "ressource",
            Dateizweck::Modell => "modell",
            Dateizweck::Shader => "shader",
            Dateizweck::Konfiguration => "konfiguration",
            Dateizweck::Uebersetzung => "uebersetzung",
            Dateizweck::Icon => "icon",
            Dateizweck::Lizenz => "lizenz",
            Dateizweck::Daten => "daten",
            Dateizweck::Sonstiges => "sonstiges",
        }
    }
    /// Kennung -> Zweck. Streng: nur die bekannte Kleinschreibung, sonst `None`
    /// (ein unbekannter Zweck darf nie stillschweigend als harmlos gelten).
    pub fn aus_kennung(s: &str) -> Option<Dateizweck> {
        Some(match s {
            "einstieg" => Dateizweck::Einstieg,
            "bibliothek" => Dateizweck::Bibliothek,
            "ressource" => Dateizweck::Ressource,
            "modell" => Dateizweck::Modell,
            "shader" => Dateizweck::Shader,
            "konfiguration" => Dateizweck::Konfiguration,
            "uebersetzung" => Dateizweck::Uebersetzung,
            "icon" => Dateizweck::Icon,
            "lizenz" => Dateizweck::Lizenz,
            "daten" => Dateizweck::Daten,
            "sonstiges" => Dateizweck::Sonstiges,
            _ => return None,
        })
    }
    /// §17 / Grundregel: Nur der Einstieg wird ausgeführt.
    pub fn ist_ausfuehrbar(self) -> bool {
        matches!(self, Dateizweck::Einstieg)
    }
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

    #[test]
    fn dateizweck_kennung_hin_und_zurueck() {
        let alle = [
            Dateizweck::Einstieg,
            Dateizweck::Bibliothek,
            Dateizweck::Ressource,
            Dateizweck::Modell,
            Dateizweck::Shader,
            Dateizweck::Konfiguration,
            Dateizweck::Uebersetzung,
            Dateizweck::Icon,
            Dateizweck::Lizenz,
            Dateizweck::Daten,
            Dateizweck::Sonstiges,
        ];
        for z in alle {
            assert_eq!(Dateizweck::aus_kennung(z.as_str()), Some(z), "{z:?}");
        }
        // Unbekanntes (auch Gross-/Klein-Varianten) wird streng abgelehnt.
        assert_eq!(Dateizweck::aus_kennung("Einstieg"), None);
        assert_eq!(Dateizweck::aus_kennung("einstiege"), None);
        assert_eq!(Dateizweck::aus_kennung(""), None);
    }

    #[test]
    fn nur_der_einstieg_ist_ausfuehrbar() {
        assert!(Dateizweck::Einstieg.ist_ausfuehrbar());
        assert!(!Dateizweck::Bibliothek.ist_ausfuehrbar());
        assert!(!Dateizweck::Ressource.ist_ausfuehrbar());
        assert!(!Dateizweck::Sonstiges.ist_ausfuehrbar());
    }
}
