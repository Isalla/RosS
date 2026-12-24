//! Der Launcher-Weg (M7-3): Befehle parsen, ausführen, antworten — in
//! denselben Worten auf Konsole und Karte (§18-Parität, wie das
//! rosspaket-Vorbild). Ein `Launcher` hält das aktive Spiel; der Kernel
//! füttert ihn mit Befehlszeilen (Console, Startmenü) und taktet das
//! Spiel selbst (`schritt`, `ton`, `zeichne`) — die Laufzeit-Andockung
//! ist M7-Kernseite, die Regeln wohnen hier, host-geprüft.

use super::{spiel_namen, starte, Taste, SCHRITT_KAPPE_MS};
use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};

/// Der Spielvertrag nennt 44 100, Ross' HDA-Weg fährt 48 000 — der
/// Launcher schiebt den Sack in den Mischer, der Takt kommt von der
/// Karte; diese Zahl steht für den Protokolltext.
pub const TAKTRATE: u32 = 48_000;

/// Ein geparster Spielbefehl (§13: `spiel liste|starte|ende`).
#[derive(Debug, PartialEq, Eq)]
pub enum Befehl {
    /// `spiel liste` — Katalog aufrufen.
    Liste,
    /// `spiel starte NAME` — Manifest-prüfend starten.
    Starte(String),
    /// `spiel ende` — das aktive Spiel beenden.
    Ende,
    /// `spiel status` — Rahmen, Punkte, Laufzeit.
    Status,
    /// `spiel hilfe` oder leer — die Befehlsliste.
    Hilfe,
}

/// Parst eine Zeile im Format `spiel UNTERBEFEHL [NAME]`.
///
/// Unbekannte Unterbefehle und fehlende/überzählige Namen werden
/// abgewiesen, bevor irgendetwas startet — der Launcher rät nichts.
pub fn parse(zeile: &str) -> Option<Befehl> {
    let mut teile = zeile.split_whitespace();
    if teile.next() != Some("spiel") {
        return None;
    }
    match teile.next() {
        None | Some("hilfe") => Some(Befehl::Hilfe),
        Some("liste") if teile.next().is_none() => Some(Befehl::Liste),
        Some("ende") if teile.next().is_none() => Some(Befehl::Ende),
        Some("status") if teile.next().is_none() => Some(Befehl::Status),
        Some("starte") => match (teile.next(), teile.next()) {
            (Some(name), None) => Some(Befehl::Starte(name.to_string())),
            _ => None,
        },
        _ => None,
    }
}

/// Der Launcher: das aktive Spiel (oder keins) plus Rahmen-Zähler.
pub struct Launcher {
    aktiv: Option<Box<dyn super::Spiel>>,
    rahmen: u64,
    zeit_ms: u64,
    /// Seed für den nächsten Start (der Kernel setzt ihn aus seiner
    /// Wanduhr; der Launcher selbst würfelt nicht).
    pub seed: u64,
}

impl Default for Launcher {
    fn default() -> Self {
        Self::neu()
    }
}

impl Launcher {
    /// Ein Launcher ohne aktives Spiel.
    pub fn neu() -> Self {
        Launcher {
            aktiv: None,
            rahmen: 0,
            zeit_ms: 0,
            seed: 1,
        }
    }

    /// Das aktive Spiel, wenn eins läuft (Kernel-Takt und Karte).
    pub fn spiel(&mut self) -> Option<&mut Box<dyn super::Spiel>> {
        self.aktiv.as_mut()
    }

    /// Läuft gerade ein Spiel?
    pub fn hat_spiel(&self) -> bool {
        self.aktiv.is_some()
    }

    /// Verstrichene Launcherszeit in ms (für Protokoll und Rückweg).
    pub fn zeit_ms(&self) -> u64 {
        self.zeit_ms
    }

    /// Gezählte Rahmen (Bildzeit-Budget, docs/24: messbar).
    pub fn rahmen(&self) -> u64 {
        self.rahmen
    }

    /// Führt einen geparsten Befehl aus und antwortet in Ross-Worten.
    pub fn fuehre(&mut self, befehl: &Befehl) -> String {
        match befehl {
            Befehl::Liste => {
                let namen = spiel_namen();
                if namen.is_empty() {
                    return "spiel: keine Spiele im Katalog.".to_string();
                }
                format!("spiel: {} Spiele — {}.", namen.len(), namen.join(", "))
            }
            Befehl::Starte(name) => {
                if self.aktiv.is_some() {
                    return format!(
                        "spiel: es läuft schon {name} — erst `spiel ende`.",
                        name = self.aktiv.as_ref().map_or("", |s| s.name())
                    );
                }
                match starte(name, self.seed) {
                    Some(spiel) => {
                        let antwort =
                            format!("spiel: {name} startet — Ton über den Mischer (§22).");
                        self.aktiv = Some(spiel);
                        self.rahmen = 0;
                        self.zeit_ms = 0;
                        antwort
                    }
                    None => format!("spiel: {name} ist nicht im Katalog — `spiel liste` hilft."),
                }
            }
            Befehl::Ende => match self.aktiv.as_mut() {
                Some(spiel) => {
                    let punkte = spiel.punkte();
                    let name = spiel.name().to_string();
                    spiel.tastendruck(Taste::Ende);
                    self.aktiv = None;
                    format!("spiel: {name} endet mit {punkte} Punkten — zurück zum Desktop.")
                }
                None => "spiel: keins läuft.".to_string(),
            },
            Befehl::Status => match self.aktiv.as_ref() {
                Some(spiel) => format!(
                    "spiel: {} läuft — {} Rahmen, {} ms, {} Punkte.",
                    spiel.name(),
                    self.rahmen,
                    self.zeit_ms,
                    spiel.punkte()
                ),
                None => "spiel: keins läuft.".to_string(),
            },
            Befehl::Hilfe => "spiel: liste | starte NAME | ende | status | hilfe".to_string(),
        }
    }

    /// Führt eine Befehlszeile aus; `None` bei Zeilen, die nicht mit
    /// `spiel ` beginnen (die gehören anderen Lesewegen).
    pub fn geben(&mut self, zeile: &str) -> Option<String> {
        parse(zeile).map(|b| self.fuehre(&b))
    }

    /// Ein Bildschritt: deckelt die Zeit (kein Welt-Sprung, M6-Muster),
    /// zählt Rahmen und lässt das Spiel sterben, wenn es selbst endete.
    /// `None` wenn keins läuft oder der Schritt keinen Rahmen zählt.
    pub fn schritt(&mut self, dt_ms: u64) -> Option<u64> {
        let dt = dt_ms.min(SCHRITT_KAPPE_MS);
        let spiel = self.aktiv.as_mut()?;
        spiel.schritt(dt);
        self.zeit_ms = self.zeit_ms.saturating_add(dt);
        self.rahmen = self.rahmen.saturating_add(1);
        if !spiel.lebt() {
            let name = spiel.name().to_string();
            let punkte = spiel.punkte();
            self.aktiv = None;
            uefi_notiz(&format!("spiel: {name} ist aus — {punkte} Punkte."));
        }
        Some(self.rahmen)
    }

    /// Gibt eine Taste ans aktive Spiel weiter (true = angenommen).
    pub fn taste(&mut self, taste: Taste) -> bool {
        match self.aktiv.as_mut() {
            Some(spiel) => {
                spiel.tastendruck(taste);
                if !spiel.lebt() {
                    let name = spiel.name().to_string();
                    let punkte = spiel.punkte();
                    self.aktiv = None;
                    uefi_notiz(&format!("spiel: {name} ist aus — {punkte} Punkte."));
                }
                true
            }
            None => false,
        }
    }
}

/// Notiz-Kanal: der Kernel kann ihn nicht sehen — auf dem Host ist das
/// ein Stillhalter, die Zeile steht später im Launcher-Protokoll.
fn uefi_notiz(_text: &str) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_kennt_nur_die_eigenen_befehle() {
        assert_eq!(parse("spiel liste"), Some(Befehl::Liste));
        assert_eq!(
            parse("  spiel starte game.raider "),
            Some(Befehl::Starte("game.raider".into()))
        );
        assert_eq!(parse("spiel ende"), Some(Befehl::Ende));
        assert_eq!(parse("spiel"), Some(Befehl::Hilfe));
        assert_eq!(parse("spiel hilfe"), Some(Befehl::Hilfe));
        assert_eq!(parse("paket liste"), None);
        assert_eq!(parse("spiel starte"), None);
        assert_eq!(parse("spiel starte a b"), None);
        assert_eq!(parse("spiel flugs"), None);
        assert_eq!(parse("spiel ende extra"), None);
    }

    #[test]
    fn liste_zaehlt_den_katalog() {
        let mut l = Launcher::neu();
        let antwort = l.fuehre(&Befehl::Liste);
        assert!(wort_in(antwort.as_str(), "1"), "ein Spiel im Katalog");
        assert!(wort_in(antwort.as_str(), "game.raider"));
    }

    #[test]
    fn starte_prueft_den_katalog_und_lehnt_unbekanntes_ab() {
        let mut l = Launcher::neu();
        assert!(!l
            .fuehre(&Befehl::Starte("game.fremd".into()))
            .contains("startet"));
        assert!(!l.hat_spiel());
        assert!(l
            .fuehre(&Befehl::Starte("game.raider".into()))
            .contains("startet"));
        assert!(l.hat_spiel());
        // Zweitstart ohne Ende wird abgewiesen, das erste Spiel bleibt.
        let zweiter = l.fuehre(&Befehl::Starte("game.raider".into()));
        assert!(zweiter.contains("läuft schon"));
        assert!(l.hat_spiel());
    }

    #[test]
    fn takt_zaehlt_rahmen_und_kappt_zeiten() {
        let mut l = Launcher::neu();
        l.fuehre(&Befehl::Starte("game.raider".into()));
        assert_eq!(l.schritt(16), Some(1));
        assert_eq!(l.schritt(999), Some(2), "Rahmen zählt, Zeit gekappt");
        assert!(l.zeit_ms() <= 16 + SCHRITT_KAPPE_MS);
        // Status nennt beides.
        let s = l.fuehre(&Befehl::Status);
        assert!(wort_in(s.as_str(), "2"), "zwei Rahmen: {s}");
        // Schritt ohne Spiel: None, nichts vergeht.
        l.fuehre(&Befehl::Ende);
        assert_eq!(l.schritt(16), None);
        assert_eq!(l.rahmen(), 2);
    }

    #[test]
    fn rueckweg_ueber_taste_und_befehl() {
        let mut l = Launcher::neu();
        l.fuehre(&Befehl::Starte("game.raider".into()));
        assert!(l.taste(Taste::Ende));
        assert!(!l.hat_spiel(), "Rückweg-Taste beendet");
        l.fuehre(&Befehl::Starte("game.raider".into()));
        let antwort = l.fuehre(&Befehl::Ende);
        assert!(wort_in(antwort.as_str(), "endet"));
        assert!(!l.hat_spiel());
        assert!(!l.taste(Taste::Links), "ohne Spiel geht keine Taste auf");
    }

    #[test]
    fn spiel_aus_selbst_gibt_den_platz_frei() {
        let mut l = Launcher::neu();
        l.fuehre(&Befehl::Starte("game.raider".into()));
        // 30 s zusehen: ohne Gegenwehr endet der Raider von selbst.
        for _ in 0..2_000 {
            if l.schritt(16).is_none() {
                break;
            }
        }
        assert!(!l.hat_spiel(), "das Spiel endete allein");
        assert!(l.fuehre(&Befehl::Ende).contains("keins"));
    }

    fn wort_in(text: &str, wort: &str) -> bool {
        text.split(|c: char| !c.is_ascii_digit() && c != '.' && c != '_')
            .any(|t| t == wort)
            || text.contains(wort)
    }
}
