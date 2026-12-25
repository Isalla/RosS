//! Datei-Verzeichnis-Prüfung (M12-2, docs/29/30): die fail-closed-Semantik
//! **über** die Grenzen eines einzelnen Manifests hinweg.
//!
//! [`crate::manifest::parse`] prüft nur Struktur und Form **eines** Manifests.
//! Erst hier trifft das deklarierte Datei-Verzeichnis auf den **tatsächlichen
//! Container**: Es wird geprüft, dass die Deklaration die Realität deckt, bevor
//! ein Paket als Angebot gilt. Ein Verstoß lehnt das Paket ab (Grundregel 1:
//! fail-closed) — das System rät nie, welche Datei die Startdatei sein könnte.
//!
//! Ein deklariertem Zweck wohnt **kein Recht** inne (docs/29 §2.6): Diese
//! Prüfung stellt Verbindung und Eindeutigkeit her, erteilt aber keine
//! Capability — die bleibt bei `capabilities` + Konsent.
//!
//! Die Regeln (nur für ABI `ross/2`; `ross/1` trägt keine Datei-Semantik und
//! geht unverändert durch):
//! 1. **Genau ein** Datei-Eintrag trägt Zweck [`Dateizweck::Einstieg`].
//! 2. Das Top-Level-Feld `einstieg` zeigt auf **denselben** Pfad (sonst redet
//!    das Paket mit zwei Mündern).
//! 3. Der Einstiegs-Pfad **existiert** als Datei im Container.
//! 4. **Deckung nach beiden Seiten:** jeder deklarierte Pfad hat eine Datei
//!    (kein Geisterpfad) und jede Container-Datei hat einen deklarierten Zweck
//!    (keine blind mitgeführte Datei). Der Manifest-Eintrag selbst ist der
//!    Deklarationsträger und bleibt von der Deckung ausgenommen.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use rosslib::Dateizweck;

use crate::container::Entry;
use crate::manifest::{Manifest, ABI_DATEIZWECK};

/// Ein Verstoß gegen die Verzeichnis-Semantik. Jeder Fall bedeutet: Paket
/// **ablehnen** (fail-closed), nie weiter starten.
#[derive(PartialEq, Eq, Debug)]
pub enum ZweckFehler {
    /// `ross/2` ohne Einstieg: kein Zweck-`Einstieg`-Eintrag (oder kein
    /// `einstieg`-Feld) — der Launcher rät nicht, welche `.rex` es wäre.
    KeinEinstieg,
    /// Mehr als ein Datei-Eintrag trägt Zweck `Einstieg` — zwei Startdateien
    /// sind Streit, keine Auswahl.
    MehrdeutigerEinstieg,
    /// `einstieg`-Feld und der einzige Zweck-`Einstieg`-Eintrag zeigen auf
    /// verschiedene Pfade.
    EinstiegZwist { feld: String, verzeichnis: String },
    /// Der deklarierte Einstiegs-Pfad fehlt als Datei im Container.
    EinstiegFehlt(String),
    /// Ein deklarierter Pfad hat keine Datei im Container (Geisterpfad).
    DateiFehlt(String),
    /// Eine Container-Datei hat keinen deklarierten Zweck (blind mitgeführt).
    ZweckFehlt(String),
}

/// Prüft, ob ein geparstes Manifest zum geprüften Container-Inhalt passt.
///
/// `eintrage` sind die Container-Dateien (inklusive des Manifest-Eintrags);
/// `manifest_pfad` ist der Pfad, unter dem **dieses** Manifest im Container
/// liegt (bei Ross: der Eintrag `manifest`). Er wird bei der Deckung
/// ausgenommen, weil er die Deklaration selbst trägt und keine Nutzdatei ist.
///
/// Für ABI `ross/1` (oder jedes ABI ohne Datei-Semantik) ist die Prüfung
/// leer — die Funktion kehrt sofort `Ok(())` zurück, damit ältere Pakete
/// bitgenau weiter funktionieren.
pub fn pruefe(m: &Manifest, eintrage: &[Entry], manifest_pfad: &[u8]) -> Result<(), ZweckFehler> {
    if m.abi != ABI_DATEIZWECK {
        return Ok(());
    }

    // (1) Genau ein Zweck-`Einstieg`-Eintrag.
    let einstiege: Vec<&crate::manifest::Datei> = m
        .dateien
        .iter()
        .filter(|d| d.zweck == Dateizweck::Einstieg)
        .collect();
    let einzig = match einstiege.len() {
        0 => return Err(ZweckFehler::KeinEinstieg),
        1 => einstiege[0],
        _ => return Err(ZweckFehler::MehrdeutigerEinstieg),
    };

    // (2) Das Feld `einstieg` und der Verzeichnis-Eintrag sagen dasselbe.
    match m.einstieg.as_deref() {
        Some(feld) if feld == einzig.pfad.as_str() => {}
        Some(feld) => {
            return Err(ZweckFehler::EinstiegZwist {
                feld: feld.to_string(),
                verzeichnis: einzig.pfad.clone(),
            })
        }
        None => return Err(ZweckFehler::KeinEinstieg),
    }

    // (3) Der Einstieg ist eine echte Datei im Container.
    if !eintrage
        .iter()
        .any(|e| e.path.as_slice() == einzig.pfad.as_bytes())
    {
        return Err(ZweckFehler::EinstiegFehlt(einzig.pfad.clone()));
    }

    // (4a) Kein Geisterpfad: jeder deklarierte Pfad hat eine Datei. (Duplikate
    // im Verzeichnis verbietet schon der Parser.)
    for d in &m.dateien {
        if !eintrage
            .iter()
            .any(|e| e.path.as_slice() == d.pfad.as_bytes())
        {
            return Err(ZweckFehler::DateiFehlt(d.pfad.clone()));
        }
    }

    // (4b) Keine blinde Datei: jede Container-Datei (außer dem Manifest-Eintrag)
    // hat einen deklarierten Zweck. (Doppelte Container-Pfade verbietet schon
    // `Package::inspect`.)
    for e in eintrage {
        if e.path.as_slice() == manifest_pfad {
            continue;
        }
        if !m
            .dateien
            .iter()
            .any(|d| d.pfad.as_bytes() == e.path.as_slice())
        {
            let pfad = core::str::from_utf8(&e.path)
                .unwrap_or("<ungueltige bytes>")
                .to_string();
            return Err(ZweckFehler::ZweckFehlt(pfad));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use alloc::vec::Vec;

    fn eintrag(pfad: &[u8]) -> Entry {
        Entry {
            path: pfad.to_vec(),
            data: vec![0],
        }
    }

    /// Ein sauberes `ross/2`-Manifest: Einstieg + eine Ressource.
    fn v2() -> Manifest {
        Manifest {
            name: "spiele.raider".into(),
            version: crate::manifest::Version {
                major: 0,
                minor: 2,
                patch: 1,
            },
            class: rosslib::Class::Optional,
            abi: ABI_DATEIZWECK.into(),
            capabilities: Vec::new(),
            einstieg: Some("raider.rex".into()),
            dateien: vec![
                crate::manifest::Datei {
                    pfad: "raider.rex".into(),
                    zweck: Dateizweck::Einstieg,
                    sha256: None,
                },
                crate::manifest::Datei {
                    pfad: "daten/held.png".into(),
                    zweck: Dateizweck::Ressource,
                    sha256: None,
                },
            ],
        }
    }

    const MANIFEST: &[u8] = b"manifest";

    #[test]
    fn deckendes_verzeichnis_besteht() {
        let eintrage = vec![
            eintrag(MANIFEST),
            eintrag(b"raider.rex"),
            eintrag(b"daten/held.png"),
        ];
        assert_eq!(pruefe(&v2(), &eintrage, MANIFEST), Ok(()));
    }

    #[test]
    fn ross1_geht_ungeprueft_durch() {
        // Grund-ABI traegt keine Datei-Semantik — die Pruefung ist leer, egal
        // welche Container-Dateien mitlaufen.
        let m = Manifest {
            name: "shell.ross".into(),
            version: crate::manifest::Version {
                major: 1,
                minor: 0,
                patch: 0,
            },
            class: rosslib::Class::System,
            abi: crate::manifest::SUPPORTED_ABI.into(),
            capabilities: Vec::new(),
            einstieg: None,
            dateien: Vec::new(),
        };
        let eintrage = vec![eintrag(MANIFEST), eintrag(b"irgendwas")];
        assert_eq!(pruefe(&m, &eintrage, MANIFEST), Ok(()));
    }

    #[test]
    fn geisterpfad_ohne_datei_abgelehnt() {
        // Manifesterklaert daten/held.png, aber die Datei fehlt im Container.
        let eintrage = vec![eintrag(MANIFEST), eintrag(b"raider.rex")];
        assert_eq!(
            pruefe(&v2(), &eintrage, MANIFEST),
            Err(ZweckFehler::DateiFehlt("daten/held.png".into()))
        );
    }

    #[test]
    fn blinde_datei_ohne_zweck_abgelehnt() {
        // Container fuehrt eine Datei mit, die kein Zweck deklariert.
        let eintrage = vec![
            eintrag(MANIFEST),
            eintrag(b"raider.rex"),
            eintrag(b"daten/held.png"),
            eintrag(b"daten/uebersehen.bin"),
        ];
        assert_eq!(
            pruefe(&v2(), &eintrage, MANIFEST),
            Err(ZweckFehler::ZweckFehlt("daten/uebersehen.bin".into()))
        );
    }

    #[test]
    fn fehlender_einstieg_in_datei_abgelehnt() {
        // Der deklarierte Einstiegspfad existiert nicht als Datei.
        let eintrage = vec![eintrag(MANIFEST), eintrag(b"daten/held.png")];
        assert_eq!(
            pruefe(&v2(), &eintrage, MANIFEST),
            Err(ZweckFehler::EinstiegFehlt("raider.rex".into()))
        );
    }

    #[test]
    fn mehrdeutiger_einstieg_abgelehnt() {
        let mut m = v2();
        m.dateien.push(crate::manifest::Datei {
            pfad: "zweite.rex".into(),
            zweck: Dateizweck::Einstieg,
            sha256: None,
        });
        let eintrage = vec![
            eintrag(MANIFEST),
            eintrag(b"raider.rex"),
            eintrag(b"daten/held.png"),
            eintrag(b"zweite.rex"),
        ];
        assert_eq!(
            pruefe(&m, &eintrage, MANIFEST),
            Err(ZweckFehler::MehrdeutigerEinstieg)
        );
    }

    #[test]
    fn kein_einstieg_zweck_abgelehnt() {
        // Verzeichnis ohne jeden Zweck-Einstieg.
        let mut m = v2();
        m.dateien
            .iter_mut()
            .for_each(|d| d.zweck = Dateizweck::Daten);
        let eintrage = vec![
            eintrag(MANIFEST),
            eintrag(b"raider.rex"),
            eintrag(b"daten/held.png"),
        ];
        assert_eq!(
            pruefe(&m, &eintrage, MANIFEST),
            Err(ZweckFehler::KeinEinstieg)
        );
    }

    #[test]
    fn zwwischen_feld_und_verzeichnis_abgelehnt() {
        // Das einstieg-Feld zeigt auf eine andere Datei als der Zweck-Einstieg.
        let mut m = v2();
        m.einstieg = Some("daten/held.png".into());
        let eintrage = vec![
            eintrag(MANIFEST),
            eintrag(b"raider.rex"),
            eintrag(b"daten/held.png"),
        ];
        assert_eq!(
            pruefe(&m, &eintrage, MANIFEST),
            Err(ZweckFehler::EinstiegZwist {
                feld: "daten/held.png".into(),
                verzeichnis: "raider.rex".into(),
            })
        );
    }
}
