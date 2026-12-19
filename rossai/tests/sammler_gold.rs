//! Goldproben fuer Sammler und Schleife (M4-5): festgelegtes Wurfelwerk,
//! gierige und getemperte Wahl, und die Generierung, die an jeder ihrer
//! fuenf Grenzen — Abschied, Winkeleisen, Schritte, Zeit, Schlauch —
//! zuverlaessig endet.
//!
//! Drei Buergen wie im Vorwaertspfad: Bitpinnen (erste Folge eines
//! festgelegten Laufs, literal festgehalten), Handrechnung (Gier nach
//! dem groessten Logit ist auf dem Blatt nachpruefbar) und der
//! Statistik-Bote (die getemperte Haeufigkeit folgt der Weichmax-Vertei-
//! lung, die sich exakt angeben laesst).

mod common;

use core::sync::atomic::{AtomicBool, Ordering};

use common::{bild_mit_sprache, sprachbild, Cfg, Met};
use rossai::bpe::{Vokabel, Vokabelfehler};
use rossai::gguf::lesen;
use rossai::sammler::{
    generiere, Ende, Grenze, Sammler, SammlerArt, SammlerFehler, Schleifenfehler, Zufall,
    SCHRITTE_KAPPE,
};
use rossai::vorwaerts::ModellFehler;

// Festgepinnte Erstlaeufe (Bitmuster des jeweiligen Laufs):
const PIN_WUERFEL: [u64; 3] = [45454805674, 11532217803599905471, 10021416941527320954];
const PIN_GETEMPERT: [u32; 24] = [
    0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 2, 1, 1, 2, 0, 0, 0, 2, 0, 1, 0, 1, 2, 0,
];
const PIN_SCHLEIFE: [u32; 18] = [9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9];
const PIN_SCHLEIFE_TEMP: [u32; 18] = [0, 1, 0, 2, 9, 9, 3, 3, 1, 3, 9, 10, 1, 3, 10, 4, 3, 3];

fn grenze(schritte: usize, takte: u64) -> Grenze {
    Grenze { schritte, takte }
}

fn sammler_gierig() -> Sammler {
    Sammler {
        art: SammlerArt::Gierig,
        zufall: Zufall::neu(1),
    }
}

// ------------------------------------------------------------------ Wuerfel
#[test]
fn wurfelwerk_ist_festgelegt() {
    let mut w = Zufall::neu(42);
    let erste = [w.naechster(), w.naechster(), w.naechster()];
    assert_eq!(erste, PIN_WUERFEL, "xorshift-Folge bitgenau");
    // Saat null ist kein Zustand — sie wird auf eine feste Zahl gewandt.
    let mut a = Zufall::neu(0);
    let mut b = Zufall::neu(0x9E37_79B9_7F4A_7C15);
    assert_eq!(a.naechster(), b.naechster());
    // Alle Wuerfe liegen ehrend im Einheitsintervall.
    let mut c = Zufall::neu(7);
    for _ in 0..10_000 {
        let x = c.einheit();
        assert!((0.0..1.0).contains(&x), "Wurf {x} ausserhalb");
    }
}

// -------------------------------------------------------------------- Gier
#[test]
fn gierige_wahl_zeigt_sich() {
    assert_eq!(Sammler::gierig(&[1.0, 3.0, 2.0]), Ok(1));
    assert_eq!(
        Sammler::gierig(&[2.0, 2.0, 1.0]),
        Ok(0),
        "Gleichheit: niedrigste Kennung"
    );
    assert_eq!(
        Sammler::gierig(&[f32::NAN, f32::INFINITY, 0.5, f32::NEG_INFINITY]),
        Ok(2),
        "Undenkliches und Undendliches uebergeht man"
    );
    assert_eq!(Sammler::gierig(&[]), Err(SammlerFehler::ListeLeer));
    assert_eq!(
        Sammler::gierig(&[f32::NAN, f32::INFINITY, f32::NEG_INFINITY]),
        Err(SammlerFehler::KeineWahl)
    );
}

#[test]
fn stufe_null_ist_gierig_unsinn_ist_benannt() {
    let mut s = Sammler {
        art: SammlerArt::Temperatur { stufe: 0.0 },
        zufall: Zufall::neu(5),
    };
    assert_eq!(s.waehle(&[1.0, 9.0, 4.0]), Ok(1));
    // Stufe null wuerfelt nicht — der Zustand des Wuerfels bleibt unberuehrt.
    let wie_vorher = s.zufall.clone();
    s.waehle(&[1.0, 9.0, 4.0]).ok();
    assert_eq!(s.zufall, wie_vorher);
    for stufe in [-1.0, f32::NAN] {
        let mut g = Sammler {
            art: SammlerArt::Temperatur { stufe },
            zufall: Zufall::neu(5),
        };
        assert_eq!(g.waehle(&[1.0, 2.0]), Err(SammlerFehler::StufeUngeeignet));
    }
    let mut l = sammler_gierig();
    assert_eq!(l.waehle(&[]), Err(SammlerFehler::ListeLeer));
}

#[test]
fn undendliche_logits_verlieren_auch_getempert() {
    let mut s = Sammler {
        art: SammlerArt::Temperatur { stufe: 0.7 },
        zufall: Zufall::neu(1234),
    };
    for _ in 0..200 {
        assert_eq!(s.waehle(&[f32::INFINITY, 2.0, f32::NAN]), Ok(1));
    }
}

#[test]
fn getemperte_folge_ist_gepinnt_und_der_verteilung_treu() {
    let logits = [2.0, 1.0, 0.0];
    let mut s = Sammler {
        art: SammlerArt::Temperatur { stufe: 1.0 },
        zufall: Zufall::neu(7),
    };
    let folge: Vec<u32> = (0..24).map(|_| s.waehle(&logits).unwrap()).collect();
    println!("IST GETEMPERT: {folge:?}");
    assert_eq!(folge, PIN_GETEMPERT, "Sammlerfolge bitgenau");
    // Handrechnung: Weichmax ueber [2,1,0] bei Stufe 1 ist
    // [1, e^-1, e^-2] / (1 + e^-1 + e^-2) = [0.6652, 0.2447, 0.0900].
    let mut z = Sammler {
        art: SammlerArt::Temperatur { stufe: 1.0 },
        zufall: Zufall::neu(31_337),
    };
    let mut zaehler = [0usize; 3];
    for _ in 0..10_000 {
        zaehler[z.waehle(&logits).unwrap() as usize] += 1;
    }
    let erwartet = [0.665_241, 0.244_728, 0.090_031];
    for (i, anteil) in zaehler.iter().enumerate() {
        let real = *anteil as f64 / 10_000.0;
        assert!(
            (real - erwartet[i]).abs() < 0.02,
            "Haufchen {i}: real {real}, erwartet {}",
            erwartet[i]
        );
    }
}

// ------------------------------------------------------------------ Schleife
#[test]
fn schleife_ist_festgelegt_und_endet_am_vollen_schlauch() {
    let (_bild, _kopf, modell, vokabel) = sprachbild(&Cfg::haupt(), None);
    let abbruch = AtomicBool::new(false);
    let mut folgen = Vec::new();
    for _ in 0..2 {
        let mut uhr = || 0u64; // stehende Uhr
        let mut schlauch = modell.schlauch(21).unwrap();
        let auswurf = generiere(
            &modell,
            &vokabel,
            &mut schlauch,
            &[4, 9, 0],
            &mut sammler_gierig(),
            &grenze(1000, u64::MAX),
            &mut uhr,
            &abbruch,
        )
        .unwrap();
        assert_eq!(auswurf.ende, Ende::Vollschlauch);
        // Drei Anfangs-Stellungen plus 18 gesammelte — die Kapazitaet ist aus.
        assert_eq!(auswurf.folgen.len(), 18);
        assert_eq!(schlauch.laenge(), 21);
        assert!(schlauch.frei() == 0);
        // Der Text ist die Aneinanderreihung der Woerter der Folge.
        let erwartet: String = auswurf
            .folgen
            .iter()
            .map(|k| vokabel.wort(*k).unwrap())
            .collect();
        assert_eq!(auswurf.texte, erwartet);
        folgen.push(auswurf.folgen);
    }
    println!("IST FOLGE: {:?}", folgen[0]);
    assert_eq!(folgen[0], folgen[1], "zwei Laeufe, dasselbe Ergebnis");
    assert_eq!(&folgen[0], &PIN_SCHLEIFE[..], "Folge bitgenau gepinnt");
}

#[test]
fn generierung_terminiert_selbst_mit_wahnwitzigem_budget() {
    let (_bild, _kopf, modell, vokabel) = sprachbild(&Cfg::haupt(), None);
    let abbruch = AtomicBool::new(false);
    let mut aufrufe = 0u64;
    let mut uhr = || {
        aufrufe += 1;
        0u64 // die Uhr laeuft nie weiter
    };
    let mut schlauch = modell.schlauch(21).unwrap();
    let auswurf = generiere(
        &modell,
        &vokabel,
        &mut schlauch,
        &[4, 9, 0],
        &mut sammler_gierig(),
        &grenze(usize::MAX, u64::MAX),
        &mut uhr,
        &abbruch,
    )
    .unwrap();
    // Groesstes Budget, stehende Uhr — und doch kehrt die Schleife zurück:
    // der Schlauch ist die waechterne Grenze, jeder Schritt braucht eine Stellung.
    assert_eq!(auswurf.ende, Ende::Vollschlauch);
    assert!(aufrufe <= 30, "Uhr viel zu oft gefragt: {aufrufe}");
    assert_eq!(SCHRITTE_KAPPE, 1 << 20);
}

#[test]
fn winkeleisen_bricht_sofort_und_unterwegs() {
    let (_bild, _kopf, modell, vokabel) = sprachbild(&Cfg::haupt(), None);
    // a) Vor dem ersten Schritt gehoben — gar nichts geschieht.
    let abbruch = AtomicBool::new(true);
    let mut uhr = || 0u64;
    let mut schlauch = modell.schlauch(21).unwrap();
    let auswurf = generiere(
        &modell,
        &vokabel,
        &mut schlauch,
        &[4, 9, 0],
        &mut sammler_gierig(),
        &grenze(1000, u64::MAX),
        &mut uhr,
        &abbruch,
    )
    .unwrap();
    assert_eq!(auswurf.ende, Ende::Abbruch);
    assert!(auswurf.folgen.is_empty());
    assert_eq!(auswurf.texte, "");
    assert_eq!(schlauch.laenge(), 0);

    // b) Unterwegs gehoben — die Uhr hebt das Winkeleisen beim fuenften Blick.
    let abbruch = AtomicBool::new(false);
    let mut takt = 0u64;
    let mut uhr = || {
        takt += 1;
        if takt >= 5 {
            abbruch.store(true, Ordering::Relaxed);
        }
        0u64
    };
    let mut schlauch = modell.schlauch(21).unwrap();
    let auswurf = generiere(
        &modell,
        &vokabel,
        &mut schlauch,
        &[4, 9, 0],
        &mut sammler_gierig(),
        &grenze(1000, u64::MAX),
        &mut uhr,
        &abbruch,
    )
    .unwrap();
    assert_eq!(auswurf.ende, Ende::Abbruch);
    assert_eq!(
        auswurf.folgen.len(),
        1,
        "der Abbruch kam mitten in der Folge"
    );
}

#[test]
fn zeitbudget_holt_die_folge_ein() {
    let (_bild, _kopf, modell, vokabel) = sprachbild(&Cfg::haupt(), None);
    let abbruch = AtomicBool::new(false);
    // Die Uhr rueckt bei jedem Blick um einen Takt.
    let mut tick = 0u64;
    let mut uhr = || {
        tick += 1;
        tick
    };
    let mut schlauch = modell.schlauch(21).unwrap();
    let auswurf = generiere(
        &modell,
        &vokabel,
        &mut schlauch,
        &[4, 9, 0],
        &mut sammler_gierig(),
        &grenze(usize::MAX, 5),
        &mut uhr,
        &abbruch,
    )
    .unwrap();
    assert_eq!(auswurf.ende, Ende::Zeitbudget);
    assert_eq!(auswurf.folgen.len(), 1);
    // Null Takte halten jede Folge sofort an — auch vor dem Anfang.
    let mut tick = 0u64;
    let mut uhr = || {
        tick += 1;
        tick
    };
    let mut schlauch = modell.schlauch(21).unwrap();
    let auswurf = generiere(
        &modell,
        &vokabel,
        &mut schlauch,
        &[4, 9, 0],
        &mut sammler_gierig(),
        &grenze(usize::MAX, 0),
        &mut uhr,
        &abbruch,
    )
    .unwrap();
    assert_eq!(auswurf.ende, Ende::Zeitbudget);
    assert!(auswurf.folgen.is_empty());
}

#[test]
fn abschieds_token_beendet_die_folge() {
    // 1. Ohne Abschiedskennung laeuft die Folge bis zum vollen Schlauch.
    let (_bild, _kopf, modell, vokabel) = sprachbild(&Cfg::haupt(), None);
    let abbruch = AtomicBool::new(false);
    let mut uhr = || 0u64;
    let mut schlauch = modell.schlauch(21).unwrap();
    let erster = generiere(
        &modell,
        &vokabel,
        &mut schlauch,
        &[4, 9, 0],
        &mut sammler_gierig(),
        &grenze(1000, u64::MAX),
        &mut uhr,
        &abbruch,
    )
    .unwrap();
    assert_eq!(erster.ende, Ende::Vollschlauch);
    let erstes_token = erster.folgen[0];

    // 2. Dasselbe Bild, diesmal mit ebendiesem Token als Abschied:
    //    die Folge endet fertig — und der Abschied gehoert nicht zu ihr.
    let (_bild, _kopf, modell, vokabel) = sprachbild(&Cfg::haupt(), Some(Met::U32(erstes_token)));
    assert_eq!(vokabel.eos(), Some(erstes_token));
    let mut uhr = || 0u64;
    let mut schlauch = modell.schlauch(21).unwrap();
    let zweiter = generiere(
        &modell,
        &vokabel,
        &mut schlauch,
        &[4, 9, 0],
        &mut sammler_gierig(),
        &grenze(1000, u64::MAX),
        &mut uhr,
        &abbruch,
    )
    .unwrap();
    assert_eq!(zweiter.ende, Ende::Fertig);
    assert!(zweiter.folgen.is_empty());
    assert_eq!(zweiter.texte, "");

    // 3. Ein Abschied jenseits des Wortschatzes wird nie gesammelt —
    //    die Folge laeuft, als gaebe es ihn nicht.
    let (_bild, _kopf, modell, vokabel) = sprachbild(&Cfg::haupt(), Some(Met::U32(99)));
    let mut uhr = || 0u64;
    let mut schlauch = modell.schlauch(21).unwrap();
    let dritter = generiere(
        &modell,
        &vokabel,
        &mut schlauch,
        &[4, 9, 0],
        &mut sammler_gierig(),
        &grenze(1000, u64::MAX),
        &mut uhr,
        &abbruch,
    )
    .unwrap();
    assert_eq!(dritter.ende, Ende::Vollschlauch);
    assert_eq!(dritter.folgen, erster.folgen);
}

#[test]
fn getemperte_schleife_ist_festgelegt() {
    let (_bild, _kopf, modell, vokabel) = sprachbild(&Cfg::haupt(), None);
    let abbruch = AtomicBool::new(false);
    let mut folgen = Vec::new();
    for _ in 0..2 {
        let mut uhr = || 0u64;
        let mut schlauch = modell.schlauch(21).unwrap();
        let mut sammler = Sammler {
            art: SammlerArt::Temperatur { stufe: 0.8 },
            zufall: Zufall::neu(99),
        };
        let auswurf = generiere(
            &modell,
            &vokabel,
            &mut schlauch,
            &[4, 9, 0],
            &mut sammler,
            &grenze(1000, u64::MAX),
            &mut uhr,
            &abbruch,
        )
        .unwrap();
        assert_eq!(auswurf.ende, Ende::Vollschlauch);
        folgen.push(auswurf.folgen);
    }
    println!("IST FOLGE TEMP: {:?}", folgen[0]);
    assert_eq!(folgen[0], folgen[1], "gleiche Saat, gleiche Folge");
    assert_eq!(
        &folgen[0],
        &PIN_SCHLEIFE_TEMP[..],
        "getemperte Folge gepinnt"
    );
}

// ---------------------------------------------------------------- Fehlerpfade
#[test]
fn leerer_anfang_und_fremdes_token_sind_benannt() {
    let (_bild, _kopf, modell, vokabel) = sprachbild(&Cfg::haupt(), None);
    let abbruch = AtomicBool::new(false);
    let mut uhr = || 0u64;
    let mut schlauch = modell.schlauch(21).unwrap();
    assert_eq!(
        generiere(
            &modell,
            &vokabel,
            &mut schlauch,
            &[],
            &mut sammler_gierig(),
            &grenze(10, u64::MAX),
            &mut uhr,
            &abbruch,
        ),
        Err(Schleifenfehler::AnfangLeer)
    );
    // Token ueber dem Wortschatz: der Vorwaertspfad verweigert benannt.
    assert_eq!(
        generiere(
            &modell,
            &vokabel,
            &mut schlauch,
            &[1234],
            &mut sammler_gierig(),
            &grenze(10, u64::MAX),
            &mut uhr,
            &abbruch,
        ),
        Err(Schleifenfehler::Vorwaerts(ModellFehler::TokenKappe {
            kennung: 1234
        }))
    );
}

#[test]
fn abschied_in_der_vokabel() {
    // Ohne Schluessel kein Abschied.
    let (_bild, _kopf, _, vokabel) = sprachbild(&Cfg::haupt(), None);
    assert_eq!(vokabel.eos(), None);
    // Negative Kennung: kein tragfaehiger Kennungsraum — benannter Wert.
    let bild = bild_mit_sprache(&Cfg::haupt(), Some(Met::I32(-5)));
    let kopf = lesen(&bild).unwrap();
    assert!(matches!(
        Vokabel::aus_kopf(&kopf),
        Err(Vokabelfehler::EosWert(-5))
    ));
    // Fremde Art: ein Bild, das eos nennt und Text meint, taugt nicht.
    let bild = bild_mit_sprache(&Cfg::haupt(), Some(Met::Text("Abschied".into())));
    let kopf = lesen(&bild).unwrap();
    assert!(matches!(
        Vokabel::aus_kopf(&kopf),
        Err(Vokabelfehler::FalscheArt {
            schlussel: "tokenizer.ggml.eos_token_id"
        })
    ));
}
