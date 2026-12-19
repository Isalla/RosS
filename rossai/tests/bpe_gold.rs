//! Goldproben des Stuecklers (M4-3): eine gebaute Mini-Vokabel mit
//! Rasterschienen-Woertern, Ziffernstufen, einem Steuerstueck und dem
//! vollen 256er-Byte-Fallback. Vertrag: Roundtrip „in → Stücken →
//! Token → zurück in Text", festgelegte Pinntests, benannte Fehler —
//! und zwei offen dokumentierte llama-Sitten (fuehrender Raum und das
//! literal Rasterzeichen) als gepinnte Ausnahmen.

use rossai::bpe::{KodeFehler, Vokabel, Vokabelfehler};
use rossai::gguf::{lesen, Kopf, MAGIE};

// ------------------------------------------------------------- Mini-Bau

fn u32_rein(d: &mut Vec<u8>, w: u32) {
    d.extend_from_slice(&w.to_le_bytes());
}

fn u64_rein(d: &mut Vec<u8>, w: u64) {
    d.extend_from_slice(&w.to_le_bytes());
}

fn str_rein(d: &mut Vec<u8>, t: &str) {
    u64_rein(d, t.len() as u64);
    d.extend_from_slice(t.as_bytes());
}

fn paare3(d: &mut Vec<u8>, schluessel: &str, kennung: u64, wert: &[u8]) {
    str_rein(d, schluessel);
    u64_rein(d, kennung);
    d.extend_from_slice(wert);
}

fn text_bytes(t: &str) -> Vec<u8> {
    let mut v = Vec::new();
    str_rein(&mut v, t);
    v
}

/// Liste als Wert: Elementkennung, Zahl, laengs kodierte Elemente.
fn liste_rein(elem: u64, elemente: &[Vec<u8>]) -> Vec<u8> {
    let mut v = Vec::new();
    u64_rein(&mut v, elem);
    u64_rein(&mut v, elemente.len() as u64);
    for e in elemente {
        v.extend_from_slice(e);
    }
    v
}

// Die Grundvokabel: Kennung = Index.
//  0 hallo   1 ▁hallo  2 welt   3 ▁welt  4 ▁▁   5 ▁    6 <|wichti|>
//  7 \n      8 Han-1   9 Han-2   10..19 Ziffern 1..9,0
// 20 123    21 45     22 456    23 ""   24 hallo (doppelt)  25 <unk>
// Danach, wenn verlangt: 256 Byte-Kuerzel <0x00>..=<0xff>, Kennung 26+b.
// Han-Testdaten als Unicode-Eschewoerter: die echten Hanzeichen stehen
// nur in Zaehlungen, nie im lesbaren Wort — so bleibt der CJK-Sweep ueber
// Ross' Texte sauber, wo er hinsehen soll.
const HAN1: &str = "\u{4E16}";
const HAN2: &str = "\u{754C}";
const WOERTER: &[&str] = &[
    "hallo",
    "▁hallo",
    "welt",
    "▁welt",
    "▁▁",
    "▁",
    "<|wichti|>",
    "\n",
    HAN1,
    HAN2,
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "0",
    "123",
    "45",
    "456",
    "",
    "hallo",
    "<unk>",
];
const TYPEN: &[i32] = &[
    1, 1, 1, 1, 1, 1, 4, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2,
];

fn byte_wort(b: u8) -> String {
    format!("<0x{b:02x}>")
}

fn worter_liste(mit_bytes: bool) -> Vec<u8> {
    let mut elemente: Vec<Vec<u8>> = WOERTER.iter().map(|w| text_bytes(w)).collect();
    if mit_bytes {
        for b in 0..=255u8 {
            elemente.push(text_bytes(&byte_wort(b)));
        }
    }
    liste_rein(8, &elemente)
}

fn typen_liste(mit_bytes: bool) -> Vec<u8> {
    let mut elemente: Vec<Vec<u8>> = TYPEN.iter().map(|t| t.to_le_bytes().to_vec()).collect();
    if mit_bytes {
        for _ in 0..256u16 {
            elemente.push(6i32.to_le_bytes().to_vec());
        }
    }
    liste_rein(5, &elemente)
}

fn punkte_liste(mit_bytes: bool) -> Vec<u8> {
    let stufe = if mit_bytes {
        WOERTER.len() + 256
    } else {
        WOERTER.len()
    };
    let elemente: Vec<Vec<u8>> = (0..stufe)
        .map(|i| ((i as f32) * -0.5 - 100.0).to_le_bytes().to_vec())
        .collect();
    liste_rein(6, &elemente)
}

fn added_liste() -> Vec<u8> {
    liste_rein(8, &[text_bytes("<|wichti|>")])
}

/// Kopf-Bild mit den Vokabel-Schluesseln; `anzahl_paare` kann fuer
/// Fehlerbilder kleiner sein (dann schneidet der Leser vorher ab).
fn vokabel_bild(mit_bytes: bool) -> Vec<u8> {
    let mut d = Vec::new();
    d.extend_from_slice(MAGIE);
    u32_rein(&mut d, 3);
    u64_rein(&mut d, 0); // keine Tensoren
    u64_rein(&mut d, 5); // fuenf Schluessel
    paare3(&mut d, "general.architecture", 8, &text_bytes("llama"));
    paare3(&mut d, "tokenizer.ggml.tokens", 9, &worter_liste(mit_bytes));
    paare3(&mut d, "tokenizer.ggml.scores", 9, &punkte_liste(mit_bytes));
    paare3(
        &mut d,
        "tokenizer.ggml.token_type",
        9,
        &typen_liste(mit_bytes),
    );
    paare3(&mut d, "tokenizer.ggml.added_tokens", 9, &added_liste());
    d
}

fn vokabel(mit_bytes: bool) -> Vokabel {
    let bild = vokabel_bild(mit_bytes);
    let kopf = lesen(&bild).expect("Vokabel-Bild muss lesbar sein");
    Vokabel::aus_kopf(&kopf).expect("Vokabel muss baut werden")
}

fn koepfin(bild: &[u8]) -> Kopf {
    lesen(bild).expect("Bild muss lesbar sein")
}

// Die Roundtrip-Muster — fuehrender Raum und das literal Rasterzeichen
// fehlen mit Absicht (gepinnte Ausnahmen weiter unten).
const MUSTER: &[&str] = &[
    "hallo welt",
    "hallo  welt",
    "Grüße, Ross!",
    "Zahlen 1234567 und 89",
    "Tab\there\nund\n\nzwei",
    "trailing ",
    "doppelter trailing  ",
    "\u{4E16}\u{754C}",
    "😀 Emoji",
    "<|wichti|> allein",
    "vor<|wichti|>nach",
    "%s%%",
    "Schiene\n\nWelt",
    "gemischte 123 Zahlen 4567",
];

// ------------------------------------------------------------------ Bau

#[test]
fn vokabel_baut_und_kennt_ihren_umfang() {
    let v = vokabel(true);
    assert_eq!(v.umfang(), WOERTER.len() + 256);
    assert_eq!(v.wort(0), Some("hallo"));
    assert_eq!(v.wort(26), Some("<0x00>"));
    assert_eq!(v.wort(26 + 0x41), Some("<0x41>"));
    assert_eq!(v.wort(999999), None);
    assert_eq!(v.punkt(0), Some(-100.0));
    assert_eq!(v.punkt(2), Some(-101.0));
}

// ------------------------------------------------------------ Roundtrip

#[test]
fn roundtrip_ueber_alle_muster() {
    let v = vokabel(true);
    for text in MUSTER {
        let tokens = v.kode(text).expect("Muster muss zahlbar sein");
        assert_eq!(&v.text_aus(&tokens), text, "Roundtrip bei {text:?}");
    }
}

#[test]
fn leerer_text_ist_leere_tokenfolge() {
    let v = vokabel(true);
    assert_eq!(v.kode(""), Ok(Vec::new()));
    assert_eq!(v.text_aus(&[]), "");
}

#[test]
fn jedes_byte_kehrt_verlustfrei_zurueck() {
    let v = vokabel(true);
    for b in 0..=255u8 {
        let text = byte_wort(b);
        let tokens = v.kode(&text).expect("Kuerzel muss zahlbar sein");
        assert_eq!(v.text_aus(&tokens), text, "Kuerzel {text}");
    }
    // Und als Token gesetzt liefert das Byte-Kuerzel genau sein Byte.
    assert_eq!(v.text_aus(&[26 + 0x41]), "A");
}

#[test]
fn doppeltes_wort_gewaehlt_den_ersten_seiner_stelle() {
    let v = vokabel(true);
    // Kennung 24 traegt dieselbe Schrift wie 0 — der Trie kennt nur die erste.
    assert_eq!(v.kode("hallo").expect("hallo"), vec![0]);
    assert_eq!(v.text_aus(&[24]), "hallo");
    // Die leere Vokabel-Stufe 23 traegt nichts bei.
    assert_eq!(v.text_aus(&[23]), "");
}

// ------------------------------------------------------------- Pins

#[test]
fn stueckelung_nach_llama_sitte() {
    let v = vokabel(true);
    assert_eq!(v.kode("hallo welt").expect("zwei Woerter"), vec![0, 3]);
    assert_eq!(v.kode("hallo  welt").expect("doppelraum"), vec![0, 4, 2]);
    assert_eq!(v.kode("hallo ").expect("enderaum"), vec![0, 5]);
    assert_eq!(v.kode("hallo  ").expect("doppelter enderaum"), vec![0, 4]);
    // Ziffern in Dreiergruppen; das Einzelzeichen findet seine Stufe.
    assert_eq!(v.kode("1234567").expect("sieben ziffern"), vec![20, 22, 16]);
    assert_eq!(v.kode("45").expect("zwoelfer-stufe"), vec![21]);
    assert_eq!(v.kode("89").expect("einzelstufen"), vec![17, 18]);
    // Hanzeichen: eines je Token.
    assert_eq!(v.kode(&format!("{HAN1}{HAN2}")).expect("han"), vec![8, 9]);
    // Der newline-Vorrat wird bevorzugt, ehe der Fallback ruft.
    assert_eq!(v.kode("a\nb").expect("absatz"), {
        let mut erwartung = vec![26 + 0x61, 7];
        erwartung.push(26 + 0x62);
        erwartung
    });
}

#[test]
fn vorzug_gewinnt_an_jeder_grenze() {
    let v = vokabel(true);
    assert_eq!(v.kode("<|wichti|><|wichti|>").expect("kette"), vec![6, 6]);
    let tokens = v.kode("vor<|wichti|>nach").expect("eingebettet");
    // Das Steuerstueck tritt genau einmal auf — der Rest laeuft ueber
    // den Byte-Fallback.
    assert_eq!(tokens.iter().filter(|t| **t == 6).count(), 1);
    assert_eq!(v.text_aus(&tokens), "vor<|wichti|>nach");
}

#[test]
fn fuehrender_raum_faellt_wie_bei_llama() {
    let v = vokabel(true);
    // Gepinnte Ausnahme der llama-Sitte: der Raum am Anfang lost sich
    // in die Rasterschiene auf und faellt beim Entgeben einmal weg.
    assert_eq!(v.kode(" hallo welt").expect("fuehrend"), vec![1, 3]);
    assert_eq!(v.text_aus(&v.kode(" hallo welt").expect("f")), "hallo welt");
    // Kein Raum am Anfang, kein Verlust.
    assert_eq!(
        v.text_aus(&v.kode("hallo welt").expect("normal")),
        "hallo welt"
    );
}

#[test]
fn literales_rasterzeichen_wird_raum() {
    let v = vokabel(true);
    // Zweite gepinnte Grenze: ein U+2581 im Text haelt die
    // Rasterschiene nicht von ihm auseinander — wie bei llama wird es
    // beim Entgeben zum Leerlauf. "a ▁ b" zaehlt: b-Fallback, Raster-
    // doppelung (Schiene + literal), Schiene vor b, b-Fallback.
    let tokens = v.kode("a ▁ b").expect("raster");
    assert_eq!(tokens, vec![26 + 0x61, 4, 5, 26 + 0x62]);
    assert_eq!(v.text_aus(&tokens), "a   b");
}

#[test]
fn gleiche_eingabe_gleiche_folge() {
    let v = vokabel(true);
    for text in MUSTER {
        let a = v.kode(text).expect("erster weg");
        let b = v.kode(text).expect("zweiter weg");
        assert_eq!(a, b, "Determinismus bei {text:?}");
    }
    // Und ein zweiter Bau der Vokabel waehlt dieselben Wege.
    let zweiter = vokabel(true);
    for text in MUSTER {
        assert_eq!(
            zweiter.kode(text).expect("zweite vokabel"),
            v.kode(text).expect("erste vokabel")
        );
    }
}

// ------------------------------------------------------------- Grenzen

#[test]
fn ohne_byte_fallback_ist_unerreichbar_benannt() {
    let v = vokabel(false);
    // 😀 = F0 9F 98 80; kein Wort deckt es, kein Fallback vorhanden.
    assert_eq!(v.kode("😀"), Err(KodeFehler::Unerreichbar(0xF0)));
    // Bekannte Woerter gehen dagegen weiterhin.
    assert_eq!(v.kode("welt").expect("welt"), vec![2]);
}

#[test]
fn unlesbare_token_kappen_zum_ersatz() {
    let v = vokabel(true);
    assert_eq!(v.text_aus(&[25]), "\u{FFFD}"); // <unk> traegt nichts bei
    assert_eq!(v.text_aus(&[999999]), "\u{FFFD}");
    assert_eq!(v.text_aus(&[0, 999999, 3]), "hallo\u{FFFD} welt");
}

// -------------------------------------------------------- Fehlermeldungen

/// Bild aus frei gesetzten Paaren zimmern.
fn bild_aus(paare: &[(&str, u64, &[u8])]) -> Vec<u8> {
    let mut d = Vec::new();
    d.extend_from_slice(MAGIE);
    u32_rein(&mut d, 3);
    u64_rein(&mut d, 0);
    u64_rein(&mut d, paare.len() as u64);
    for (schluessel, kennung, wert) in paare {
        paare3(&mut d, schluessel, *kennung, wert);
    }
    d
}

fn nur_architektur() -> Vec<u8> {
    bild_aus(&[("general.architecture", 8, &text_bytes("llama"))])
}

#[test]
fn fehler_der_metadaten_sind_benannt() {
    // Vokabel fehlt gaenzlich.
    assert_eq!(
        Vokabel::aus_kopf(&koepfin(&nur_architektur())).err(),
        Some(Vokabelfehler::VokabelFehlt)
    );
    // Vokabel leer.
    let leer = bild_aus(&[("tokenizer.ggml.tokens", 9, &liste_rein(8, &[]))]);
    assert_eq!(
        Vokabel::aus_kopf(&koepfin(&leer)).err(),
        Some(Vokabelfehler::VokabelFehlt)
    );
    // Vokabel keine Liste (ein zifferner Wert unter dem schluessel).
    let falsch = bild_aus(&[("tokenizer.ggml.tokens", 4, &7u32.to_le_bytes())]);
    assert_eq!(
        Vokabel::aus_kopf(&koepfin(&falsch)).err(),
        Some(Vokabelfehler::VokabelFehlt)
    );
    // Fremdartaige Token-Elemente (Liste von U8).
    let fremd = bild_aus(&[(
        "tokenizer.ggml.tokens",
        9,
        &liste_rein(0, &[vec![1], vec![2]]),
    )]);
    assert_eq!(
        Vokabel::aus_kopf(&koepfin(&fremd)).err(),
        Some(Vokabelfehler::VokabelElement)
    );
    // Punktzahlen fehlen / falsche Art / falsche Breite / fremdes Element.
    let ohne_punkte = bild_aus(&[("tokenizer.ggml.tokens", 9, &worter_liste(false))]);
    assert_eq!(
        Vokabel::aus_kopf(&koepfin(&ohne_punkte)).err(),
        Some(Vokabelfehler::PunktzahlFehlt)
    );
    let punkte_scalar = bild_aus(&[
        ("tokenizer.ggml.tokens", 9, &worter_liste(false)),
        ("tokenizer.ggml.scores", 4, &1u32.to_le_bytes()),
    ]);
    assert_eq!(
        Vokabel::aus_kopf(&koepfin(&punkte_scalar)).err(),
        Some(Vokabelfehler::FalscheArt {
            schlussel: "tokenizer.ggml.scores"
        })
    );
    let punkte_breite = bild_aus(&[
        ("tokenizer.ggml.tokens", 9, &worter_liste(false)),
        (
            "tokenizer.ggml.scores",
            9,
            &liste_rein(6, &[1.0f32.to_le_bytes().to_vec()]),
        ),
    ]);
    assert_eq!(
        Vokabel::aus_kopf(&koepfin(&punkte_breite)).err(),
        Some(Vokabelfehler::Breite {
            schlussel: "tokenizer.ggml.scores",
            erwartet: WOERTER.len(),
            gefunden: 1,
        })
    );
    let text_als_punkt: Vec<Vec<u8>> = (0..WOERTER.len())
        .map(|_| text_bytes("keine zahl"))
        .collect();
    let punkte_fremd = bild_aus(&[
        ("tokenizer.ggml.tokens", 9, &worter_liste(false)),
        ("tokenizer.ggml.scores", 9, &liste_rein(8, &text_als_punkt)),
    ]);
    assert_eq!(
        Vokabel::aus_kopf(&koepfin(&punkte_fremd)).err(),
        Some(Vokabelfehler::PunktElement)
    );
    // Typen: Breite, Elementart, Skalenwert.
    let typen_breite = bild_aus(&[
        ("tokenizer.ggml.tokens", 9, &worter_liste(false)),
        ("tokenizer.ggml.scores", 9, &punkte_liste(false)),
        (
            "tokenizer.ggml.token_type",
            9,
            &liste_rein(5, &[1i32.to_le_bytes().to_vec()]),
        ),
    ]);
    assert_eq!(
        Vokabel::aus_kopf(&koepfin(&typen_breite)).err(),
        Some(Vokabelfehler::Breite {
            schlussel: "tokenizer.ggml.token_type",
            erwartet: WOERTER.len(),
            gefunden: 1,
        })
    );
    let typen_text: Vec<Vec<u8>> = (0..WOERTER.len()).map(|_| text_bytes("x")).collect();
    let typen_fremd = bild_aus(&[
        ("tokenizer.ggml.tokens", 9, &worter_liste(false)),
        ("tokenizer.ggml.scores", 9, &punkte_liste(false)),
        ("tokenizer.ggml.token_type", 9, &liste_rein(8, &typen_text)),
    ]);
    assert_eq!(
        Vokabel::aus_kopf(&koepfin(&typen_fremd)).err(),
        Some(Vokabelfehler::TypElement)
    );
    let typen_sieben: Vec<Vec<u8>> = (0..WOERTER.len())
        .map(|i| {
            let wert = if i == 2 { 7i32 } else { 1i32 };
            wert.to_le_bytes().to_vec()
        })
        .collect();
    let typen_falsch = bild_aus(&[
        ("tokenizer.ggml.tokens", 9, &worter_liste(false)),
        ("tokenizer.ggml.scores", 9, &punkte_liste(false)),
        (
            "tokenizer.ggml.token_type",
            9,
            &liste_rein(5, &typen_sieben),
        ),
    ]);
    assert_eq!(
        Vokabel::aus_kopf(&koepfin(&typen_falsch)).err(),
        Some(Vokabelfehler::TypWert(7))
    );
    // Eingefuegt, aber nirgends im Wortschatz.
    let aparte = bild_aus(&[
        ("tokenizer.ggml.tokens", 9, &worter_liste(false)),
        ("tokenizer.ggml.scores", 9, &punkte_liste(false)),
        ("tokenizer.ggml.token_type", 9, &typen_liste(false)),
        (
            "tokenizer.ggml.added_tokens",
            9,
            &liste_rein(8, &[text_bytes("<|nirgends|>")]),
        ),
    ]);
    assert_eq!(
        Vokabel::aus_kopf(&koepfin(&aparte)).err(),
        Some(Vokabelfehler::EingefuegtFehlt)
    );
}

#[test]
fn fehlertypen_der_breite_und_skala_erreichbar_benannt() {
    // Kurzer Seitensprung: die Breite prueft vor dem Element — ein Bild
    // mit falscher Laenge und falscher Art meldet die Breite.
    let text_als_typ: Vec<Vec<u8>> = (0..WOERTER.len() - 1).map(|_| text_bytes("x")).collect();
    let bild = bild_aus(&[
        ("tokenizer.ggml.tokens", 9, &worter_liste(false)),
        ("tokenizer.ggml.scores", 9, &punkte_liste(false)),
        (
            "tokenizer.ggml.token_type",
            9,
            &liste_rein(8, &text_als_typ),
        ),
    ]);
    assert_eq!(
        Vokabel::aus_kopf(&koepfin(&bild)).err(),
        Some(Vokabelfehler::Breite {
            schlussel: "tokenizer.ggml.token_type",
            erwartet: WOERTER.len(),
            gefunden: WOERTER.len() - 1,
        })
    );
}

// --------------------------------------------------------- Unverwundbarkeit

#[test]
fn bitfehlwurf_baut_stets_oder_sagt_nein_nie_panic() {
    let bild = vokabel_bild(false);
    for stelle in (0..bild.len()).step_by(3) {
        let mut geaendert = bild.clone();
        geaendert[stelle] ^= 0xFF;
        if let Ok(kopf) = lesen(&geaendert) {
            if let Ok(v) = Vokabel::aus_kopf(&kopf) {
                // Wer baut, muss auch zahlen koennen — gleichgueltig
                // mit welchem Ausgang, nur nicht mit einem Panic.
                let _ = v.kode(&format!("hallo welt {HAN1}{HAN2} 😀"));
                let tokens = vec![0u32, 1, 2, 255, 256, u32::MAX];
                let _ = v.text_aus(&tokens);
            }
        }
    }
}
