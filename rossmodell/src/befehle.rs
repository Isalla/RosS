//! Das CLI-Gegenstueck der Modellauswahl (§18): dieselben Griffe, die
//! die Karte zeigt, als Zeilen fuer die Konsole.
//!
//! Kein eigener Wille: jeder Befehl ruft genau eine Operation aus
//! [`crate::lager`] und gibt ihr Ergebnis als Zeile zurueck — Erfolg
//! nackten Text, jede Ablehnung mit vorangestelltem `nein:` und
//! demselben lesbaren Wort, das die Karte zeigt. Das gemeinsame Wort
//! der Auswahl kommt aus [`Auswahl::wort`], die Anzeige einzelner
//! Bilder aus [`ModellSicht::anzeige`] — zweimal erdacht wird hier
//! nichts.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::lager::{Auswahl, Lager};

/// Fuehre eine Befehlszeile aus und antworte. Unbekanntes ist eine
/// Antwort, nie ein Schweigen — die Hilfe nennt die Grammatik.
pub fn ausfuehren(lager: &Lager, wahl: &mut Auswahl, zeile: &str) -> String {
    let felder: Vec<&str> = zeile.split_whitespace().collect();
    match felder.as_slice() {
        [] | ["hilfe"] => String::from(
            "Modellgriffe:\n  modell liste\n  modell zeigen NAME\n  modell setzen NAME\n",
        ),
        ["modell", "liste"] => {
            if lager.inventar().is_empty() {
                return String::from("keine Modelle im Lager.\n");
            }
            let mut t = String::new();
            for s in lager.inventar() {
                let merke = match wahl.gewaehlt() {
                    Some(g) if g == s.name => " [gewaehlt]",
                    _ => "",
                };
                t.push_str(&format!("{}{merke}\n", s.anzeige()));
            }
            t
        }
        ["modell", "zeigen", name] => match lager.sicht(name) {
            Some(s) => format!("{}\n", s.anzeige()),
            None => String::from("nein: kein Modell dieses Namens im Lager.\n"),
        },
        ["modell", "setzen", name] => match wahl.setzen(lager, name) {
            Ok(()) => match lager.sicht(name) {
                // Dasselbe Wort wie auf der Auswahl-Karte — Paritaet vor Schoenheit.
                Some(s) => format!("gesetzt: {}.\n", s.anzeige()),
                // Nach dem Erfolg kann das Bild nur zwischen den zwei Blicken
                // verschwunden sein — nackter Erfolg, kein Panic.
                None => String::from("gesetzt.\n"),
            },
            Err(f) => format!("nein: {}.\n", f.text()),
        },
        _ => String::from("nein: das ist kein Modellgriff — die Hilfe nennt die Grammatik.\n"),
    }
}
