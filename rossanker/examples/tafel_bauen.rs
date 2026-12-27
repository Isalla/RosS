//! `tafel_bauen` — Werkzeug: erzeugt eine signierte Anker-Tafel (ROSTAF).
//!
//! Nutzung (Host):
//! ```text
//! cargo run -p rossanker --example tafel_bauen -- \
//!     --seq 1 --n 1 --out rossanker/fixtures/starttafel.bin \
//!     --anker-text "Ross Verlagsschluessel M13":update \
//!     --anker-text "Ross M21 Tafelverwaltung Platzhalter":tafel
//! ```
//!
//! Jeder `--anker`/`--anker-text` ist ein Eintrag: Saame (hex 32 Byte oder
//! Text — dann `sha256(text)`, dieselbe Ableitung wie `scripts/ed25519.py`)
//! und Zweck (`update|modul|akte|pruefung|tafel`). Alle `tafel`-Anker
//! unterschreiben die fertige Tafel (Genesis gegen die eigene Grundmenge).
//! Das Werkzeug **prüft sein Ergebnis** mit `lese_tafel` + `genesis_pruefen`
//! — gebaut hat es trotzdem, was ihm aufgetragen wurde; die Gegenprobe ist
//! der fail-closed-Parser, nicht der Erzeuger.

use rossanker::tafel::{eintrag_von, genesis_pruefen, lese_tafel, tafel_bauen, Eintragbau};
use rossanker::Zweck;
use rosslib::ed25519::{self, SecretKey};

fn zweck_aus_text(s: &str) -> Option<Zweck> {
    Some(match s {
        "update" => Zweck::Update,
        "modul" => Zweck::Modul,
        "akte" => Zweck::Akte,
        "pruefung" => Zweck::Pruefung,
        "tafel" => Zweck::Tafel,
        _ => return None,
    })
}

fn saame_aus_hex(s: &str) -> Option<SecretKey> {
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut k = [0u8; 32];
    for (i, byte) in k.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(k)
}

/// Ein `--anker`-Wert: `<saame>:<zweck>` (Text oder hex).
fn zerlege(wert: &str) -> Option<(SecretKey, Zweck)> {
    let (saame, zweck) = wert.rsplit_once(':')?;
    let zweck = zweck_aus_text(zweck)?;
    let saame = saame_aus_hex(saame).unwrap_or_else(|| rosslib::sha::sha256(saame.as_bytes()));
    Some((saame, zweck))
}

fn usage() -> ! {
    eprintln!(
        "Nutzung: tafel_bauen --seq N --n SCHWELLE --out DATEI \
         (--anker SAAME-HEX:ZWECK | --anker-text TEXT:ZWECK)+\n\
         ZWECK in: update|modul|akte|pruefung|tafel — alle tafel-Anker unterschreiben."
    );
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut seq: u64 = 1;
    let mut n: u16 = 0;
    let mut out: Option<String> = None;
    let mut anker: Vec<(SecretKey, Zweck)> = Vec::new();

    /// Holt den Wert hinter einem Flag; ohne Wert: Nutzung.
    fn wert(args: &[String], i: usize) -> String {
        match args.get(i) {
            Some(s) => s.clone(),
            None => {
                eprintln!("Fehler: Flag ohne Wert.");
                usage()
            }
        }
    }

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--seq" => {
                i += 1;
                let s = wert(&args, i);
                match s.parse() {
                    Ok(v) => seq = v,
                    Err(_) => usage(),
                }
            }
            "--n" => {
                i += 1;
                let s = wert(&args, i);
                match s.parse() {
                    Ok(v) => n = v,
                    Err(_) => usage(),
                }
            }
            "--out" => {
                i += 1;
                out = Some(wert(&args, i));
            }
            "--anker" | "--anker-text" => {
                i += 1;
                let s = wert(&args, i);
                match zerlege(&s) {
                    Some(p) => anker.push(p),
                    None => {
                        eprintln!("Fehler: {s:?} — erwartet SAAME:ZWECK (ZWECK s. Nutzung).");
                        usage()
                    }
                }
            }
            _ => usage(),
        }
        i += 1;
    }
    if anker.is_empty() {
        eprintln!("Fehler: kein Anker angegeben.");
        usage();
    }
    let eintraege: Vec<Eintragbau> = anker
        .iter()
        .map(|(s, z)| eintrag_von(s, *z, *z == Zweck::Tafel))
        .collect();
    let unten: Vec<(&SecretKey, usize)> = anker
        .iter()
        .enumerate()
        .filter(|(_, (_, z))| *z == Zweck::Tafel)
        .map(|(j, (s, _))| (s, j))
        .collect();
    if unten.is_empty() {
        eprintln!("Fehler: ohne tafel-Anker kann niemand die Tafel unterschreiben.");
        std::process::exit(1);
    }
    let bytes = tafel_bauen(
        &eintraege,
        seq,
        if n == 0 { unten.len() as u16 } else { n },
        &unten,
    );

    // Gegenprobe: der fail-closed-Parser muss das Gebaute wiedererkennen,
    // und die Genesis muss gegen die eigne (tafel-)Grundmenge gelten.
    let t = match lese_tafel(&bytes) {
        Ok(t) => t,
        Err(f) => {
            eprintln!("Fehler: erzeugte Tafel unlesbar — {f:?}.");
            std::process::exit(1);
        }
    };
    let vertraut: Vec<[u8; 32]> = unten.iter().map(|(s, _)| ed25519::public_key(s)).collect();
    let noetig = if n == 0 { unten.len() as u16 } else { n };
    if let Err(f) = genesis_pruefen(&t, &vertraut, noetig, None) {
        eprintln!("Fehler: Genesis gilt nicht — {f:?}.");
        std::process::exit(1);
    }
    println!(
        "Tafel: seq {} — quorum {} — {} Einträge, Genesis gilt ({} Signatoren).",
        t.seq(),
        t.quorum(),
        t.anzahl(),
        unten.len()
    );
    for j in 0..t.anzahl() {
        if let Some(e) = t.eintrag(j) {
            let hex: String = e.schluessel.iter().map(|b| format!("{b:02x}")).collect();
            println!("  [{j}] {} — {}", e.zweck.as_str(), hex);
        }
    }
    if let Some(pfad) = out {
        std::fs::write(&pfad, &bytes).expect("Ausgabe schreibbar");
        println!("geschrieben: {pfad} ({} Byte)", bytes.len());
    }
}
