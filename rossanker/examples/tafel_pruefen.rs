//! `tafel_pruefen` — Werkzeug: prüft eine **gerahmte** Tafel (M21-2-B).
//!
//! Nutzung (Host):
//! ```text
//! cargo run -p rossanker --example tafel_pruefen -- \
//!     --datei stand.bin --rolle stand [--gegen rossanker/fixtures/starttafel.bin]
//! ```
//!
//! `--rolle` bestimmt die Magie, die der Rahmen tragen muss (`stand` =
//! `ROSSAFV1` vom Standgebiet, `kandidat` = `ROSSAFK1` vom Wechselmedium).
//! Das Werkzeug entscheidet nichts über Vertrauen: es liest Rahmen und Tafel
//! mit denselben fail-closed-Parseiern wie der Kernel und — mit `--gegen` —
//! dieselbe Wechsel-Regel. Ausgang 0 heißt: Rahmen paßt, Tafel lesbar, `seq`
//! von Kopf und Tafel einig; mit `--gegen` zusätzlich: der Wechsel gilt gegen
//! die alte Tafel. Eine Abweichung wird benannt.

use rossanker::datei::{rahmen_lesen, KANDIDAT_MAGIE, STAND_MAGIE};
use rossanker::tafel::{lese_tafel, tausch_pruefen};

fn usage() -> ! {
    eprintln!(
        "Nutzung: tafel_pruefen --datei RAHMENDATEI --rolle stand|kandidat \
         [--gegen ALTTAFEL.bin]"
    );
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut datei: Option<String> = None;
    let mut rolle: Option<String> = None;
    let mut gegen: Option<String> = None;

    let mut i = 0usize;
    while i < args.len() {
        let flag = args[i].as_str();
        let wert = match args.get(i + 1) {
            Some(s) => s.clone(),
            None => usage(),
        };
        match flag {
            "--datei" => datei = Some(wert),
            "--rolle" => rolle = Some(wert),
            "--gegen" => gegen = Some(wert),
            _ => usage(),
        }
        i += 2;
    }
    let (Some(pfad), Some(rolle)) = (datei, rolle) else {
        usage()
    };
    let magie = match rolle.as_str() {
        "stand" => STAND_MAGIE,
        "kandidat" => KANDIDAT_MAGIE,
        _ => {
            eprintln!("Fehler: Rolle {rolle:?} unbekannt (stand|kandidat).");
            usage()
        }
    };

    let bytes = match std::fs::read(&pfad) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("PRUEFUNG: {pfad:?} nicht lesbar — {e}.");
            std::process::exit(1)
        }
    };
    let (seq, leib) = match rahmen_lesen(&bytes, magie) {
        Ok(v) => v,
        Err(f) => {
            eprintln!("PRUEFUNG: Rahmen in {pfad:?} verworfen — {f:?}.");
            std::process::exit(1)
        }
    };
    let t = match lese_tafel(leib) {
        Ok(t) => t,
        Err(f) => {
            eprintln!("PRUEFUNG: Tafel im Rahmen unlesbar — {f:?}.");
            std::process::exit(1)
        }
    };
    if t.seq() != seq {
        eprintln!(
            "PRUEFUNG: Rahmen nennt seq {seq}, die Tafel darin seq {} — Widerspruch.",
            t.seq()
        );
        std::process::exit(1);
    }
    println!(
        "PRUEFUNG: {rolle} — seq {} — quorum {} — {} Einträge (Rahmen und Tafel einig).",
        t.seq(),
        t.quorum(),
        t.anzahl()
    );
    for j in 0..t.anzahl() {
        if let Some(e) = t.eintrag(j) {
            let hex: String = e.schluessel.iter().map(|b| format!("{b:02x}")).collect();
            let status = if e.ist_gueltig(None) {
                "gültig"
            } else {
                "nicht gültig"
            };
            let spur = if e.quorumfahig { ", quorumfähig" } else { "" };
            println!("  [{j}] {} — {hex} — {status}{spur}", e.zweck.as_str());
        }
    }
    if let Some(pfad) = gegen {
        let alt_bytes = match std::fs::read(&pfad) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("PRUEFUNG: Alttafel {pfad:?} nicht lesbar — {e}.");
                std::process::exit(1)
            }
        };
        let alt = match lese_tafel(&alt_bytes) {
            Ok(t) => t,
            Err(f) => {
                eprintln!("PRUEFUNG: Alttafel unlesbar — {f:?}.");
                std::process::exit(1)
            }
        };
        match tausch_pruefen(&t, &alt, None) {
            Ok(gezahlt) => println!(
                "PRUEFUNG: Wechsel gilt — Quorum {gezahlt} gegen seq {} (Schwelle {}).",
                alt.seq(),
                alt.quorum()
            ),
            Err(f) => {
                eprintln!("PRUEFUNG: Wechsel gilt nicht — {f:?}.");
                std::process::exit(1)
            }
        }
    }
}
