//! Das Einstellungs-Schema (§10/§18). Das Schema **ist** die API:
//! GUI-Klick und CLI-Befehl rufen ein und dieselbe `setzen`-Funktion auf
//! (Konfig-Parität — nichts ist nur grafisch erreichbar). Ausserhalb
//! des Schemas gibt es nichts: unbekannten Schlüssel lehnt Ross ab,
//! statt ein Feld still nebenher entstehen zu lassen.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::Fehler;

/// Satz der erlaubten Felder. Erweitert M3-8/M3-9 um Rescue-/Rollen-
/// Felder; unbekannte Felder bleiben verboten.
pub const FELDER: &[&str] = &["zeitzone", "land", "sprache", "ziel", "lautstaerke"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Einstellungen {
    werte: Vec<(&'static str, String)>,
}

impl Einstellungen {
    /// Ross' ruhiger Anfang: Desktop, halbe Lautstärke, Deutschland,
    /// Deutsch, UTC (die Zeitzone stellt die Ersteinrichtung).
    pub fn standard() -> Self {
        let werte = alloc::vec![
            ("zeitzone", String::from("UTC")),
            ("land", String::from("de")),
            ("sprache", String::from("de")),
            ("ziel", String::from("desktop")),
            ("lautstaerke", String::from("50")),
        ];
        Self { werte }
    }

    pub fn setzen(&mut self, schluessel: &str, wert: &str) -> Result<(), Fehler> {
        let feld = FELDER
            .iter()
            .find(|f| *f == &schluessel)
            .copied()
            .ok_or(Fehler::UnbekannterSchluessel)?;
        pruefe(feld, wert)?;
        let schl: &'static str = feld;
        match self.werte.iter_mut().find(|(k, _)| *k == schl) {
            Some((_, alt)) => *alt = wert.to_string(),
            None => self.werte.push((schl, wert.to_string())),
        }
        Ok(())
    }

    pub fn lesen(&self, schluessel: &str) -> Result<&str, Fehler> {
        if !FELDER.contains(&schluessel) {
            return Err(Fehler::UnbekannterSchluessel);
        }
        self.werte
            .iter()
            .find(|(k, _)| *k == schluessel)
            .map(|(_, v)| v.as_str())
            .ok_or(Fehler::UnbekannterSchluessel)
    }
}

/// Feldordnung (§18: was die GUI kann, kann die Konsole — mit demselben
/// Ergebnis). Jeder Verstoss benennt das Feld.
fn pruefe(feld: &'static str, wert: &str) -> Result<(), Fehler> {
    let unverdaulich = || Err(Fehler::WertUngueltig(feld));
    match feld {
        "zeitzone" => {
            if wert.is_empty() || wert.len() > 64 {
                return unverdaulich();
            }
            // Segmente: erster Buchstabe gross, Rest [A-Za-z0-9_+-].
            for seg in wert.split('/') {
                let mut ch = seg.chars();
                match ch.next() {
                    Some(c) if c.is_ascii_uppercase() => {}
                    _ => return unverdaulich(),
                }
                if !seg
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'+' | b'-'))
                {
                    return unverdaulich();
                }
            }
            Ok(())
        }
        "land" | "sprache" => {
            if wert.len() == 2 && wert.bytes().all(|c| c.is_ascii_lowercase()) {
                Ok(())
            } else {
                unverdaulich()
            }
        }
        "ziel" => {
            if wert == "desktop" || wert == "headless" {
                Ok(())
            } else {
                unverdaulich()
            }
        }
        "lautstaerke" => {
            let zahl: u32 = wert
                .bytes()
                .all(|c| c.is_ascii_digit())
                .then(|| wert.parse::<u32>())
                .and_then(|r| r.ok())
                .unwrap_or(u32::MAX);
            if zahl <= 100 {
                Ok(())
            } else {
                unverdaulich()
            }
        }
        _ => unverdaulich(),
    }
}
