//! Ross Desktop-Domäne (M3-1): was eine Desktop-Shell *bedeutet*, ehe sie
//! etwas *zeichnet*. Reine `no_std`-Logik — Sitzung/Targets (§18),
//! App-Raster mit Startmenü und den §10-Rechtegaben, Verknüpfungen als
//! Nutzerordner-Dateien (§19), Explorer-Sichtbarkeit nach Rolle (§6) und
//! das Einstellungs-Schema mit Konfig-Parität (§18: GUI und CLI rufen
//! exakt dieselbe Funktion auf — es gibt nur diesen einen Pfad).
//!
//! Zeichenarbeit (Framebuffer, Font, Maus) leistet M3-2/M3-3; dieses Crate
//! hält bewusst keine Hand an Pixel. Jeder Fehlgriff wird benannt
//! ([`Fehler`], niemals Stillschweigen); jeder Erfolg trägt den Grund
//! gleich mit (Deinstall-Ergebnis, Ansichtsknoten).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod einstellungen;
pub mod entdecker;
pub mod programme;
pub mod sitzung;
pub mod verknuepfungen;
pub mod wolke;

use alloc::vec::Vec;
use rosslib::{Class, Deinstall};
use rossmod::{Role, User};

pub use einstellungen::{Einstellungen, FELDER};
pub use entdecker::{Ansicht, Entdecker};
pub use programme::{fallback_farbe, App, Raster};
pub use sitzung::{Sitzung, Ziel};
pub use verknuepfungen::{Ablage, Verknuepfung, Verknuepfungen};
pub use wolke::{Eintrag, Wolke, WolkenFehler};

/// Jeder abgewiesene Griff nennt seinen Grund — der Desktop übersetzt ihn
/// in lesbaren Text, die Konsole gibt ihn als Exit-Grund aus (Parität).
#[derive(PartialEq, Eq, Debug, Clone)]
pub enum Fehler {
    /// Ohne Anmeldung gibt es keinen Nutzerordner, keine Links, keine Wahl.
    NichtAngemeldet,
    /// Kopfloses Target (§18): Desktop-Griffe gibt es dort nicht.
    ZielIstKopflos,
    /// Der Bildschirm ist gesperrt; erst Entsperren (Prüfung beim Aufrufer,
    /// Passwörter wohnen bei M3-7/Login).
    Gesperrt,
    /// Passwortprüfung fiel durch — Grund bleibt dunkel (kein Leak).
    EntsperrenAbgelehnt,
    /// `core`/`system` sind geschützt (§5/§10): der Grund ist die Klasse.
    KlasseGeschuetzt(Class),
    /// Systemweiter Eingriff ohne Admin-Rolle (§6/§10).
    NurAdmin,
    /// Name im Raster schon vergeben.
    AppVorhanden,
    /// Im Raster gibt es diese App nicht.
    AppUnbekannt,
    /// Gleiche Beschriftung in derselben Ablage desselben Nutzers.
    VerknuepfungVorhanden,
    /// Diese Verknüpfung existiert nicht (oder gehört einem Anderen).
    VerknuepfungFehlt,
    /// Leere oder masslos lange Beschriftung.
    BeschriftungUngueltig,
    /// Diesen Pfad kennt der Explorer nicht.
    KnotenFehlt,
    /// Rolle darf den Knoten nicht sehen (§6).
    ZugriffVerweigert,
    /// Ausserhalb des Schemas (§18: das Schema ist die API).
    UnbekannterSchluessel,
    /// Wert passt nicht zur Feldordnung (Grund benennt das Feld).
    WertUngueltig(&'static str),
}

/// Die Hülle: ein angemeldeter Nutzer, das Raster, seine Ablagen, das
/// Schema, der Explorer. Alle Aktionen laufen durch diese Tür — GUI wie
/// CLI (§18 Konfig-Parität).
pub struct Huelle {
    sitzung: Option<Sitzung>,
    raster: Raster,
    links: Verknuepfungen,
    einstellungen: Einstellungen,
    entdecker: Entdecker,
}

impl Huelle {
    pub fn neu(raster: Raster, entdecker: Entdecker) -> Self {
        Self {
            sitzung: None,
            raster,
            links: Verknuepfungen::neu(),
            einstellungen: Einstellungen::standard(),
            entdecker,
        }
    }

    // — Sitzung (§18) —

    pub fn anmelden(&mut self, nutzer: User, ziel: Ziel) {
        self.sitzung = Some(Sitzung::neu(nutzer, ziel));
    }

    pub fn abmelden(&mut self) {
        self.sitzung = None;
    }

    pub fn sitzung(&self) -> Result<&Sitzung, Fehler> {
        self.sitzung.as_ref().ok_or(Fehler::NichtAngemeldet)
    }

    pub fn ziel(&self) -> Result<Ziel, Fehler> {
        Ok(self.sitzung()?.ziel)
    }

    /// Ziel umschalten (§18: Ersteinrichtung, Einstellungen, Rescue —
    /// jederzeit). Kopflos gemacht heisst: Desktop-Griffe schweigen.
    pub fn ziel_wechseln(&mut self, ziel: Ziel) -> Result<(), Fehler> {
        let s = self.sitzung.as_mut().ok_or(Fehler::NichtAngemeldet)?;
        s.ziel_wechseln(ziel);
        if ziel == Ziel::Headless {
            // Gesperrter Bildschirm wäre ohne Desktop sinnlos — offen lassen.
            s.entsperrt = true;
        }
        Ok(())
    }

    pub fn sperren(&mut self) -> Result<(), Fehler> {
        let s = self.sitzung.as_mut().ok_or(Fehler::NichtAngemeldet)?;
        s.sperren();
        Ok(())
    }

    /// Die Prüfung selbst liegt beim Aufrufer (Login, M3-7); die Hülle
    /// kennt nur das Ergebnis — niemals das Passwort.
    pub fn entsperren(&mut self, pruefung_ok: bool) -> Result<(), Fehler> {
        let s = self.sitzung.as_mut().ok_or(Fehler::NichtAngemeldet)?;
        if !pruefung_ok {
            return Err(Fehler::EntsperrenAbgelehnt);
        }
        s.entsperren();
        Ok(())
    }

    /// Ein Nutzer geht — seine Verknüpfungen gehen mit (§5) und der
    /// Explorer vergisst seinen Ordner.
    pub fn nutzer_entfernen(&mut self, name: &str) -> usize {
        if let Some(s) = &self.sitzung {
            if s.nutzer.name == name {
                self.sitzung = None;
            }
        }
        self.entdecker.vergisst(name);
        self.links.mit_nutzer_loeschen(name)
    }

    // — Apps und Startmenü (§10/§19) —

    /// Eintragen; systemweiter Scope nur für Admin (§6).
    pub fn installieren(&mut self, app: App, rolle: Role) -> Result<(), Fehler> {
        self.raster.installieren(app, rolle)
    }

    /// Startmenü-Inhalt: bereite Apps, angeheftete zuerst (Reihenfolge der
    /// Anheftung), dann der Rest in Registrierungsreihenfolge.
    pub fn startmenue(&self) -> Result<Vec<&App>, Fehler> {
        let s = self.sitzung()?;
        if s.ziel != Ziel::Desktop {
            return Err(Fehler::ZielIstKopflos);
        }
        if !s.entsperrt {
            return Err(Fehler::Gesperrt);
        }
        Ok(self.raster.startmenue(&self.links, &s.nutzer.name))
    }

    /// Rechtsklick „Deinstallieren" (§10): `standard`/`optional` sofort,
    /// `system`/`core` abgelehnt mit lesbarem Grund; systemweiter Scope
    /// zusätzlich nur mit Admin.
    pub fn deinstallieren(&mut self, name: &str) -> Result<Deinstall, Fehler> {
        let rolle = self.sitzung()?.nutzer.role;
        let ergebnis = self.raster.deinstallieren(name, rolle)?;
        self.links.auf_app_entfernen(name);
        Ok(ergebnis)
    }

    /// §17-Konsent erledigt — die App wird bereit (Startmenue-Echo).
    /// Ohne Anmeldung kein Meldender: der Dialog gehoert zu einer Sitzung.
    pub fn bereit_melden(&mut self, name: &str) -> Result<(), Fehler> {
        self.sitzung()?;
        if self.raster.bereit_melden(name) {
            Ok(())
        } else {
            Err(Fehler::AppUnbekannt)
        }
    }

    /// Blick in das Raster (Paketverwaltung, Diagnose) — die Tür bleibt
    /// die Huelle, Lesen ist erlaubt, Aendern nur durch ihre Aktionen.
    pub fn apps(&self) -> &[App] {
        self.raster.apps()
    }

    pub fn find_app(&self, name: &str) -> Option<&App> {
        self.raster.find(name)
    }

    // — Verknüpfungen (§19) —

    /// „Auf Desktop ablegen" / „Anheften" — immer im Nutzerordner.
    pub fn ablegen(&mut self, app: &str, beschriftung: &str, ablage: Ablage) -> Result<(), Fehler> {
        let (nutzer, ziel) = {
            let s = self.sitzung()?;
            (s.nutzer.name.clone(), s.ziel)
        };
        if ziel != Ziel::Desktop {
            return Err(Fehler::ZielIstKopflos);
        }
        if self.raster.find(app).is_none() {
            return Err(Fehler::AppUnbekannt);
        }
        self.links.anlegen(&nutzer, ablage, beschriftung, app)
    }

    pub fn abnehmen(&mut self, ablage: Ablage, beschriftung: &str) -> Result<(), Fehler> {
        let (nutzer, ziel) = {
            let s = self.sitzung()?;
            (s.nutzer.name.clone(), s.ziel)
        };
        if ziel != Ziel::Desktop {
            return Err(Fehler::ZielIstKopflos);
        }
        self.links.entfernen(&nutzer, ablage, beschriftung)
    }

    /// Ablagen-Inhalt des angemeldeten Nutzers (Desktop-Inhalte, Taskleiste).
    pub fn ablage(&self, ablage: Ablage) -> Result<Vec<&Verknuepfung>, Fehler> {
        let s = self.sitzung()?;
        if s.ziel != Ziel::Desktop {
            return Err(Fehler::ZielIstKopflos);
        }
        Ok(self.links.fuer(&s.nutzer.name, ablage))
    }

    // — Einstellungen (§10/§18) —

    pub fn einstellen(&mut self, schluessel: &str, wert: &str) -> Result<(), Fehler> {
        let s = self.sitzung()?;
        // Ohne Admin darf niemand am Schema drehen (§6: Rollen trennen).
        if s.nutzer.role != Role::Admin {
            return Err(Fehler::NurAdmin);
        }
        self.einstellungen.setzen(schluessel, wert)?;
        if schluessel == "ziel" {
            // Das Ziel ist dasselbe Wort in zwei Häusern: Schema und Sitzung.
            let ziel = if wert == "headless" {
                Ziel::Headless
            } else {
                Ziel::Desktop
            };
            if let Some(sitz) = self.sitzung.as_mut() {
                sitz.ziel_wechseln(ziel);
            }
        }
        Ok(())
    }

    pub fn einstellung(&self, schluessel: &str) -> Result<&str, Fehler> {
        self.einstellungen.lesen(schluessel)
    }

    // — Explorer (§6) —

    pub fn betrachten(&self, pfad: &str) -> Result<Ansicht, Fehler> {
        let s = self.sitzung()?;
        self.entdecker.zeige(s, pfad)
    }
}
