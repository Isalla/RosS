//! Explorer-Sichtbarkeit (§6): Rollen trennen, bevor ein Pixel gemalt
//! ist. Standard sieht die read-only-Wurzel und **seinen** Ordner —
//! fremde Nutzerordner sind kein Vorbeischleichen, sondern ein benanntes
//! `ZugriffVerweigert`. Der eigentliche Datei-Inhalt kommt aus
//! Btrfs/Block (M2) — hier lebt die Entscheidung, wer was zeigen darf.

use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use rossmod::Role;

use crate::wolke::{Wolke, WOLKE_KNOTEN};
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
    /// Das HTTP-Ordnermount (M6-4): der Server nennt, der Explorer zeigt.
    wolke: Option<Wolke>,
}

const WURZEL: &str = "/";
const NUTZER_BAUM: &str = "/Nutzer";

impl Entdecker {
    pub fn neu(nutzer: &[&str]) -> Self {
        Self {
            nutzer: nutzer_liste(nutzer),
            wolke: None,
        }
    }

    /// Die Wolke an- (oder mit `None` ab)klemmen — ein Mount ist eine
    /// Tat, kein Zufall: erst wenn der Kernel eine ganze Liste bringt,
    /// erscheint der Knoten.
    pub fn wolke_anklemmen(&mut self, wolke: Option<Wolke>) {
        self.wolke = wolke;
    }

    pub fn wolke(&self) -> Option<&Wolke> {
        self.wolke.as_ref()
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
            WURZEL => {
                let mut kinder = vec![String::from("/System"), String::from(NUTZER_BAUM)];
                if self.wolke.is_some() {
                    kinder.push(String::from(WOLKE_KNOTEN));
                }
                Ok(Ansicht {
                    pfad: pfad.to_string(),
                    kinder,
                    beschreibbar: false,
                })
            }
            WOLKE_KNOTEN => {
                let Some(wolke) = &self.wolke else {
                    return Err(Fehler::KnotenFehlt);
                };
                Ok(Ansicht {
                    pfad: pfad.to_string(),
                    kinder: wolke
                        .eintraege
                        .iter()
                        .map(|e| alloc::format!("{WOLKE_KNOTEN}/{}", e.name))
                        .collect(),
                    beschreibbar: false,
                })
            }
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
