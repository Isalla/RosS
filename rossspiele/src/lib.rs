//! M7 — Gaming-Modul: der Spiel-Vertrag, der Katalog und das erste Spiel.
//!
//! Der Vertrag ist bewusst eine **Bibliotheksschnittstelle**, kein Socket:
//! bis V2 (docs/00 §13) gibt es keine fremden Prozesse — ein Ross-Spiel
//! ist geprüfter no_std-Kode, den der Kernel nach Manifest-Prüfung und
//! Consent aufnimmt und dessen Schleife im Bildtakt läuft (docs/24,
//! Entscheidung M7-1). Andocken heißt hier: das Spiel erzeugt PCM und
//! der Kernel schiebt es in den globalen Mischer (`rossaudio`, Cap
//! `audio`); gezeichnet wird auf eine `Flaeche` (`rossdisplay`).
//!
//! Der Katalog prüft vor dem Start mit denselben Regeln wie das
//! Modulwesen (`rossmod::manifest`): Manifest lesbar, Name `game.*`,
//! Klasse `optional`, und — weil Ton hartes Abnahnekriterium ist —
//! deklarierte Capability `audio`. Wer den Ton nicht verlangt, ist
//! kein Spiel.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod befehle;
pub mod raider;

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use rossdisplay::Flaeche;
use rosslib::Class;
use rossmod::manifest::{self, Manifest};

/// Eine Tasteneingabe, wie der Launcher sie weitergibt (§21: jeder
/// Bedienweg landet bei denselben Aktionen). Der Kernel mappt ConIn-
/// und später Controller-Tasten darauf; das Spiel kennt keine Scancodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taste {
    Links,
    Rechts,
    Schuss,
    /// Rückweg zum Desktop (Hotkey des Launchers).
    Ende,
}

/// Der Vertrag jedes Spiels. Ganzzahl-Zeiten in Millisekunden,
/// PCM mono als i16 bei 44 100 Hz — fest wie der Mischer darunter.
pub trait Spiel {
    /// Punktnotierter Name aus dem Manifest, z. B. `game.raider`.
    fn name(&self) -> &'static str;

    /// Ein Tastendruck (Random-Access, auch mitten in einem Schritt).
    fn tastendruck(&mut self, taste: Taste);

    /// Die Welt einen Bildschritt weit bewegen (`dt_ms` seit dem
    /// letzten Schritt, hart gedeckelt durch den Launcher).
    fn schritt(&mut self, dt_ms: u64);

    /// Das Spielfeld auf die Fläche malen (Fläche in Spielfeldgröße).
    fn zeichne(&self, flaeche: &mut Flaeche);

    /// Bis zu `max` PCM-Samples erzeugen — der Tonvorrat des Spiels.
    /// Der Launcher schiebt den Sack in den Mischer (Cap `audio`).
    fn ton(&mut self, max: usize) -> Vec<i16>;

    /// Solange das Spiel läuft, gehört ihm der Bildschirm.
    fn lebt(&self) -> bool;

    /// Punktestand für Protokoll und Startmenü.
    fn punkte(&self) -> u32;
}

/// Obergrenze des Bildschritts (ms): ein hängender Takt darf die Welt
/// nicht in einen Sprung werfen (Fressen von Zeit, M6-Audit-Muster).
pub const SCHRITT_KAPPE_MS: u64 = 100;

/// Der Grund, warum ein Katalog-Eintrag abgewiesen wurde.
#[derive(Debug, PartialEq, Eq)]
pub enum KatalogGrund {
    /// Das Manifest ist unlesbar (Struktur/Feld/Semantik).
    Manifest(ManifestFehler),
    /// Der Name trägt nicht das Spiel-Segment `game.`.
    KeinSpiel,
    /// Spiele gehören in die Schutzklasse `optional` (§5).
    FalscheKlasse,
    /// Kein `audio` deklariert — Spiele mit Ton sind die Pflicht.
    KeinTon,
}

/// Manifest-Fehler, ohne das Fremd-Typ-System nach außen zu reichen.
#[derive(Debug, PartialEq, Eq)]
pub enum ManifestFehler {
    Unlesbar,
    Sonstiges,
}

/// Prüft einen Manifest-Text als Spiel: Manifest-Regeln plus
/// Spiel-Pflichten (Name, Klasse, Ton-Capability).
pub fn spiel_pruefen(text: &str) -> Result<Manifest, KatalogGrund> {
    let m = manifest::parse(text).map_err(|_| KatalogGrund::Manifest(ManifestFehler::Unlesbar))?;
    if !m.name.starts_with("game.") {
        return Err(KatalogGrund::KeinSpiel);
    }
    if m.class != Class::Optional {
        return Err(KatalogGrund::FalscheKlasse);
    }
    if !m.capabilities.iter().any(|c| c == "audio") {
        return Err(KatalogGrund::KeinTon);
    }
    Ok(m)
}

/// Ein Katalog-Eintrag: Manifest-Text plus Erzeuger, der das laufende
/// Spiel baut (der seed bestimmte Instanz).
pub struct Eintrag {
    pub text: &'static str,
    pub neu: fn(u64) -> Box<dyn Spiel>,
}

/// Das erste Spiel: `game.raider` (docs/24, M7-1).
pub const RAIDER_MANIFEST: &str = concat!(
    "# Ross Spiel — Raider (M7)\n",
    "name = \"game.raider\"\n",
    "version = \"0.1.0\"\n",
    "class = \"optional\"\n",
    "abi = \"ross/1\"\n",
    "capabilities = [\"display\", \"audio\"]\n",
);

/// Erzeuger einer Spiel-Instanz aus einem Seed.
pub type Bau = fn(u64) -> Box<dyn Spiel>;

/// Das Rechtsschild des Audio-Dienstes selbst (M7-2): der Kernel
/// meldet seinen Eigenton in derselben Manifest-Sprache an wie Spiele —
/// keine Sonderrechte, dieselbe §22-Schwelle (Cap `audio`).
pub const DIENST_MANIFEST: &str = concat!(
    "# Ross Dienst — Audio-Eigenton (M7)\n",
    "name = \"dienst.klang\"\n",
    "version = \"0.1.0\"\n",
    "class = \"optional\"\n",
    "abi = \"ross/1\"\n",
    "capabilities = [\"audio\"]\n",
);

/// Das Rechtsschild des M6-Gast-Klangs, von Ross in der Manifest-
/// Sprache angemeldet (derselbe Mischer, zweiter Client — docs/02).
pub const GAST_MANIFEST: &str = concat!(
    "# Ross Gast — Klang aus dem Kaefig (M6/M7)\n",
    "name = \"gast.klang\"\n",
    "version = \"0.1.0\"\n",
    "class = \"optional\"\n",
    "abi = \"ross/1\"\n",
    "capabilities = [\"audio\"]\n",
);

/// Der Katalog: alle Spiele, die Ross mitliefert. Der Launcher stellt
/// daraus Liste und Start; ein Eintrag ohne gültiges Manifest ist ein
/// Kodefehler, keine Laufzeitentscheidung — `katalog` prüft beim Bau.
const EINTRAGE: &[Eintrag] = &[Eintrag {
    text: RAIDER_MANIFEST,
    neu: |seed| Box::new(raider::Raider::neu(seed)),
}];

pub fn katalog() -> Vec<(Manifest, Bau)> {
    EINTRAGE
        .iter()
        .map(|e| {
            let m = spiel_pruefen(e.text)
                .unwrap_or_else(|_| panic!("Katalog-Eintrag mit ungueltigem Manifest"));
            (m, e.neu)
        })
        .collect()
}

/// Startet das Spiel `name` (Manifest-prüfend) — `None` bei unbekanntem
/// Namen; `Some(Err)` nie, denn der Katalog ist bei `katalog` geprüft.
pub fn starte(name: &str, seed: u64) -> Option<Box<dyn Spiel>> {
    EINTRAGE
        .iter()
        .find(|e| spiel_pruefen(e.text).is_ok_and(|m| m.name == name))
        .map(|e| (e.neu)(seed))
}

/// Die Namen aller Spiele, sortiert wie der Katalog.
pub fn spiel_namen() -> Vec<String> {
    EINTRAGE
        .iter()
        .filter_map(|e| spiel_pruefen(e.text).ok().map(|m| m.name))
        .collect()
}

/// Der Manifest-Text eines Spiels — der Launcher holt daraus das
/// Rechtsschild für den Audio-Dienst (Cap `audio`, §22). `None` bei
/// unbekanntem Namen; nur geprüfte Spiele führen ein Manifest.
pub fn manifest_fuer(name: &str) -> Option<&'static str> {
    EINTRAGE
        .iter()
        .find(|e| spiel_pruefen(e.text).is_ok_and(|m| m.name == name))
        .map(|e| e.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raider_manifest_ist_gueltiges_spiel() {
        let m = spiel_pruefen(RAIDER_MANIFEST).expect("Manifest taugt");
        assert_eq!(m.name, "game.raider");
        assert_eq!(m.class, Class::Optional);
        assert!(m.capabilities.contains(&String::from("audio")));
    }

    #[test]
    fn spiel_ohne_ton_und_fremde_klasse_werden_abgewiesen() {
        // Kein audio — kein Spiel (hartes Kriterium).
        let ohne_ton = RAIDER_MANIFEST.replace("\"display\", \"audio\"", "\"display\"");
        assert_eq!(
            spiel_pruefen(&ohne_ton),
            Err(KatalogGrund::KeinTon),
            "Ton ist Pflicht"
        );
        // Falsche Schutzklasse.
        let core = RAIDER_MANIFEST.replace("optional", "core");
        assert_eq!(spiel_pruefen(&core), Err(KatalogGrund::FalscheKlasse));
        // Kein game.-Segment.
        let fremd = RAIDER_MANIFEST.replace("game.raider", "werk.raider");
        assert_eq!(spiel_pruefen(&fremd), Err(KatalogGrund::KeinSpiel));
        // Unlesbares Manifest.
        assert_eq!(
            spiel_pruefen("name = ").err(),
            Some(KatalogGrund::Manifest(ManifestFehler::Unlesbar))
        );
    }

    #[test]
    fn katalog_startet_nur_bekannte_spiele() {
        let namen = spiel_namen();
        assert_eq!(namen, alloc::vec![String::from("game.raider")]);
        assert!(starte("game.raider", 7).is_some());
        assert!(starte("game.fremd", 7).is_none());
    }
}
