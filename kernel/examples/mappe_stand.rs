//! `mappe_stand` — Werkzeug: liest den **Stand der Mappe** (M16-0/M16-1) von
//! der State-Partition eines Bildes und meldet, was dort liegt.
//!
//! Nutzung (Host):
//! ```text
//! cargo run -p ross-kernel --example mappe_stand -- \
//!     --bild journal-nvme.img --staat 24582 [--liste] [--akteur NAME]
//! ```
//!
//! Es gilt dieselbe fail-closed-Lesebahn wie im Kernel: Magie, Fassung, CRC,
//! Null-Reservat, beide Verzeichniskopien — aus Länge oder Endung wird nichts
//! geraten (§17). Der Wächter lebt im Kernel, nicht auf der Scheibe; diese
//! Ausgabe meldet deshalb, was die Scheibe hergibt: Verzeichnisfolge, Sätze,
//! Datenverbrauch, die Sperrliste (die der Sturm als Auto-Sperre füllt) und
//! auf Wunsch jede Datei einzeln.
//!
//! Ausgang: 0 wenn die Mappe lesbar ist (oder nie geschrieben wurde — eine
//! benannte Aussage, keine Täuschung); 1 bei unlesbarem Stand; 2 bei
//! unbenutzbarer Angabe.

use rossblk::{BlockDevice, ImageDisk};
use rossmappe::mappe::{Fehler, Mappe, VERZ_A_ABSTAND, VERZ_B_ABSTAND};
use rossrecovery::sperren::{Sperren, SPERR_LBA_ABSTAND};

fn nutzen() -> ! {
    eprintln!(
        "Nutzung: mappe_stand --bild BILD --staat STAAT [--liste] [--akteur NAME] \
         [--sperrliste ABSTAND]"
    );
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut bild = None;
    let mut staat: Option<u64> = None;
    let mut liste = false;
    let mut akteur: Option<String> = None;
    let mut sperr_abstand = SPERR_LBA_ABSTAND;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--bild" => {
                i += 1;
                bild = args.get(i).cloned();
            }
            "--staat" => {
                i += 1;
                staat = args.get(i).and_then(|x| x.parse().ok());
            }
            "--liste" => liste = true,
            "--akteur" => {
                i += 1;
                akteur = args.get(i).cloned();
            }
            "--sperrliste" => {
                i += 1;
                match args.get(i).and_then(|x| x.parse::<u64>().ok()) {
                    Some(w) => sperr_abstand = w,
                    None => nutzen(),
                }
            }
            _ => nutzen(),
        }
        i += 1;
    }
    let (Some(pfad), Some(anfang)) = (bild, staat) else {
        nutzen()
    };
    let bytes = match std::fs::read(&pfad) {
        Ok(b) => b,
        Err(f) => {
            eprintln!("STAND: {pfad} nicht lesbar — {f}.");
            std::process::exit(2);
        }
    };
    let Some(scheibe) = ImageDisk::new(&bytes) else {
        eprintln!("STAND: {pfad} ist kein Bild mit Sektor-Vielfachen.");
        std::process::exit(2);
    };
    println!(
        "Bild {pfad}: {} LBA a {} Byte — Mappe bei Staat {anfang} \
         (Verz A +{VERZ_A_ABSTAND}, Verz B +{VERZ_B_ABSTAND}).",
        scheibe.block_count(),
        scheibe.block_size()
    );

    // Die Sperrliste zuerst: der Sturm des Wächters legt Namen hier ab — ihr
    // Stand ist der Beweis, dass eine Auto-Sperre den Boot überlebt (S-3).
    match Sperren::lies(&scheibe, anfang + sperr_abstand) {
        Ok(Some(l)) if l.anzahl() > 0 => {
            println!(
                "SPERRliste: {} Name(s): {}.",
                l.anzahl(),
                l.namen().join(", ")
            );
            if let Some(n) = &akteur {
                if l.ist_gesperrt(n) {
                    println!("AKTEUR {n}: gesperrt — schreibt erst nach Verwaltungstat.");
                } else {
                    println!("AKTEUR {n}: nicht gesperrt.");
                }
            }
        }
        Ok(Some(_)) => println!("SPERRliste: leer."),
        Ok(None) => println!("SPERRliste: keine geschrieben (Null-Grund)."),
        Err(f) => println!("SPERRliste: unlesbar ({f:?}) — der Rescue ist am Zug."),
    }

    // Dasselbe Öffnen wie im Kernel — inklusive der benannten Absage.
    let mut dev = scheibe;
    let m = match Mappe::oeffnen(&mut dev, anfang) {
        Ok(m) => m,
        Err(Fehler::Unformatiert) => {
            println!(
                "MAPPE: {} — hier liegt (noch) keine Mappe (keine Taeuschung).",
                Fehler::Unformatiert.grund()
            );
            return;
        }
        Err(f) => {
            println!("MAPPE: {} — Rescue ist am Zug, nie Raten.", f.grund());
            std::process::exit(1);
        }
    };
    let (folge, lbas, saetze) = m.stand();
    println!(
        "MAPPE: folgt={folge} daten={} KiB saetze={saetze} — lesbar (CRC gepueft).",
        u64::from(lbas) * 512 / 1024
    );
    // Das Köderfeld (M16-2/S-6): die Kennzeichnung sitzt im Satz hinter der
    // CRC — was hier steht, wurde gelesen, nicht geraten.
    println!(
        "KOEDERFELD: {} Lockvogel/Lockvoegel auf der Scheibe.",
        m.zehle_koeder()
    );
    if liste {
        for info in m.liste() {
            println!(
                "  DATEI {:<24} urheber={:<16} {} Byte (Folge {}){}",
                info.name,
                info.urheber,
                info.laenge,
                info.folge,
                if info.koeder { " [KOEDER]" } else { "" }
            );
        }
        // Der erste Satz wird zusätzlich durchgelesen: die Daten-LBAs müssen
        // zur Pruefsumme des Verzeichnisses passen (kein stilles „lesbar").
        if let Some(erste) = m.liste().first() {
            match m.lies(&erste.name) {
                Ok((_, daten)) => println!(
                    "  LESEPROBE {}: {} Byte gelesen, Prueflauf ok.",
                    erste.name,
                    daten.len()
                ),
                Err(f) => {
                    println!(
                        "  LESEPROBE {}: FEHLER {} — Bild weicht ab.",
                        erste.name,
                        f.grund()
                    );
                    std::process::exit(1);
                }
            }
        }
    }
}
