//! Goldproben des Modell-Lagers (M4-6): Koepfe lesen, Abfall benennen,
//! waehlen was Ross traegt — und das eine Wort, das Karte und Konsole
//! beide sprechen (§18-Paritaet).
//!
//! Die Bilder sind handgebaute Mini-GGUFs (Fassung 3) mit Metadaten,
//! aber ohne Tensor-Tafel — das Lager liest ohnehin nur den Kopf.

use rossmodell::lager::{Auswahl, Lager, LagerFehler, WahlFehler, BAUART, KOPF_MIN};
use rossmodell::{ausfuehren, ModellSicht};

// ------------------------------------------------------------- Mini-GGUF
#[derive(Clone)]
enum Met {
    Text(String),
    Stringliste(Vec<String>),
}

fn zeichen(p: &mut Vec<u8>, s: &str) {
    p.extend_from_slice(&(s.len() as u64).to_le_bytes());
    p.extend_from_slice(s.as_bytes());
}

fn u64lei(p: &mut Vec<u8>, n: u64) {
    p.extend_from_slice(&n.to_le_bytes());
}

/// Ein GGUF-Bild Fassung 3 ohne Tensoren — reiner Kopf.
fn bild(meta: &[(&str, Met)]) -> Vec<u8> {
    let mut p: Vec<u8> = Vec::new();
    p.extend_from_slice(b"GGUF");
    p.extend_from_slice(&3u32.to_le_bytes());
    u64lei(&mut p, 0); // keine Tensoren
    u64lei(&mut p, meta.len() as u64);
    for (k, m) in meta {
        zeichen(&mut p, k);
        match m {
            Met::Text(t) => {
                u64lei(&mut p, 8);
                zeichen(&mut p, t);
            }
            Met::Stringliste(l) => {
                u64lei(&mut p, 9);
                u64lei(&mut p, 8);
                u64lei(&mut p, l.len() as u64);
                for s in l {
                    zeichen(&mut p, s);
                }
            }
        }
    }
    p
}

fn llama_bild(woerter: usize) -> Vec<u8> {
    bild(&[
        ("general.architecture", Met::Text("llama".into())),
        (
            "tokenizer.ggml.tokens",
            Met::Stringliste((0..woerter).map(|i| format!("w{i}")).collect()),
        ),
    ])
}

// ------------------------------------------------------------------ Lager
#[test]
fn lager_liest_koepfe() {
    let buf = llama_bild(9);
    let groesse = buf.len() as u64;
    let lager = Lager::lesen(&[("/Modelle/mini.gguf".into(), buf)], 1 << 20);
    assert!(lager.abgelehnt().is_empty());
    assert_eq!(lager.inventar().len(), 1);
    let s = &lager.inventar()[0];
    assert_eq!(s.name, "mini", "Stamm ohne Verzeichnis und Endung");
    assert_eq!(s.baumuster, BAUART);
    assert_eq!(s.umfang, Some(9));
    assert_eq!(s.groesse, groesse);
}

#[test]
fn tiefe_pfade_und_namen_ohne_endung() {
    let lager = Lager::lesen(
        &[("/Modelle/tief/unter/heim.gguf".into(), llama_bild(3))],
        1 << 20,
    );
    assert_eq!(lager.inventar()[0].name, "heim");
    let lager = Lager::lesen(&[("ohne-endung".into(), llama_bild(3))], 1 << 20);
    assert_eq!(lager.inventar()[0].name, "ohne-endung");
}

#[test]
fn abfall_wird_benannt_nicht_verschluckt() {
    let muell = b"Das hier ist gewiss kein GGUF-Bild.".to_vec();
    let ein_guter_kopf = llama_bild(4);
    let abgeschnitten = ein_guter_kopf[..ein_guter_kopf.len() - 3].to_vec();
    let stummel = vec![0u8; (KOPF_MIN - 1) as usize];
    let lager = Lager::lesen(
        &[
            ("/Modelle/muell.gguf".into(), muell),
            ("/Modelle/knapp.gguf".into(), stummel),
            ("/Modelle/abgehackt.gguf".into(), abgeschnitten),
        ],
        1 << 20,
    );
    assert!(lager.inventar().is_empty(), "muell fuellt keinen Vorrat");
    assert_eq!(lager.abgelehnt().len(), 3);
    let grunde: Vec<String> = lager.abgelehnt().iter().map(LagerFehler::text).collect();
    assert!(grunde[0].contains("muell"), "{grunde:?}");
    assert!(
        grunde[1].contains("knapp") && grunde[1].contains("kein Kopf"),
        "{grunde:?}"
    );
    assert!(grunde[2].contains("abgehackt"), "{grunde:?}");
}

#[test]
fn kappe_grenzt_ehrlich() {
    let buf = llama_bild(3);
    let groesse = buf.len() as u64;
    let lager = Lager::lesen(&[("/Modelle/riesig.gguf".into(), buf)], groesse - 1);
    assert!(lager.inventar().is_empty());
    assert_eq!(
        lager.abgelehnt()[0],
        LagerFehler::ZuGross {
            datei: "riesig".into(),
            bytes: groesse
        }
    );
}

#[test]
fn ohne_bauart_ist_es_nur_ein_byteberg() {
    // Giltiger Kopf, aber general.architecture fehlt.
    let lager = Lager::lesen(&[("/Modelle/stummtexter.gguf".into(), bild(&[]))], 1 << 20);
    assert_eq!(
        lager.abgelehnt()[0],
        LagerFehler::BaumusterFehlt {
            datei: "stummtexter".into()
        }
    );
    // Bauart da, Wortschatz nicht — Umfang bleibt ehrlich unbekannt.
    let lager = Lager::lesen(
        &[(
            "/Modelle/ohneWoerterbuch.gguf".into(),
            bild(&[("general.architecture", Met::Text("llama".into()))]),
        )],
        1 << 20,
    );
    let s = &lager.inventar()[0];
    assert_eq!(s.umfang, None);
    assert!(
        s.anzeige().contains("Wortschatz unbekannt"),
        "{}",
        s.anzeige()
    );
}

// ---------------------------------------------------------------- Auswahl
#[test]
fn waehlen_kann_nur_was_ross_traegt() {
    let lager = Lager::lesen(
        &[
            ("/Modelle/ehrnhaft.gguf".into(), llama_bild(5)),
            (
                "/Modelle/fremdling.gguf".into(),
                bild(&[("general.architecture", Met::Text("gpt2".into()))]),
            ),
        ],
        1 << 20,
    );
    let mut wahl = Auswahl::neu();
    assert_eq!(wahl.gewaehlt(), None);
    assert_eq!(wahl.wort(&lager), "kein Modell gewaehlt.");
    // Fremdling steht im Lager, doch Ross traegt seine Bauart nicht.
    assert_eq!(
        wahl.setzen(&lager, "fremdling"),
        Err(WahlFehler::Fremd {
            name: "fremdling".into(),
            baumuster: "gpt2".into(),
        })
    );
    assert_eq!(wahl.gewaehlt(), None, "ein Fehlgriff laesst den Stand heil");
    assert_eq!(
        wahl.setzen(&lager, "unbekannt"),
        Err(WahlFehler::Unbekannt {
            name: "unbekannt".into()
        })
    );
    assert!(wahl.setzen(&lager, "ehrnhaft").is_ok());
    assert_eq!(wahl.gewaehlt(), Some("ehrnhaft"));
    // Umwaehlen geht jederzeit.
    assert!(wahl.setzen(&lager, "ehrnhaft").is_ok());
    assert_eq!(wahl.gewaehlt(), Some("ehrnhaft"));
}

#[test]
fn verschwundenes_gewaehlte_wird_ehrlich_gemeldet() {
    let eintrag = (String::from("/Modelle/gefluechtet.gguf"), llama_bild(4));
    let lager = Lager::lesen(std::slice::from_ref(&eintrag), 1 << 20);
    let mut wahl = Auswahl::neu();
    wahl.setzen(&lager, "gefluechtet").unwrap();
    assert!(wahl.wort(&lager).starts_with("gewaehlt:"));
    // Das Bild verlaesst das Lager — die Auswahl meldet es, schweigt nicht.
    let leerer = Lager::lesen(&[], 1 << 20);
    assert_eq!(
        wahl.wort(&leerer),
        "gewaehlt: gefluechtet — doch es steht nicht mehr im Lager."
    );
}

// ------------------------------------------------------------- Paritaet
#[test]
fn gleiches_wort_an_karte_und_konsole() {
    let lager = Lager::lesen(&[("/Modelle/mini.gguf".into(), llama_bild(9))], 1 << 20);
    let sicht = ModellSicht {
        name: "mini".into(),
        baumuster: "llama".into(),
        umfang: Some(9),
        groesse: lager.inventar()[0].groesse,
    };
    let anzeige = sicht.anzeige();
    let mut wahl = Auswahl::neu();

    // zeigen: exactly the display word.
    let antwort = ausfuehren(&lager, &mut wahl, "modell zeigen mini");
    assert_eq!(antwort, format!("{anzeige}\n"));
    // zeigen unbekannt: nein with reason.
    assert_eq!(
        ausfuehren(&lager, &mut wahl, "modell zeigen nirgendwo"),
        "nein: kein Modell dieses Namens im Lager.\n"
    );
    // setzen: the card word in the console answer.
    let antwort = ausfuehren(&lager, &mut wahl, "modell setzen mini");
    assert_eq!(antwort, format!("gesetzt: {anzeige}.\n"));
    assert_eq!(wahl.wort(&lager), format!("gewaehlt: {anzeige}"));
    // liste: the selected one is marked with the same display word.
    let antwort = ausfuehren(&lager, &mut wahl, "modell liste");
    assert_eq!(antwort, format!("{anzeige} [gewaehlt]\n"));
}

#[test]
fn leeres_lager_und_unbekannte_griffe() {
    let lager = Lager::lesen(&[], 1 << 20);
    let mut wahl = Auswahl::neu();
    assert_eq!(
        ausfuehren(&lager, &mut wahl, "modell liste"),
        "keine Modelle im Lager.\n"
    );
    assert_eq!(
        ausfuehren(&lager, &mut wahl, "modell setzen nix"),
        "nein: kein Modell namens nix im Lager.\n"
    );
    assert_eq!(
        ausfuehren(&lager, &mut wahl, "modell verbrennen holz"),
        "nein: das ist kein Modellgriff — die Hilfe nennt die Grammatik.\n"
    );
    let hilfe = ausfuehren(&lager, &mut wahl, "hilfe");
    for griff in ["modell liste", "modell zeigen", "modell setzen"] {
        assert!(hilfe.contains(griff), "Hilfe nennt {griff} nicht");
    }
}

#[test]
fn ordnung_ist_eingabe_ordnung() {
    let lager = Lager::lesen(
        &[
            ("/Modelle/bild3.gguf".into(), llama_bild(3)),
            ("/Modelle/bild1.gguf".into(), llama_bild(1)),
            ("/Modelle/bild2.gguf".into(), llama_bild(2)),
        ],
        1 << 20,
    );
    let namen: Vec<&str> = lager.inventar().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(namen, ["bild3", "bild1", "bild2"]);
}
