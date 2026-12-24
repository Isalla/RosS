//! Vorführung: `cargo run --example blob -- tests/gast_blob.bin`
//! dekodiert den Blob Seite für Seite und malt ihn symbolisch durch.

use ross_orakel::decoder;
use ross_orakel::gast::{self, Gebiet, Gebiete};
use std::env::args;

fn main() {
    let pfad = args().nth(1).expect("Pfad zum Gast-Blob fehlt");
    let code = std::fs::read(&pfad).expect("Blob nicht lesbar");
    println!("— Instruktionen —");
    let mut i = 0usize;
    while i < code.len() {
        match decoder::dekode(&code[i..]) {
            Some(b) => {
                let bytes = &code[i..i + b.laenge];
                println!(
                    "{i:5}: {:30} {:?}",
                    bytes
                        .iter()
                        .map(|w| format!("{w:02X}"))
                        .collect::<Vec<_>>()
                        .join(" "),
                    b.semantik
                );
                i += b.laenge;
                if matches!(b.semantik, decoder::Semantik::Halt) {
                    break; // hinter dem Halt liegt nur noch Ton-Stoff.
                }
            }
            None => {
                println!("{i:5}: {:02X}  (unvollständig/unbekannt)", code[i]);
                i += 1;
            }
        }
    }
    const BILD_ABSTAND: u64 = 2 * 0x20_0000;
    const BILD_GROESSE: u64 = 640 * 512 * 4;
    let geb = Gebiete {
        fenster: Gebiet {
            anfang: 0x1000_0000,
            groesse: 0x1000,
        },
        bild: Gebiet {
            anfang: 0x1000_0000 + BILD_ABSTAND,
            groesse: BILD_GROESSE,
        },
        // M6-3: die eigenen Seiten des Gasts — Ringe und Briefe ab 0x5C00.
        daten: Some(Gebiet {
            anfang: 0x5C00,
            groesse: 0x1400,
        }),
        geraet: Some(Gebiet {
            anfang: 0xE000_0000,
            groesse: 0x240,
        }),
        vorbelegt: &[(40, 0x1000_0000 + BILD_ABSTAND)],
    };
    if args().any(|a| a == "--verfolge") {
        // Handbreiter Trace: die ersten Schritte mit Registern.
        let mut lauf = gast::Laufer::neu(&code, geb);
        while lauf.ip < code.len() as u64 {
            let rest = &code[lauf.ip as usize..];
            let Some(b) = decoder::dekode(rest) else {
                break;
            };
            println!(
                "ip {:4} r10={:?} rcx={:?} zf={:?} {:?}",
                lauf.ip,
                lauf.register(decoder::reg_nr::R10),
                lauf.register(decoder::reg_nr::RCX),
                lauf.flag_z(),
                b.semantik
            );
            if !lauf.schritt(b) {
                break;
            }
        }
    }
    let bericht = gast::analysiere(&code, geb);
    println!(
        "— Bericht —\nSchritte: {}\ngemalte Wörter: {}\nFenster-Wörter: {}\nDaten-Wörter: {}\nio ein/aus: {}/{}\nunbekannte Lese: {}\nlückenlos: {}\nPalette gelesen: {}\nhält: {}\nUrteil: {}",
        bericht.schritte,
        bericht.gemalte_woerter,
        bericht.fenster_woerter,
        bericht.daten_woerter,
        bericht.io_ein,
        bericht.io_aus,
        bericht.unbekannte_lese,
        bericht.lueckenlos,
        bericht.palette_gelesen,
        bericht.endet_mit_halt,
        bericht.urteil()
    );
    for e in bericht.ereignisse.als_slice() {
        println!("Ereignis: {e:?}");
    }
}
