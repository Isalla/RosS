//! `tafel_stand` — Werkzeug: liest den **Tafel-Stand** von der State-Partition
//! eines Bildes und meldet, was dort liegt (M21-2-B).
//!
//! Nutzung (Host):
//! ```text
//! cargo run -p ross-kernel --example tafel_stand -- \
//!     --bild journal-nvme.img --staat 24582 [--tafel 36] [--boden 68] [--journal]
//! ```
//!
//! Es gilt dieselbe fail-closed-Lesebahn wie im Kernel: Rahmen-Magie, Kopf-
//! Folge, Tafel-Parser (`rossanker`), Journal-Kette (`rossjournal`) — aus
//! Länge oder Endung wird nichts geraten (§17). Der Stand liegt bei
//! `staat + 36`, der Anti-Rollback-Boden bei `staat + 68`, das Journal bei
//! `staat + 3` (64 Sätze à 256 Byte). Ausgabe ist benannt: „kein Stand" ist
//! eine Meldung, keine Täuschung; `--journal` listet die gesicherten Sätze,
//! deren Text „Anker-Tafel" enthält — der Nachweis, dass eine
//! Vertrauensänderung im Journal steht (S-3).
//!
//! Ausgang: 0 wenn Stand (und Boden, falls gemerkt) lesbar sind; 1 bei
//! unlesbarem Stand/Boden; 2 bei unbenutzbarer Angabe.

use rossanker::datei::{boden_lesen, rahmen_lesen, STAND_MAGIE};
use rossanker::tafel::lese_tafel;
use rossblk::{BlockDevice, ImageDisk};
use rossjournal::ablage::{laden, Scheibe};

/// Liest das Bild durch dieselbe Journal-`Scheibe`-Bahn, die auch der Kernel
/// um seine NVMe-Platte legt (nur lesen — das Werkzeug schreibt nichts).
struct BildScheibe<'a>(&'a ImageDisk<'a>);

impl Scheibe for BildScheibe<'_> {
    fn lies(&self, anfang: u64, out: &mut [u8]) -> bool {
        self.0.read_blocks(anfang, out).is_ok()
    }

    fn schreibe(&mut self, _anfang: u64, _daten: &[u8]) -> bool {
        false
    }
}

fn hex_anzeigen(bytes: &[u8]) -> String {
    let mut out = String::new();
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn usage() -> ! {
    eprintln!("Nutzung: tafel_stand --bild BILD --staat LBA [--tafel N] [--boden N] [--journal]");
    std::process::exit(2);
}

fn haupt() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut pfad: Option<String> = None;
    let mut staat: Option<u64> = None;
    let mut tafel_abstand: u64 = 36;
    let mut boden_abstand: u64 = 68;
    let mut will_journal = false;

    let mut i = 0usize;
    while i < args.len() {
        let flag = args[i].as_str();
        if flag == "--journal" {
            will_journal = true;
            i += 1;
            continue;
        }
        let wert = match args.get(i + 1) {
            Some(s) => s.clone(),
            None => usage(),
        };
        let zahl = |text: &str| match text.parse::<u64>() {
            Ok(z) => z,
            Err(_) => {
                eprintln!("STAND: {flag} braucht eine Zahl — '{text}' ist keine.");
                std::process::exit(2)
            }
        };
        match flag {
            "--bild" => pfad = Some(wert),
            "--staat" => staat = Some(zahl(&wert)),
            "--tafel" => tafel_abstand = zahl(&wert),
            "--boden" => boden_abstand = zahl(&wert),
            _ => usage(),
        }
        i += 2;
    }
    let (Some(pfad), Some(staat)) = (pfad, staat) else {
        usage()
    };

    let bytes = match std::fs::read(&pfad) {
        Ok(b) => b,
        Err(f) => {
            eprintln!("STAND: {pfad} nicht lesbar — {f}.");
            return 2;
        }
    };
    let Some(scheibe) = ImageDisk::new(&bytes) else {
        eprintln!("STAND: {pfad} ist kein Bild mit Sektor-Vielfachen.");
        return 2;
    };
    let lies = |lba: u64| -> Option<Vec<u8>> {
        let mut puffer = vec![0u8; 512];
        scheibe.read_blocks(lba, &mut puffer).map(|()| puffer).ok()
    };

    let mut ausgang = 0;

    // 1) Der Boden: was hier je galt.
    let boden = match lies(staat + boden_abstand) {
        None => {
            println!("BODEN: nicht lesbar (außerhalb des Bildes?).");
            None
        }
        Some(puffer) => match boden_lesen(&puffer) {
            Ok(seq) => {
                println!("BODEN: gemerkt seq {seq}.");
                Some(seq)
            }
            Err(rossanker::datei::Rahmenfehler::MagieFremd) => {
                println!("BODEN: keiner gemerkt (nie geschrieben).");
                None
            }
            Err(f) => {
                eprintln!("STAND: Boden unlesbar — {f:?}.");
                ausgang = 1;
                None
            }
        },
    };

    // 2) Der Stand.
    match lies(staat + tafel_abstand) {
        None => {
            eprintln!(
                "STAND: Lesefehler bei LBA {} — kein Stand.",
                staat + tafel_abstand
            );
            ausgang = 1;
        }
        Some(puffer) => match rahmen_lesen(&puffer, STAND_MAGIE) {
            Err(rossanker::datei::Rahmenfehler::MagieFremd) => {
                println!("STAND: kein Stand geschrieben (fremde Magie).");
                if boden.is_some() {
                    eprintln!("STAND: der Boden merkt einen Stand — Rückbau?");
                    ausgang = 1;
                }
            }
            Err(f) => {
                eprintln!("STAND: Stand-Rahmen unlesbar — {f:?}.");
                ausgang = 1;
            }
            Ok((seq, leib)) => match lese_tafel(leib) {
                Err(f) => {
                    eprintln!("STAND: Tafel im Rahmen unlesbar — {f:?}.");
                    ausgang = 1;
                }
                Ok(t) => {
                    if t.seq() != seq {
                        eprintln!(
                            "STAND: Rahmen seq {seq}, Tafel seq {} — Widerspruch.",
                            t.seq()
                        );
                        ausgang = 1;
                    } else {
                        println!(
                            "STAND: seq {} — quorum {} — {} Einträge.",
                            t.seq(),
                            t.quorum(),
                            t.anzahl()
                        );
                        for j in 0..t.anzahl() {
                            if let Some(e) = t.eintrag(j) {
                                println!(
                                    "  [{j}] {} — {} — {}",
                                    e.zweck.as_str(),
                                    hex_anzeigen(&e.schluessel[..]),
                                    if e.ist_gueltig(None) {
                                        "gültig"
                                    } else {
                                        "nicht gültig"
                                    }
                                );
                            }
                        }
                        if let Some(merke) = boden {
                            if seq < merke {
                                eprintln!("STAND: seq {seq} liegt unter dem Boden {merke}.");
                                ausgang = 1;
                            }
                        }
                    }
                }
            },
        },
    }

    // 3) Das Journal (S-3): steht die Vertrauensänderung drin?
    if will_journal {
        let (journal, _) = laden(&BildScheibe(&scheibe), staat + 3, 64);
        let funde: Vec<String> = journal
            .fenster()
            .iter()
            .filter(|s| String::from_utf8_lossy(s.text()).contains("Anker-Tafel"))
            .map(|s| {
                format!(
                    "seq {} — {} — {}",
                    s.seq,
                    hex_anzeigen(&s.fort()),
                    String::from_utf8_lossy(s.text())
                )
            })
            .collect();
        println!(
            "JOURNAL: {} Satz/Sätze — davon {} zu ‚Anker-Tafel'.",
            journal.len(),
            funde.len()
        );
        for f in funde {
            println!("  {f}");
        }
    }
    ausgang
}

fn main() -> std::process::ExitCode {
    match haupt() {
        0 => std::process::ExitCode::SUCCESS,
        1 => std::process::ExitCode::FAILURE,
        _ => std::process::ExitCode::from(2),
    }
}
