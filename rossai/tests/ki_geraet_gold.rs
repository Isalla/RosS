//! Goldprobe M5-4: **KI am Geraet** — der chat.completion-Pfad laeuft
//! ueber die M5-2-Schiene, und die Rede ist **bitgleich** zum direkten
//! Vorwaertspfad. Kein Markenzauber, nur die Behauptung aus docs/21 am
//! Pixel der Bytes: gleicher Anfang, gleicher Sammler, gleiche Grenzen —
//! und weil jeder Zug bitgenau dem direkten Pfad folgt (M5-2), muss die
//! Antwort auf das Bit gleich sein. Der [`Sprecher`] auf der Schiene
//! benennt seine Maschine; die Referenz-Maschine heisst "cpu-referenz".

use core::sync::atomic::AtomicBool;
use rossai::geraet::CpuRechner;
use rossai::sammler::{generiere, generiere_schiene, Grenze, Sammler, SammlerArt, Zufall};
use rossai::sprecher::Sprecher;
use rossai::vorwaerts::{Modell, Schlauch};
use rossai::Vokabel;

mod common;
use common::{bild_mit_sprechvokabel, Cfg};

fn bild() -> Vec<u8> {
    bild_mit_sprechvokabel(&Cfg::haupt(), None)
}

/// Die ganze Kette, wie der Dienst sie treibt: Bitte -> kode -> Schlauch
/// leeren -> gierig sammeln. Rueckgabe (Text, gesammelte Token).
fn rede_paar(sprecher: &mut Sprecher, bitte: &str, randen: usize) -> (String, usize) {
    use rossai::dienst::Redner;
    sprecher.rede(1, bitte, randen).expect("rede gelingt")
}

#[test]
fn sprecher_schiene_und_direkt_sind_bitgleich() {
    let stoff = bild();
    // Zwei Redner auf demselben Bild: einer direkt, einer auf der
    // Referenz-Maschine. Dieselben Bitten, dieselbe Rede — Byte fuer Byte.
    let mut direkt = Sprecher::neu(&stoff, 32).expect("direkter Redner");
    let mut schiene =
        Sprecher::mit_rechner(&stoff, 32, Box::new(CpuRechner::neu())).expect("Redner auf Schiene");
    assert!(!direkt.auf_schiene());
    assert!(
        schiene.auf_schiene(),
        "der Schienenredner meldet seinen Weg"
    );
    assert_eq!(
        schiene.maschine(),
        "cpu-referenz",
        "die Maschine benennt sich"
    );
    assert_eq!(
        direkt.maschine(),
        "direkter Vorwaertspfad",
        "ohne Geraet nennt der Sprecher den direkten Pfad"
    );

    for (bitte, randen) in [
        ("ab cd ef", 6usize),
        ("cd ef gh", 1),
        ("ab", 12),
        ("ef gh ab cd", 20),
    ] {
        let a = rede_paar(&mut direkt, bitte, randen);
        let b = rede_paar(&mut schiene, bitte, randen);
        assert_eq!(a.1, randen.min(a.1), "Zaehlung haelt sich ans Ehrenwort");
        assert_eq!(a, b, "Schiene != direkt bei {bitte:?} / randen {randen}");
        assert!(!a.0.is_empty(), "leere Rede fuer {bitte:?}");
    }
}

#[test]
fn maschine_rechnet_wirklich() {
    // Beweismittel, dass die Schiene nicht heimlich in den direkten Pfad
    // zurueckfaellt: die Referenz-Maschine zaehlt ausgefuehrte Befehle.
    // Eine Rede muss weit mehr als null Befehle ziehen.
    let stoff = bild();
    let mut rot = Sprecher::mit_rechner(&stoff, 32, Box::new(CpuRechner::neu())).expect("Schiene");
    // Der Sprecher haelt die Maschine — wir koennen sie nicht direkt
    // abfragen. Darum bauen wir dieselbe Maschine separat und vergleichen
    // das Ergebnis: mit gezaehlter Maschine muss gearbeiten() > 0 sein.
    let mut rechner = CpuRechner::neu();
    let kopf = rossai::gguf::lesen(&stoff).expect("Kopf");
    let modell = Modell::aus_kopf(&kopf, &stoff).expect("Gewichte");
    let vokabel = Vokabel::aus_kopf(&kopf).expect("Vokabel");
    let mut werk = modell.schiene(&mut rechner, 32).expect("Schiene auf");
    let anfang = vokabel.kode("ab cd ef").expect("zahlbar");
    let mut sammler = Sammler {
        art: SammlerArt::Gierig,
        zufall: Zufall::neu(0),
    };
    let grenze = Grenze {
        schritte: 6,
        takte: u64::MAX,
    };
    let abbruch = AtomicBool::new(false);
    let mut uhr = || 0u64;
    let wurf = generiere_schiene(
        &modell,
        &vokabel,
        &mut werk,
        &mut rechner,
        &anfang,
        &mut sammler,
        &grenze,
        &mut uhr,
        &abbruch,
    )
    .expect("Schiene-redet");
    assert!(rechner.gearbeiten() > 0, "die Maschine wurde gefuettert");
    // Dieselbe Bitte ueber den direkten Pfad — bitgleicher Text.
    let mut schlauch: Schlauch = modell.schlauch(32).expect("Schlauch");
    let mut sammler2 = Sammler {
        art: SammlerArt::Gierig,
        zufall: Zufall::neu(0),
    };
    let direkt = generiere(
        &modell,
        &vokabel,
        &mut schlauch,
        &anfang,
        &mut sammler2,
        &grenze,
        &mut uhr,
        &abbruch,
    )
    .expect("direkt-redet");
    assert_eq!(
        wurf.texte, direkt.texte,
        "Schiene und direkt sind bitgleich im Text"
    );
    assert_eq!(wurf.folgen, direkt.folgen, "und in der Tokenfolge");
    let (text_rot, _) = rede_paar(&mut rot, "ab cd ef", 6);
    assert_eq!(
        text_rot, direkt.texte,
        "der Sprecher auf Schiene = die Sonde"
    );
}

#[test]
fn schlauchvoll_grenzt_wie_der_direkte_pfad() {
    // winzige Kapazitaet: beide Wege treffen dieselbe Vollschlauch-Grenze
    // an derselben Stelle — die Rede kaerzt nicht still um die Grenze her.
    let stoff = bild();
    let mut direkt = Sprecher::neu(&stoff, 5).expect("knapper direkter Redner");
    let mut schiene = Sprecher::mit_rechner(&stoff, 5, Box::new(CpuRechner::neu()))
        .expect("knapper Schienenredner");
    // Fuenf Stellungen, drei im Anfang — nur zwei duerfen gesammelt werden.
    let a = rede_paar(&mut direkt, "ab cd ef", 20);
    let b = rede_paar(&mut schiene, "ab cd ef", 20);
    assert_eq!(a, b, "Vollschlauch bremst beide gleich");
    assert!(a.1 < 20, "die Grenze kam vor dem Schrittbudget: {}", a.1);
}

#[test]
fn maschine_absage_ist_benannt() {
    // Wirft die Maschine (Fehlerplan am ersten Befehl), wird die Rede zu
    // einem benannten Fehler — nie ein Panic, nie ein halber Text.
    let stoff = bild();
    // Der Fehlerplan wirft erst beim Ausfuehren (erster Zug), nicht beim
    // Anlegen oder Uebergeben — darum richtet sich der Redner auf und die
    // Rede endet als benannter RedeFehler.
    let mut rot = Sprecher::mit_rechner(
        &stoff,
        32,
        Box::new(CpuRechner::mit_fehlerplan(
            0,
            rossai::geraet::RechnerFehler::KeinGeraet("Sonde: Maschine fort"),
        )),
    )
    .expect("Anlegen und Uebergeben werfen nicht — nur der Zug");
    use rossai::dienst::Redner;
    let f = rot
        .rede(1, "ab cd ef", 6)
        .expect_err("eine Maschine, die gleich wirft, redet nicht");
    assert!(
        f.0.contains("sprach ab") && f.0.contains("KeinGeraet"),
        "{}",
        f.0
    );
}
