//! Der Konsent (§17): Erststart heisst, herausgeber und Capabilities
//! wurden ge**zeigt** — und beantwortet.
//!
//! Der Eintrag haelt genau den Stand, der gezeigt wurde: Hersteller und
//! Faehigkeitsliste. Aendert ein Update die Capabilities, gilt der alte
//! Ja nicht mehr — wer "Audio, Display" erlaubte, hat "ai.inference" nie
//! gesehen. Das ist der Unterschied zwischen einem Dialog und einem
//! Abnicker-Automaten.
//!
//! Die Textform ist Speicher- und Protokoll-geeignet (eine Zeile je
//! Entscheidung, `|`-Felder, Faehigkeiten mit `;`) und wird streng
//! gelesen: Muell wird ein Fehler, nie ein stillschweigender Konsent.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::angebot::Angebot;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Antwort {
    Ja,
    Nein,
}

impl Antwort {
    pub fn text(&self) -> &'static str {
        match self {
            Antwort::Ja => "ja",
            Antwort::Nein => "nein",
        }
    }

    pub fn aus_text(t: &str) -> Option<Antwort> {
        match t {
            "ja" => Some(Antwort::Ja),
            "nein" => Some(Antwort::Nein),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entscheid {
    pub app: String,
    pub hersteller: String,
    pub faehigkeiten: Vec<String>,
    pub antwort: Antwort,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Konsentliste {
    eintraege: Vec<Entscheid>,
}

impl Konsentliste {
    pub fn leer() -> Konsentliste {
        Konsentliste::default()
    }

    /// Antwort auf ein gezeigtes Angebot — wer erneut entscheidet,
    /// ersetzt den alten Entscheid (ein App-Eintrag, zuletzt gilt).
    pub fn entscheiden(&mut self, angebot: &Angebot, antwort: Antwort) {
        self.eintraege.retain(|e| e.app != angebot.name);
        self.eintraege.push(Entscheid {
            app: angebot.name.clone(),
            hersteller: angebot.hersteller.clone(),
            faehigkeiten: angebot.faehigkeiten.clone(),
            antwort,
        });
    }

    /// Start frei? Nur ein Ja, das **genau diesem Stand** gilt —
    /// Hersteller und Faehigkeitsliste müssen uebereinstimmen. Kein
    /// Eintrag, ein Nein oder ein verbogener Stand: gesperrt.
    pub fn frei_fuer(&self, angebot: &Angebot) -> bool {
        self.eintraege.iter().any(|e| {
            e.app == angebot.name
                && e.hersteller == angebot.hersteller
                && e.faehigkeiten == angebot.faehigkeiten
                && e.antwort == Antwort::Ja
        })
    }

    pub fn entscheid_fuer(&self, app: &str) -> Option<&Entscheid> {
        self.eintraege.iter().find(|e| e.app == app)
    }

    pub fn anzahl(&self) -> usize {
        self.eintraege.len()
    }

    /// Speicherform: je Zeile `app|hersteller|cap1;cap2|antwort`.
    pub fn text(&self) -> String {
        let mut t = String::new();
        for e in &self.eintraege {
            t.push_str(&alloc::format!(
                "{}|{}|{}|{}\n",
                e.app,
                e.hersteller,
                e.faehigkeiten.join(";"),
                e.antwort.text()
            ));
        }
        t
    }

    /// Streng lesen: ein kaputtes Feld ist ein Fehler — "kein Konsent"
    /// darf man aus Muell nicht stillschweigend ableiten, sonst ist der
    /// Reader ein Generalschluessel.
    pub fn aus_text(t: &str) -> Result<Konsentliste, KonsentFehler> {
        let mut liste = Konsentliste::leer();
        for (nr, zeile) in t.lines().enumerate() {
            let zeile = zeile.trim_end();
            if zeile.is_empty() {
                continue;
            }
            let felder: Vec<&str> = zeile.split('|').collect();
            if felder.len() != 4 {
                return Err(KonsentFehler::Zeile { nr: nr + 1 });
            }
            let app = felder[0];
            if app.is_empty() || app.contains(' ') {
                return Err(KonsentFehler::Zeile { nr: nr + 1 });
            }
            if liste.entscheid_fuer(app).is_some() {
                return Err(KonsentFehler::Doppelung { nr: nr + 1 });
            }
            let hersteller = felder[1];
            if hersteller.is_empty() {
                return Err(KonsentFehler::Zeile { nr: nr + 1 });
            }
            let faehigkeiten = if felder[2].is_empty() {
                Vec::new()
            } else {
                felder[2].split(';').map(str::to_string).collect()
            };
            let antwort =
                Antwort::aus_text(felder[3]).ok_or(KonsentFehler::Zeile { nr: nr + 1 })?;
            liste.eintraege.push(Entscheid {
                app: app.to_string(),
                hersteller: hersteller.to_string(),
                faehigkeiten,
                antwort,
            });
        }
        Ok(liste)
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum KonsentFehler {
    /// Zeile hat nicht vier Felder oder ein Feld ist leer/Muell.
    Zeile { nr: usize },
    /// Derselbe App zweimal — welche Zeile gaelte?
    Doppelung { nr: usize },
}
