//! Das CLI-Gegenstueck (§18): dieselben Paketgriffe, die der Desktop per
//! Rechtsklick und Dialog tut, als Zeilen fuer die Konsole.
//!
//! Kein eigener Wille: jeder Befehl ruft genau eine Operation aus
//! [`crate::verwaltung`] und gibt ihr Ergebnis als Zeile zurueck — Erfolg
//! nackten Text, jede Ablehnung mit vorangestelltem `nein:` und dem
//! gleichen lesbaren Grund, den der Desktop-Knote zeigt. Darum kann die
//! Abnahme kopflos erfolgen, ohne dass ihr eine Regel fehlt.

use alloc::format;
use alloc::string::String;

use crate::konsent::Antwort;
use crate::verwaltung::{verwalt_text, PaketStatus, Verwaltung};

/// Fuere eine Befehlszeile aus und antworte. Unbekanntes ist eine
/// Antwort, nie ein Schweigen — die Hilfe nennt die Grammatik.
pub fn ausfuehren(v: &mut Verwaltung, zeile: &str) -> String {
    let felder: alloc::vec::Vec<&str> = zeile.split_whitespace().collect();
    match felder.as_slice() {
        [] | ["hilfe"] => hilfe(),
        ["paket", "liste"] => {
            let inventar = v.inventar();
            if inventar.is_empty() {
                return String::from("keine Pakete im Vorrat.\n");
            }
            let mut t = String::new();
            for s in inventar {
                let status = match s.status {
                    PaketStatus::Installiert => "installiert",
                    PaketStatus::Verfuegbar => "verfuegbar",
                };
                t.push_str(&format!(
                    "{} {} von {} [{}] {status}\n",
                    s.name, s.version, s.hersteller, s.klasse
                ));
            }
            t
        }
        ["paket", "zeigen", name] => match v.angebot(name) {
            Some(a) => format!("{}\n", a.anzeige()),
            None => String::from("nein: kein Paket dieses Namens im Vorrat.\n"),
        },
        ["paket", "installieren", name] => match v.installieren(name) {
            Ok(a) => format!("installiert: {} — Konsent ausstehend (§17).\n", a.anzeige()),
            Err(f) => format!("nein: {}.\n", verwalt_text(&f)),
        },
        ["paket", "entfernen", name] => match v.entfernen(name) {
            Ok(rosslib::Deinstall::Allowed) => format!("entfernt: {name}.\n"),
            Ok(rosslib::Deinstall::AllowedWithWarning) => {
                format!("entfernt: {name} — Abhaengungen beachten.\n")
            }
            Ok(rosslib::Deinstall::RefusedProtected) => {
                unreachable!("die Huelle lehnt Geschuetztes vorher ab")
            }
            Err(f) => format!("nein: {}.\n", verwalt_text(&f)),
        },
        ["konsent", name, antwort] => match Antwort::aus_text(antwort) {
            Some(a) => match v.konsent(name, a) {
                Ok(_) => match a {
                    Antwort::Ja => format!("Konsent erteilt — {name} ist startbereit.\n"),
                    Antwort::Nein => format!("Konsent verweigert — {name} bleibt zu.\n"),
                },
                Err(f) => format!("nein: {}.\n", verwalt_text(&f)),
            },
            None => format!("nein: Antwort ist ja oder nein, nicht {antwort:?}.\n"),
        },
        _ => hilfe(),
    }
}

fn hilfe() -> String {
    String::from(
        "Befehle:\n\
         \x20 paket liste\n\
         \x20 paket zeigen NAME\n\
         \x20 paket installieren NAME\n\
         \x20 paket entfernen NAME\n\
         \x20 konsent NAME ja|nein\n",
    )
}
