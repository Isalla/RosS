//! Verknüpfungen (§19): kleine Dateien **im Nutzerordner**, nie
//! Systemeinträge — beim Nutzer-Löschen verschwinden sie mit (§5).
//! Anheftungen an Taskleiste und Startmenü wohnen in derselben Kiste.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::Fehler;

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub enum Ablage {
    Desktop,
    Taskleiste,
    Startmenue,
}

#[derive(PartialEq, Eq, Debug, Clone)]
pub struct Verknuepfung {
    /// Besitzer (Nutzername) — die Datei liegt in dessen Ordner.
    pub besitzer: String,
    pub ablage: Ablage,
    pub beschriftung: String,
    /// Ziel-App (umgekehrte Punkt-Notation).
    pub app: String,
}

#[derive(Default)]
pub struct Verknuepfungen {
    eintraege: Vec<Verknuepfung>,
}

impl Verknuepfungen {
    pub fn neu() -> Self {
        Self::default()
    }

    pub fn anlegen(
        &mut self,
        nutzer: &str,
        ablage: Ablage,
        beschriftung: &str,
        app: &str,
    ) -> Result<(), Fehler> {
        if beschriftung.is_empty() || beschriftung.len() > 64 {
            return Err(Fehler::BeschriftungUngueltig);
        }
        if self
            .eintraege
            .iter()
            .any(|k| k.besitzer == nutzer && k.ablage == ablage && k.beschriftung == beschriftung)
        {
            return Err(Fehler::VerknuepfungVorhanden);
        }
        self.eintraege.push(Verknuepfung {
            besitzer: nutzer.to_string(),
            ablage,
            beschriftung: beschriftung.to_string(),
            app: app.to_string(),
        });
        Ok(())
    }

    pub fn entfernen(
        &mut self,
        nutzer: &str,
        ablage: Ablage,
        beschriftung: &str,
    ) -> Result<(), Fehler> {
        let idx = self
            .eintraege
            .iter()
            .position(|k| {
                k.besitzer == nutzer && k.ablage == ablage && k.beschriftung == beschriftung
            })
            .ok_or(Fehler::VerknuepfungFehlt)?;
        self.eintraege.remove(idx);
        Ok(())
    }

    pub fn fuer(&self, nutzer: &str, ablage: Ablage) -> Vec<&Verknuepfung> {
        self.eintraege
            .iter()
            .filter(|k| k.besitzer == nutzer && k.ablage == ablage)
            .collect()
    }

    /// §5: ein Nutzer geht — seine Verknüpfungen gehen mit.
    pub fn mit_nutzer_loeschen(&mut self, nutzer: &str) -> usize {
        let vorher = self.eintraege.len();
        self.eintraege.retain(|k| k.besitzer != nutzer);
        vorher - self.eintraege.len()
    }

    /// Eine App verschwindet — alle Anheftungen auf sie folgen nach
    /// (tote Verknuepfungen zeigt kein Menue).
    pub fn auf_app_entfernen(&mut self, app: &str) -> usize {
        let vorher = self.eintraege.len();
        self.eintraege.retain(|k| k.app != app);
        vorher - self.eintraege.len()
    }

    pub fn zahl(&self) -> usize {
        self.eintraege.len()
    }
}
