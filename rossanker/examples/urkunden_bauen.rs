//! Baut ein **Urkunden-Bündel** (M21-2-C) zu einem Paket: die Gegenprüfung
//! reist als Sidecar (`urkunden.rpk`) neben dem Paket — gebunden wird nicht
//! per Name, sondern per SHA-256-Digest der Paket-Bytes (§17).
//!
//! Jede Urkunde unterschreibt ein Prüfer-Saame über
//! `(Paket-Digest, Zweck, Zeit)` — mit echter Ed25519 aus `rosslib`, damit
//! der Kernel später genau dieselbe Kette prüft, die hier gebaut wurde
//! (Zweit-Implementierung, wie `tafel_bauen`). Ein Bündel ist keine
//! Vertrauensquelle: es enthält nur Zeugnisse, die die Tafel bestätigen muss.
//!
//! Nutzung:
//! ```text
//! urkunden_bauen --paket DATEI --out DATEI [--zweck modulpflicht] [--zeit N]
//!                (--pruefer SAAME-HEX | --pruefer-text TEXT)+
//! ```
//! Der Saame ist hex (32 Byte) oder Text (abgeleitet als SHA-256 des Textes —
//! dieselbe Probe-Ableitung wie `tafel_bauen --anker-text`).

use rossanker::urkunde::{buendel_bauen, urkunde_bauen, BUENDEL_MAGIE};
use rossanker::Zweck;
use rosslib::ed25519::SecretKey;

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

fn usage() -> ! {
    eprintln!(
        "Nutzung: urkunden_bauen --paket DATEI --out DATEI [--zweck update|modul|akte|pruefung|tafel] [--zeit N]\n\
                       (--pruefer SAAME-HEX | --pruefer-text TEXT)+\n\
         Zweck der Urkunde ist die Pflicht des Paket-Autors (default: modul)."
    );
    std::process::exit(2);
}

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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut paket: Option<String> = None;
    let mut out: Option<String> = None;
    let mut zweck = Zweck::Modul;
    let mut zeit: u64 = 0;
    let mut pruefer: Vec<SecretKey> = Vec::new();

    let mut i = 0usize;
    while i < args.len() {
        let flag = args[i].as_str();
        i += 1;
        let wert = match args.get(i) {
            Some(s) => s.clone(),
            None => usage(),
        };
        match flag {
            "--paket" => paket = Some(wert),
            "--out" => out = Some(wert),
            "--zweck" => match zweck_aus_text(&wert) {
                Some(z) => zweck = z,
                None => usage(),
            },
            "--zeit" => match wert.parse::<u64>() {
                Ok(v) => zeit = v,
                Err(_) => usage(),
            },
            "--pruefer" => {
                let saame =
                    saame_aus_hex(&wert).unwrap_or_else(|| rosslib::sha::sha256(wert.as_bytes()));
                pruefer.push(saame);
            }
            "--pruefer-text" => pruefer.push(rosslib::sha::sha256(wert.as_bytes())),
            _ => usage(),
        }
        i += 1;
    }

    let (Some(paket), Some(out)) = (paket, out) else {
        usage()
    };
    if pruefer.is_empty() {
        eprintln!("Fehler: kein Pruefer-Saame — ein Buendel ohne Urkunde ist keine Beilage.");
        usage();
    }

    let bytes = match std::fs::read(&paket) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Fehler: {paket} nicht lesbar: {e}");
            std::process::exit(1);
        }
    };
    let digest = rosslib::sha::sha256(&bytes);
    let urkunden: Vec<Vec<u8>> = pruefer
        .iter()
        .map(|saame| urkunde_bauen(saame, &digest, zweck, zeit))
        .collect();
    let rahmen = match buendel_bauen(&urkunden) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Fehler: Buendel nicht gebaut: {e:?}");
            std::process::exit(1);
        }
    };
    if let Err(e) = std::fs::write(&out, &rahmen) {
        eprintln!("Fehler: {out} nicht geschrieben: {e}");
        std::process::exit(1);
    }
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    println!(
        "geschrieben: {out} ({} Byte, Rahmen {}, {} Urkunde(n), Digest {hex})",
        rahmen.len(),
        std::str::from_utf8(BUENDEL_MAGIE).unwrap_or("?"),
        urkunden.len()
    );
    for u in &urkunden {
        // Der Schluessel steht in der Urkunde bei Offset 48 (32 Byte).
        let pub_key: String = u[48..80].iter().map(|b| format!("{b:02x}")).collect();
        println!("  Pruefer-Schluessel: {pub_key}");
    }
}
