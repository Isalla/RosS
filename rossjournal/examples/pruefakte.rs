//! Host-Verifizierer für die signierte Akte (M14-3, S-8) — der Behördenpfad.
//!
//! Liest ein **Akte-Medium** (Rohbild eines Wechselmediums, wie es Ross auf
//! ausdrücklichen Nutzerbefehl exportiert) oder eine Akten-Datei, greift die
//! Akte exakt ab LBA 0 heraus (der Kernel polstert auf Sektorgröße auf) und
//! prüft sie durch **dieselbe** [`rossjournal::akte::pruefe`]-Bahn, die auch
//! der Verifikation im crate zugrunde liegt: Format → Kette (nennt die
//! Bruchstelle) → Signatur → Anker → Kopf-Gleichheit.
//!
//! Ausgabe ist benannt, nie bloß „ok/falsch“: eine abgelehnte Akte nennt ihren
//! Grund (fremde Stelle, Bruchstelle mit Folge-Nummer, unechte Signatur …).
//!
//! Nutzung:
//! ```text
//! pruefakte <bild> [--tafel <datei>] [--anker <hex 64 Ziffern>]
//! ```
//! Anker ist default der aus dem Anlagen-Saamen geleitete Public Key; eine
//! Behörde mit eigenen Schlüsseln setzt ihren Anker explizit hinzu. Mit
//! `--tafel` (M21-2-D) wird die Ankerliste **die Tafel**: nur ihre gültigen,
//! nicht gesperrten `akte`-Einträge gelten, die Konstante setzt nichts; eine
//! Tafel ohne solchen Eintrag beglaubigt nichts (fail-closed). Die Tafel-Datei
//! ist roh (ROSTAF) oder im Stand-/Kandidaten-Rahmen gelesen.
//! Exit: 0 heile Akte, 1 Akte verworfen (Grund genannt), 2 nicht lesbar.

use std::process::ExitCode;

use rossjournal::akte::{self, Aktenfehler};

/// Einen 64-stelligen Hex-Ankerschlüssel deuten — exakt 32 Bytes, sonst keine
/// gültige Angabe (fail-closed: aus Länge oder Nähe wird nicht geraten).
fn anker_aus_hex(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        let hi = (bytes[2 * i] as char).to_digit(16)?;
        let lo = (bytes[2 * i + 1] as char).to_digit(16)?;
        *byte = (hi << 4 | lo) as u8;
    }
    Some(out)
}

fn hex_anzeigen(bytes: &[u8]) -> String {
    let mut s = String::new();
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// Die Ankerliste **aus der Tafel** (M21-2-D): alle gültigen, nicht gesperrten
/// `akte`-Einträge — dieselbe Auslese, die der Kernel-Export prüft
/// (`gaeltiger_anker`, Zweck `akte`). Rohe ROSTAF-Bytes oder der Leib eines
/// Stand- (`ROSSAFV1`) / Kandidaten-Rahmens (`ROSSAFK1`); alles andere ist
/// benannt fremd (fail-closed: es wird nicht aus der Nähe gedeutet).
fn anker_aus_tafel(pfad: &str) -> Result<Vec<[u8; 32]>, String> {
    let datei = std::fs::read(pfad).map_err(|e| format!("{pfad}: {e}"))?;
    // Erst roh versuchen (tafel_bauen --out schreibt ROSTAF), dann als Rahmen;
    // fremde Magie wird nicht gedeutet, sondern benannt.
    let gelesen: Option<&[u8]> = if rossanker::tafel::lese_tafel(&datei).is_ok() {
        Some(datei.as_slice())
    } else {
        rossanker::datei::rahmen_lesen(&datei, rossanker::datei::STAND_MAGIE)
            .or_else(|_| rossanker::datei::rahmen_lesen(&datei, rossanker::datei::KANDIDAT_MAGIE))
            .ok()
            .map(|(_, leib)| leib)
    };
    let Some(bytes) = gelesen else {
        return Err("weder ROSTAF-Tafel noch Stand- oder Kandidaten-Rahmen".into());
    };
    let t = rossanker::tafel::lese_tafel(bytes).map_err(|e| format!("Tafel unlesbar: {e:?}"))?;
    Ok(t.eintraege()
        .filter(|e| e.zweck == rossanker::Zweck::Akte && e.ist_gueltig(None))
        .map(|e| *e.schluessel)
        .collect())
}

fn pruefen(pfad: &str, anker: &[[u8; 32]]) -> u8 {
    let bild = match std::fs::read(pfad) {
        Ok(b) => b,
        Err(f) => {
            eprintln!("PRUEFAKTE: {pfad} nicht lesbar — {f}.");
            return 2;
        }
    };
    // Die Akte liegt ab LBA 0; ihre Größe nennt ihr eigener Kopf. Auf Sektor-
    // größe aufgepolsterte Restbytes des Mediums gehören nicht zur Akte.
    let ganze = match akte::akte_laenge(&bild) {
        Some(len) if len <= bild.len() => &bild[..len],
        Some(_) => {
            eprintln!(
                "PRUEFAKTE: Aktenkopf meldet mehr Bytes als das Bild enthält — abgeschnitten."
            );
            return 1;
        }
        None => {
            eprintln!("PRUEFAKTE: keine Ross-Akte (ROJA) an Bytes 0 — ist das ein Akte-Medium?");
            return 1;
        }
    };
    match akte::pruefe(ganze, anker) {
        Ok(kopf) => {
            println!(
                "PRUEFAKTE: Akte echt — {} Satz/Sätze, seq {}, Signierer {}.",
                kopf.eintraege,
                kopf.kopf.seq,
                hex_anzeigen(&kopf.signer)
            );
            0
        }
        Err(Aktenfehler::Format) => {
            eprintln!("PRUEFAKTE: VERWORFEN — Bytes sind keine wohlgeformte Akte (Magie/Fassung/Kürzung).");
            1
        }
        Err(Aktenfehler::Verkettung(b)) => {
            eprintln!(
                "PRUEFAKTE: VERWORFEN — Verkettung gebrochen bei seq {} ({}).",
                b.bei_seq,
                match b.grund {
                    rossjournal::Bruchgrund::FortGefaelscht => "Fort gefälscht",
                    rossjournal::Bruchgrund::Verkettung => "Verkettung riss",
                    rossjournal::Bruchgrund::Luecke => "Lücke",
                    rossjournal::Bruchgrund::GenesisFalsch => "Genesis falsch",
                    rossjournal::Bruchgrund::KeinSatz => "kein gültiger Satz",
                    rossjournal::Bruchgrund::KopfVerloren => "Kopf verloren",
                }
            );
            1
        }
        Err(Aktenfehler::SignaturFalsch) => {
            eprintln!(
                "PRUEFAKTE: VERWORFEN — Ed25519-Signatur passt nicht (Inhalt oder Kopf gefälscht)."
            );
            1
        }
        Err(Aktenfehler::FremderAnker) => {
            eprintln!("PRUEFAKTE: VERWORFEN — Signierer steht nicht auf der vertrauten Ankerliste (fremde Stelle).");
            1
        }
        Err(Aktenfehler::KopfPasstNicht) => {
            eprintln!("PRUEFAKTE: VERWORFEN — bescheinigter Kopf passt nicht zum Ring.");
            1
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(pfad) = args.first() else {
        eprintln!("Nutzung: pruefakte <bild> [--tafel <datei>] [--anker <hex 64>]");
        return ExitCode::from(2);
    };
    // Anker: default der Anlagen-Anker (aus dem Saamen geleitet); --anker fügt
    // ausdrücklich weitere vertraute Schlüssel hinzu — nie stillschweigend.
    // Mit --tafel (M21-2-D) ist die Liste dagegen **die Tafel**: nur ihre
    // gültigen `akte`-Einträge gelten, die Konstante ist nicht mehr gesetzt;
    // eine Tafel ohne akte-Eintrag beglaubigt nichts (fail-closed).
    let mut anker = vec![akte::anker_der_anlage()];
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--anker" {
            let Some(hex) = args.get(i + 1) else {
                eprintln!("PRUEFAKTE: --anker braucht 64 Hex-Ziffern.");
                return ExitCode::from(2);
            };
            match anker_aus_hex(hex) {
                Some(k) => anker.push(k),
                None => {
                    eprintln!("PRUEFAKTE: Anker-Angabe ungültig (exakt 64 Hex-Ziffern erwartet).");
                    return ExitCode::from(2);
                }
            }
            i += 2;
        } else if args[i] == "--tafel" {
            let Some(datei) = args.get(i + 1) else {
                eprintln!("PRUEFAKTE: --tafel braucht eine Dateipfad.");
                return ExitCode::from(2);
            };
            match anker_aus_tafel(datei) {
                Ok(liste) => {
                    anker = liste;
                    if anker.is_empty() {
                        eprintln!(
                            "PRUEFAKTE: Tafel ohne gueltigen akte-Anker — nichts wird beglaubigt (fail-closed)."
                        );
                        return ExitCode::from(1);
                    }
                }
                Err(grund) => {
                    eprintln!("PRUEFAKTE: Tafel unbrauchbar — {grund}.");
                    return ExitCode::from(2);
                }
            }
            i += 2;
        } else {
            eprintln!("PRUEFAKTE: unbekanntes Argument '{}'.", args[i]);
            return ExitCode::from(2);
        }
    }
    ExitCode::from(pruefen(pfad, &anker))
}
