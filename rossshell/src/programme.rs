//! Das App-Raster (§10) und die Fallback-Icon-Farbe (§19).
//!
//! Eine App ist ein registriertes Modul mit dem, was der Desktop zeigen
//! darf: Name, Herausgeber, Schutzklasse, Scope, Capability-Liste für den
//! Erststart-Dialog (§17) und ein Bereite-Schalter (Consent erledigt).
//! Installation und Entfernung kennen nur die §10-Regeln — dieselben,
//! die später CLI und Rechtsklick teilen.

use alloc::string::String;
use alloc::vec::Vec;
use rosslib::{deinstallierbar, Class, Deinstall, Scope};
use rossmod::Role;

use crate::{Fehler, Verknuepfungen};

/// Eine registrierte App. `bereit` heisst: Consent erteilt, Start erlaubt
/// (§17: einmal ist einmal — das Lifecycle-Crate führt den Zustand, hier
/// liegt nur das Echo fuer den Desktop).
#[derive(PartialEq, Eq, Debug, Clone)]
pub struct App {
    /// Umgekehrte Punkt-Notation (`spiele.raider`).
    pub name: String,
    pub hersteller: String,
    pub klasse: Class,
    pub scope: Scope,
    /// Deklarierte Capabilities — Erstanzeige vor dem ersten Start (§17).
    pub faehigkeiten: Vec<String>,
    /// Bringt das `.rpp` ein eigenes Icon mit (§19)? Sonst Faellefarbe.
    pub icon_dabei: bool,
    pub bereit: bool,
}

impl App {
    /// Die Anzeigefarbe des Programms: eigenes Icon heisst keine Flaeche
    /// noetig, sonst die deterministische Fallback-Farbe (§19).
    pub fn flaeche(&self) -> [u8; 3] {
        fallback_farbe(&self.name)
    }
}

#[derive(Default)]
pub struct Raster {
    apps: Vec<App>,
}

impl Raster {
    pub fn neu() -> Self {
        Self::default()
    }

    /// §10: Nutzer duerfen sich selbst `standard`/`optional` in den
    /// eigenen Ordner holen; alles Systemweite braucht Admin.
    pub fn installieren(&mut self, app: App, rolle: Role) -> Result<(), Fehler> {
        if self.find(&app.name).is_some() {
            return Err(Fehler::AppVorhanden);
        }
        if app.scope == Scope::System && rolle != Role::Admin {
            return Err(Fehler::NurAdmin);
        }
        self.apps.push(app);
        Ok(())
    }

    pub fn find(&self, name: &str) -> Option<&App> {
        self.apps.iter().find(|a| a.name == name)
    }

    pub fn apps(&self) -> &[App] {
        &self.apps
    }

    /// Startmenue: angeheftete Apps zuerst (Reihenfolge der Anheftung),
    /// dann der Rest in Registrierungsreihenfolge. Nur `bereite` Apps,
    /// nur existierende Anheftungen (eine entfernt App verschwindet mit).
    pub fn startmenue(&self, links: &Verknuepfungen, nutzer: &str) -> Vec<&App> {
        use crate::Ablage;
        let mut zeige: Vec<&App> = Vec::new();
        for k in links.fuer(nutzer, Ablage::Startmenue) {
            if let Some(a) = self.find(&k.app) {
                if a.bereit && !zeige.iter().any(|g| g.name == a.name) {
                    zeige.push(a);
                }
            }
        }
        for a in &self.apps {
            if a.bereit && !zeige.iter().any(|g| g.name == a.name) {
                zeige.push(a);
            }
        }
        zeige
    }

    /// §10-Rechtsklick: `standard`/`optional` sofort, `system`/`core`
    /// abgelehnt mit lesbarem Grund; dazu Scope-Regel (systemweit nur
    /// Admin). Das Ergebnis traegt die Warnstufe mit (Abhaengigkeiten).
    pub fn deinstallieren(&mut self, name: &str, rolle: Role) -> Result<Deinstall, Fehler> {
        let idx = self
            .apps
            .iter()
            .position(|a| a.name == name)
            .ok_or(Fehler::AppUnbekannt)?;
        let ergebnis = deinstallierbar(self.apps[idx].klasse, false);
        if ergebnis == Deinstall::RefusedProtected {
            return Err(Fehler::KlasseGeschuetzt(self.apps[idx].klasse));
        }
        if self.apps[idx].scope == Scope::System && rolle != Role::Admin {
            return Err(Fehler::NurAdmin);
        }
        self.apps.remove(idx);
        Ok(ergebnis)
    }

    /// Anzahl registrierter Apps (Diagnose, Tests).
    pub fn zahl(&self) -> usize {
        self.apps.len()
    }

    /// Consent-Echo (§17): wer den Erststart-Dialog bestanden hat, wird
    /// bereit — sonst bleibt die App im Raster, aber unsichtbar im
    /// Startmenue. `false` heisst: diese App kennt das Raster nicht.
    pub fn bereit_melden(&mut self, name: &str) -> bool {
        match self.apps.iter_mut().find(|a| a.name == name) {
            Some(a) => {
                a.bereit = true;
                true
            }
            None => false,
        }
    }
}

/// §19: ohne deklariertes Icon zeigt Ross den Namensanfang auf einer
/// Farbe, die **aus dem Namen deterministisch** folgt — gleicher Name,
/// gleiche Flaeche. Ross waehlt Tonwert bei gesitteter Helligkeit, damit
/// weisser Buchstabe immer lesbar bleibt (jede Komponente in [92, 204]).
pub fn fallback_farbe(name: &str) -> [u8; 3] {
    // FNV-1a (64 Bit) — dieselbe Grundlage wie der Ross-Signatur-Platzhalter.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let h = (hash % 360) as u32; // Tonwert
    let s = 140u32; // ~55 % Saettigung
    let v = 204u32; // ~80 % Helligkeit
    let region = h / 60;
    let f = h % 60;
    let p = v * (255 - s) / 255;
    let q = v * (255 - s * f / 60) / 255;
    let t = v * (255 - s * (60 - f) / 60) / 255;
    match region {
        0 => [v as u8, t as u8, p as u8],
        1 => [q as u8, v as u8, p as u8],
        2 => [p as u8, v as u8, t as u8],
        3 => [p as u8, q as u8, v as u8],
        4 => [t as u8, p as u8, v as u8],
        _ => [v as u8, p as u8, q as u8],
    }
}
