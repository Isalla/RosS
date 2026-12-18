//! Explorer-Sichtbarkeit (§6): Rollen trennen, bevor ein Pixel gemalt
//! ist. Standard sieht die read-only-Wurzel und **seinen** Ordner —
//! fremde Nutzerordner sind kein Vorbeischleichen, sondern ein benanntes
//! `ZugriffVerweigert`. Der eigentliche Datei-Inhalt kommt aus
//! Btrfs/Block (M2) — hier lebt die Entscheidung, wer was zeigen darf.

use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use rossmod::Role;

use crate::{Fehler, Sitzung};

/// Die Antwort des Explorers: Knotenpfad plus sichtbare Kinder.
#[derive(PartialEq, Eq, Debug, Clone)]
pub struct Ansicht {
    pub pfad: String,
    pub kinder: Vec<String>,
    /// Read-only-Wurzel (niemals), Nutzerordner (nur dem Besitzer).
    pub beschreibbar: bool,
}

/// Wer einen Knoten zeigen darf, weiss nur die Rollenregel — Pfade werden
/// nirgends aneinandergesetzt, verglichen wird gleich.
#[derive(Default)]
pub struct Entdecker {
    nutzer: Vec<String>,
}

const WURZEL: &str = "/";
const NUTZER_BAUM: &str = "/Nutzer";

impl Entdecker {
    pub fn neu(nutzer: &[&str]) -> Self {
        Self {
            nutzer: nutzer_liste(nutzer),
        }
    }

    pub fn vergisst(&mut self, name: &str) {
        self.nutzer.retain(|n| n != name);
    }

    fn bekannt(&self, name: &str) -> bool {
        self.nutzer.iter().any(|n| n == name)
    }

    /// Ordnerknoten anzeigen — die Rollenregel vor jeder Liste.
    pub fn zeige(&self, sitzung: &Sitzung, pfad: &str) -> Result<Ansicht, Fehler> {
        match pfad {
            WURZEL => Ok(Ansicht {
                pfad: pfad.to_string(),
                kinder: vec![String::from("/System"), String::from(NUTZER_BAUM)],
                beschreibbar: false,
            }),
            NUTZER_BAUM => {
                let kinder: Vec<String> = match sitzung.nutzer.role {
                    Role::Admin => self
                        .nutzer
                        .iter()
                        .map(|n| alloc::format!("{NUTZER_BAUM}/{n}"))
                        .collect(),
                    Role::Standard => self
                        .nutzer
                        .iter()
                        .filter(|n| *n == &sitzung.nutzer.name)
                        .map(|n| alloc::format!("{NUTZER_BAUM}/{n}"))
                        .collect(),
                };
                Ok(Ansicht {
                    pfad: pfad.to_string(),
                    kinder,
                    beschreibbar: false,
                })
            }
            p => {
                let pfad_rest = p
                    .strip_prefix(NUTZER_BAUM)
                    .and_then(|r| r.strip_prefix('/'));
                match pfad_rest {
                    Some(eigner) if self.bekannt(eigner) => {
                        if sitzung.nutzer.role != Role::Admin && eigner != sitzung.nutzer.name {
                            return Err(Fehler::ZugriffVerweigert);
                        }
                        Ok(Ansicht {
                            pfad: p.to_string(),
                            kinder: Vec::new(),
                            beschreibbar: eigner == sitzung.nutzer.name,
                        })
                    }
                    _ => Err(Fehler::KnotenFehlt),
                }
            }
        }
    }
}

fn nutzer_liste(namen: &[&str]) -> Vec<String> {
    namen.iter().map(|n| n.to_string()).collect()
}
