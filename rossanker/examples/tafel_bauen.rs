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
//! Ein **Wechsel-Kandidat** (M21-2-B) ist dasselbe Werkzeug mit hoherer Folge
//! und Gegenstueck der alten Tafel; `--rahmen` legt zusaetzlich den
//! Kandidaten-Rahmen (`ROSSAFK1`) fuer das Wechselmedium ab:
//!
//! ```text
//! cargo run -p rossanker --example tafel_bauen -- \
//!     --seq 2 --n 1 --gegen rossanker/fixtures/starttafel.bin \
//!     --out kandidat.bin --rahmen kandidat.rahm \
//!     --anker-text "Ross Verlagsschluessel M13":update \
//!     --anker-text "Ross M21 Fremdanker Probe":modul \
//!     --anker-text "Ross M21 Tafelverwaltung Platzhalter":tafel
//! ```
//!
//! Ein **Widerruf** (M15-3) schreibt denselben Anker mit Sperrflag: `--sperre`
//! nennt den Saamen (wie bei `--anker`, ohne `:ZWECK`); der Eintrag bleibt auf
//! der Tafel, seine Geltung endet — „fruhere Freigaben gelten fur neue Starts
//! nicht mehr" (docs/33):
//!
//! ```text
//! cargo run -p rossanker --example tafel_bauen -- \
//!     --seq 3 --n 1 --gegen kandidat.bin \
//!     --out nachfolger.bin --rahmen nachfolger.rahm \
//!     --anker-text "Ross Verlagsschluessel M13":update \
//!     --anker-text "Ross M21 Fremdanker Probe":modul \
//!     --sperre "Ross M21 Fremdanker Probe" \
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

use rossanker::datei;
use rossanker::tafel::{
    eintrag_von, genesis_pruefen, lese_tafel, tafel_bauen, tausch_pruefen, Eintragbau,
};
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
         [--gegen ALTTAFEL.bin] (ab seq 2 nötig) [--rahmen KANDIDAT.RAHM]\n\
         [--sperre SAAME] (widerruft diesen Anker — Eintrag bleibt, Geltung endet)\n\
         ZWECK in: update|modul|akte|pruefung|tafel — alle tafel-Anker unterschreiben."
    );
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut seq: u64 = 1;
    let mut n: u16 = 0;
    let mut out: Option<String> = None;
    let mut gegen: Option<String> = None;
    let mut rahmen: Option<String> = None;
    let mut anker: Vec<(SecretKey, Zweck)> = Vec::new();
    // Widerrufene Saamen (M15-3): oeffentliche Schluessel, deren Eintrag mit
    // Sperrflag geschrieben wird. Saame wie bei `--anker` (Text oder hex).
    let mut sperren: Vec<[u8; 32]> = Vec::new();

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
            "--gegen" => {
                i += 1;
                gegen = Some(wert(&args, i));
            }
            "--rahmen" => {
                i += 1;
                rahmen = Some(wert(&args, i));
            }
            "--sperre" => {
                i += 1;
                let s = wert(&args, i);
                let saame = saame_aus_hex(&s).unwrap_or_else(|| rosslib::sha::sha256(s.as_bytes()));
                sperren.push(ed25519::public_key(&saame));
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
    let ist_gesperrt = |s: &SecretKey| sperren.contains(&ed25519::public_key(s));
    let eintraege: Vec<Eintragbau> = anker
        .iter()
        .map(|(s, z)| {
            let mut e = eintrag_von(s, *z, *z == Zweck::Tafel);
            // Widerruf (M15-3): der Eintrag bleibt sichtbar, die Geltung endet.
            e.gesperrt = ist_gesperrt(s);
            e
        })
        .collect();
    let unten: Vec<(&SecretKey, usize)> = anker
        .iter()
        .enumerate()
        .filter(|(_, (_, z))| *z == Zweck::Tafel)
        // Ein widerrufener Verwaltungs-Anker unterschreibt nichts mehr —
        // ohne gültigen tafel-Anker bleibt nur die Fail-closed-Meldung unten.
        .filter(|(_, (s, _))| !ist_gesperrt(s))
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

    // Ausgabe zuerst: gebaut ist, was aufgetragen wurde — auch ein Kandidat,
    // den die Gegenprobe nicht gelten lässt (den braucht der Absage-Beweis).
    if let Some(pfad) = &out {
        std::fs::write(pfad, &bytes).expect("Ausgabe schreibbar");
        println!("geschrieben: {pfad} ({} Byte)", bytes.len());
    }
    if let Some(pfad) = &rahmen {
        // Wechselmedium-Rahmen (ROSSAFK1): derselbe Leib, vom Kernel per LBA
        // 2048 gelesen. Der Rahmen entscheidet nichts — er trägt nur Bytes.
        let gerahmt = datei::rahmen_bauen(datei::KANDIDAT_MAGIE, seq, &bytes);
        std::fs::write(pfad, &gerahmt).expect("Rahmen-Ausgabe schreibbar");
        println!(
            "geschrieben: {pfad} ({} Byte, Kandidaten-Rahmen seq {seq})",
            gerahmt.len()
        );
    }

    // Gegenprobe: der fail-closed-Parser muss das Gebaute wiedererkennen;
    // seq 1 gilt gegen die eigene Grundmenge (Genesis), seq > 2 nur gegen
    // die alte Tafel (`--gegen`) — dieselbe Regel, die der Kernel prüft.
    let t = match lese_tafel(&bytes) {
        Ok(t) => t,
        Err(f) => {
            eprintln!("Fehler: erzeugte Tafel unlesbar — {f:?}.");
            std::process::exit(1);
        }
    };
    let vertraut: Vec<[u8; 32]> = unten.iter().map(|(s, _)| ed25519::public_key(s)).collect();
    let noetig = if n == 0 { unten.len() as u16 } else { n };
    let gilt;
    let wort;
    if seq == 1 {
        match genesis_pruefen(&t, &vertraut, noetig, None) {
            Ok(gezahlt) => {
                gilt = true;
                wort = format!("Genesis gilt ({gezahlt} Signatoren)");
            }
            Err(f) => {
                gilt = false;
                wort = format!("Genesis gilt nicht — {f:?}");
            }
        }
    } else {
        match &gegen {
            Some(pfad) => {
                let alt_bytes = std::fs::read(pfad).expect("Alttafel lesbar");
                match lese_tafel(&alt_bytes) {
                    Err(f) => {
                        eprintln!("Fehler: Alttafel {pfad:?} unlesbar — {f:?}.");
                        std::process::exit(1);
                    }
                    Ok(alt) => match tausch_pruefen(&t, &alt, None) {
                        Ok(gezahlt) => {
                            gilt = true;
                            wort = format!(
                                "Wechsel gilt — Quorum {gezahlt} gegen seq {} (Schwelle {})",
                                alt.seq(),
                                alt.quorum()
                            );
                        }
                        Err(f) => {
                            gilt = false;
                            wort = format!("Wechsel gilt nicht — {f:?}");
                        }
                    },
                }
            }
            None => {
                eprintln!(
                    "Fehler: seq {seq} ist kein Genesis-Stand — --gegen ALTTAFEL fehlt, \
                     also kann nichts gegengeprüft werden."
                );
                std::process::exit(1);
            }
        }
    }
    println!(
        "Tafel: seq {} — quorum {} — {} Einträge — {wort}.",
        t.seq(),
        t.quorum(),
        t.anzahl()
    );
    for j in 0..t.anzahl() {
        if let Some(e) = t.eintrag(j) {
            let hex: String = e.schluessel.iter().map(|b| format!("{b:02x}")).collect();
            let sperr = if e.gesperrt { " (gesperrt)" } else { "" };
            println!("  [{j}] {} — {hex}{sperr}", e.zweck.as_str());
        }
    }
    if !gilt {
        std::process::exit(1);
    }
}
