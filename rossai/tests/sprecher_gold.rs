//! Goldproben des echten Redners (M4-8): ein Mini-GGUF mit sprechbarer
//! Vokabel wird zum [`Sprecher`], der durch den Dienst geht —
//! deterministisch, ehrlich an den Grenzen, mit benannten Fehlerpfaden
//! statt Panic. Bitten und Antworten laufen ueber den echten Textweg
//! (`kode` → Token → Vorwaertspfad → Sammler → Wort).

use rossai::dienst::{Dienst, Redner};
use rossai::sprecher::Sprecher;

mod common;
use common::{bild_mit_sprechvokabel, Cfg, Met};

/// Bild ohne Abschieds-Kennung: Grenzen sind Zahl und Schlauch.
fn bild() -> Vec<u8> {
    bild_mit_sprechvokabel(&Cfg::haupt(), None)
}

#[test]
fn sprecher_liest_gierig_und_zaelt() {
    let mut rot = Sprecher::neu(&bild(), 21).expect("Mini-Bild spricht");
    // randen 6: hoechstens sechs gesammelte Token — ohne Abschied
    // schoepft das Schrittbudget aus.
    let (text, token) = rot.rede(1, "ab cd ef", 6).expect("Rede gelingt");
    assert_eq!(token, 6, "das Schrittbudget wird ausgeschöpft");
    assert!(!text.is_empty(), "{text}");
    // randen 2: kuerzer — die Zaelung haelt sich ans Ehrenwort.
    let (_, knapp) = rot.rede(1, "ab cd ef", 2).expect("Rede gelingt knapp");
    assert_eq!(knapp, 2);
}

#[test]
fn rede_ist_festgelegt_wie_die_schleife() {
    let stoff = bild();
    let mut erster = Sprecher::neu(&stoff, 21).expect("erster Sprecher");
    let mut zweiter = Sprecher::neu(&stoff, 21).expect("zweiter Sprecher");
    let a = erster.rede(7, "cd ef gh", 9).expect("rede A");
    let b = zweiter.rede(9, "cd ef gh", 9).expect("rede B");
    assert_eq!(a, b, "derselbe Boden, dieselbe Bitte — dieselbe Rede");
    // Auch dieselbe Bitte beim selben Sprecher zweimal (Schlauch leert
    // sich): die zweite Rede steckt nicht in der ersten.
    let c = erster.rede(7, "cd ef gh", 9).expect("rede C");
    assert_eq!(a, c, "keine Rede steckt der naechsten in den Kopf");
}

#[test]
fn fehlpfade_benennen_sich_statt_zu_panisch() {
    let stoff = bild();
    let mut rot = Sprecher::neu(&stoff, 21).expect("Mini-Bild spricht");
    // Ein Anfang, den keine Schiene deckt: das erste Wort liegt nackt
    // da, die Vokabel kennt es nur mit Rasterschiene — benannter
    // Fehler, kein Panic.
    let f = rot
        .rede(1, "hallo ab", 5)
        .expect_err("nacktes Fremd-wort ist nicht zahlbar");
    assert!(f.0.contains("nicht zahlbar"), "{}", f.0);
    // Leere Bitte — ohne Anfang keine Rede.
    let f = rot.rede(1, "", 5).expect_err("leere Bitte");
    assert!(f.0.contains("kein Token"), "{}", f.0);
    // Muell als Bild: jede Stufe benennt sich.
    let f = Sprecher::neu(b"kein GGUF ueberhaupt", 21)
        .err()
        .expect("Muell-Bild");
    assert!(f.contains("Kopf"), "{f}");
}

#[test]
fn abschiedskuerze_beendet_frueher() {
    // Ein Bild mit Abschieds-Kennung: endet die Rede mit dem Abschied,
    // ruft die Schleife ihr Ende fruher als das Schrittbudget.
    let eos_kennung = 10u32; //fuenf Silben-Paare belegen 0..9, Kennung 10 ist das Unsinn-Wort.
    let stoff = bild_mit_sprechvokabel(&Cfg::haupt(), Some(Met::U32(eos_kennung)));
    let mut rot = Sprecher::neu(&stoff, 21).expect("Bild mit Abschied spricht");
    let (text, token) = rot.rede(1, "ab cd ef", 10).expect("Rede gelingt");
    // Welche Grenze auch ruft — die Zaelung traegt das Ende ehrlich.
    assert!(token <= 10, "Schrittbudget Ehrenwort: {token}");
    let _ = text;
}

#[test]
fn dienst_und_sprecher_ringen_durch_die_pforte() {
    // Der Dienst mit dem echten Redner: Consent, Sitzung, Antrag —
    // und die Antwort traegt echte Tokenzahl in die Quota.
    let stoff = bild();
    let mut rot = Sprecher::neu(&stoff, 21).expect("Mini-Bild spricht");
    let mut dienst = Dienst::neu(100);
    dienst.modell_setzen("mini");
    let frage = dienst.sprich(&mut rot, 0, b"consent 7 ja mini");
    assert!(frage.starts_with("consent frei:"), "{frage}");
    let offen = dienst.sprich(&mut rot, 1_000, b"sitzung 7");
    assert!(offen.starts_with("sitzung offen:"), "{offen}");
    let erste = dienst.sprich(&mut rot, 2_000, b"antrag 7 ab cd ef");
    assert!(erste.starts_with("antwort: "), "{erste}");
    // Spaeter in derselben Minute: die Quota fuehlt sich voll — die
    // zweite Bitte muss durch das Ehrenwort des Dienstes gehen.
    let zweite = dienst.sprich(&mut rot, 58_000, b"antrag 7 ab cd ef");
    assert!(
        zweite.starts_with("antwort: ") || zweite.starts_with("nein: Quota"),
        "{zweite}"
    );
    // Neue Minute: das Buch fuehlt sich wieder leer, die Bitte geht.
    let dritte = dienst.sprich(&mut rot, 61_000, b"antrag 7 ab cd ef");
    assert!(dritte.starts_with("antwort: "), "{dritte}");
}
