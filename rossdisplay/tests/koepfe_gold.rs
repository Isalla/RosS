//! Goldproben der Koepfe (M5-3): Kopf-Register, Fensterbindung,
//! HiDPI-Stufen und Hotplug-Bergung — am Pixel, nicht am Wunsch.
//!
//! Vier Buergen:
//! 1. Register — jede Abweisung benannt (doppelte Id, Nullmass,
//!    Obergrenze, fremde Id); die Wand rueckt nach jeder Aenderung
//!    sauber zusammen, Punkttirol kennt jeden Kopf.
//! 2. Bindung — ein Fenster haengt an genau einem Kopf und erscheint
//!    nur dort (zwei koerpereigene Farben, gegenseitige Abwesenheit
//!    am Pixel gepinnt).
//! 3. HiDPI — Stufe 2 verstoerkt Rechteck, Rand (Linienstärke 2) und
//!    Glyphen (2x2-Block je Pixel) auf das Doppelte.
//! 4. Hotplug — abmelden birgt auf den groessten Kopf (geklemmt),
//!    ohne Kopf bleibt das Fenster obdachlos und der Fokus frei;
//!    die alte Einkopf-Sitte (zeichne malt alle) gilt unveraendert.

use rossdisplay::{
    Fenster, Flaeche, KopfFehler, Köpfe, Stapel, DUNKEL, FOKUS, KOERPER, KOPF_OBERGRENZE, RAND,
    TITEL,
};

const ROT: [u8; 4] = [180, 40, 40, 255];
const BLAU: [u8; 4] = [40, 60, 200, 255];

// ------------------------------------------------------------- Register

#[test]
fn register_weist_benannt_ab() {
    let mut köpfe = Köpfe::neu();
    assert!(köpfe.ist_leer());
    köpfe.anlegen(0, "GOP", 640, 480, 1).expect("erster Kopf");
    assert_eq!(
        köpfe.anlegen(0, "Fremd", 800, 600, 1),
        Err(KopfFehler::KopfVorhanden(0)),
        "Ids sind eindeutig"
    );
    assert_eq!(
        köpfe.anlegen(1, "Nichts", 0, 600, 1),
        Err(KopfFehler::Nullmaß(1)),
        "Nullbreite haengt nicht"
    );
    assert_eq!(
        köpfe.anlegen(2, "Stufe-Null", 800, 600, 0),
        Err(KopfFehler::Nullmaß(2)),
        "HiDPI 0 ist keine Stufe"
    );
    for id in 1..KOPF_OBERGRENZE as u64 {
        köpfe
            .anlegen(id, "K", 64, 64, 1)
            .expect("Menge bis Obergrenze");
    }
    assert_eq!(köpfe.anzahl(), KOPF_OBERGRENZE);
    assert_eq!(
        köpfe.anlegen(99, "Zuviel", 64, 64, 1),
        Err(KopfFehler::Obergrenze),
        "der Compositor stapelt nicht unendlich"
    );
    assert_eq!(
        köpfe.abmelden(77),
        Err(KopfFehler::KopfFehlt(77)),
        "fremde Id bleibt fremd"
    );
}

#[test]
fn wand_liest_und_findet_punkte() {
    let mut köpfe = Köpfe::neu();
    köpfe.anlegen(0, "links", 640, 480, 1).unwrap();
    köpfe.anlegen(1, "mitte", 800, 600, 1).unwrap();
    köpfe.anlegen(2, "rechts", 512, 512, 1).unwrap();
    assert_eq!(köpfe.wand_breite(), 640 + 800 + 512);
    assert_eq!(köpfe.wand_höhe(), 600, "die hoechste Kante zaehlt");
    // Kopf-Mittelpunkte.
    assert_eq!(köpfe.punkt_auf_kopf(320, 240), Some(0));
    assert_eq!(köpfe.punkt_auf_kopf(640 + 400, 300), Some(1));
    assert_eq!(köpfe.punkt_auf_kopf(640 + 800 + 256, 256), Some(2));
    // Die linke Kante gehoert dem rechten Kopf; unter einer kurzen
    // Kante ist die Wand leer.
    assert_eq!(köpfe.punkt_auf_kopf(640, 10), Some(1));
    assert_eq!(köpfe.punkt_auf_kopf(320, 550), None);
    // Abmelden — die Wand rueckt zusammen, die Tirol gilt neu.
    köpfe.abmelden(1).expect("mitte fort");
    assert_eq!(köpfe.wand_breite(), 640 + 512);
    assert_eq!(
        köpfe.punkt_auf_kopf(640 + 256, 256),
        Some(2),
        "rechts rueckt vor"
    );
    assert_eq!(köpfe.punkt_auf_kopf(700, 10), Some(2));
}

// -------------------------------------------------------------- Bindung

#[test]
fn fenster_malen_nur_auf_ihrem_kopf() {
    let mut köpfe = Köpfe::neu();
    köpfe.anlegen(0, "gross", 200, 100, 1).unwrap();
    köpfe.anlegen(1, "klein", 100, 100, 1).unwrap();
    let mut stapel = Stapel::neu();
    let mut w1 = Fenster::auf_kopf(1, "Eins", 10, 10, 80, 40, 0);
    w1.körper = ROT;
    let mut w2 = Fenster::auf_kopf(2, "Zwei", 5, 5, 60, 30, 1);
    w2.körper = BLAU;
    stapel.öffnen(w1).unwrap();
    stapel.öffnen(w2).unwrap();

    // Kopf 0: Rot steht, Blau fehlt — w2s Koerperlage bleibt Grund.
    let mut f0 = Flaeche::neu(200, 100, DUNKEL);
    stapel.zeichne_kopf(&mut f0, &köpfe, 0);
    assert_eq!(f0.pixel(30, 30), Some(ROT), "w1 koerper auf Kopf 0");
    assert_eq!(f0.pixel(150, 50), Some(DUNKEL), "Kopf 0 kennt kein Blau");

    // Kopf 1: Blau steht, Rot fehlt. (80,30) liegt in w1s Rechteck,
    // aber ausserhalb von w2 — dort darf nur Grundfarbe stehen.
    let mut f1 = Flaeche::neu(100, 100, DUNKEL);
    stapel.zeichne_kopf(&mut f1, &köpfe, 1);
    assert_eq!(f1.pixel(20, 25), Some(BLAU), "w2 koerper auf Kopf 1");
    assert_eq!(f1.pixel(80, 30), Some(DUNKEL), "Kopf 1 kennt kein Rot");

    // Fokus = vorderstes Fenster (w2) — sein Ring ist Gold, w1s grau.
    assert_eq!(f0.pixel(10, 10), Some(RAND), "w1 ohne Fokus: grauer Ring");
    assert_eq!(f1.pixel(5, 5), Some(FOKUS), "w2 mit Fokus: Goldring");

    // Fenster wandern: setze_kopf + umzeichnen auf den anderen Kopf.
    stapel.setze_kopf(1, 1).expect("w1 nach Kopf 1");
    stapel.schieben(1, 2, 60).expect("w1 rueckt");
    let mut f1b = Flaeche::neu(100, 100, DUNKEL);
    stapel.zeichne_kopf(&mut f1b, &köpfe, 1);
    assert_eq!(f1b.pixel(10, 75), Some(ROT), "w1 haengt jetzt an Kopf 1");
    assert_eq!(f1b.pixel(20, 25), Some(BLAU), "w2 bleibt");
    let mut f0b = Flaeche::neu(200, 100, DUNKEL);
    stapel.zeichne_kopf(&mut f0b, &köpfe, 0);
    assert_eq!(f0b.pixel(30, 30), Some(DUNKEL), "Kopf 0 hat w1 hergegeben");
    assert_eq!(
        stapel.setze_kopf(9, 0),
        Err(rossdisplay::Fehler::FensterFehlt),
        "fremde Fenster-Id bleibt fremd"
    );
}

// ---------------------------------------------------------------- HiDPI

#[test]
fn hidpi_stufe_verstaerkt_auf_den_kopf() {
    let mut köpfe = Köpfe::neu();
    // Physisch 400x200, Stufe 2 → logisch 200x100.
    köpfe.anlegen(0, "scharf", 400, 200, 2).unwrap();
    let k = köpfe.kopf(0).unwrap();
    assert_eq!((k.logik_breite(), k.logik_höhe()), (200, 100));
    assert!(k.trägt(10, 10, 50, 20), "logisch passt");
    assert!(!k.trägt(10, 10, 195, 20), "logisch ueber den Rand");

    let mut stapel = Stapel::neu();
    stapel
        .öffnen(Fenster::auf_kopf(1, "AB", 10, 10, 50, 20, 0))
        .unwrap();
    let mut f = Flaeche::neu(400, 200, DUNKEL);
    stapel.zeichne_kopf(&mut f, &köpfe, 0);
    // Fenster liegt physisch bei (20,20), 100x40; Titelband 18 hoch.
    assert_eq!(f.pixel(70, 50), Some(KOERPER), "Koerper doppelt so breit");
    // Rand: Stufe 2 = zwei Pixel dick — innen (21,21) Ring, ab (22,22) Koerper.
    assert_eq!(f.pixel(20, 30), Some(FOKUS), "Ringaussenkante Gold");
    assert_eq!(
        f.pixel(21, 30),
        Some(FOKUS),
        "Ring zweite Zeile — dicker Rand"
    );
    assert_eq!(f.pixel(22, 30), Some(TITEL), "darunter Titelband");
    // Glyph 'A' Kopfzeile: bei Stufe 2 brennen 2x2-Blocke — das erste
    // brennende Pixel der Glyphe beginnt Zelle+2 nach rechts.
    // textx = (10+2)*2 = 24, texty = (10+1)*2 = 22; 'A' obere Zeile:
    // Spalten 1,2,3 der 5er-Breite → x = 24 + 1*2 = 26 (Block 26..27, 22..23).
    assert_eq!(
        f.pixel(26, 22),
        Some(rossdisplay::TEXT),
        "A-Balken, Block links"
    );
    assert_eq!(
        f.pixel(27, 23),
        Some(rossdisplay::TEXT),
        "derselbe Block, unten rechts"
    );
    assert_eq!(f.pixel(24, 22), Some(TITEL), "vor dem Block: reines Band");
    assert_eq!(
        f.pixel(26, 24),
        Some(TITEL),
        "unter dem Block: neues Glyphenpixel"
    );
}

// --------------------------------------------------------------- Hotplug

#[test]
fn abmelden_birgt_fenster_und_klemmt() {
    let mut köpfe = Köpfe::neu();
    köpfe.anlegen(0, "klein", 100, 100, 1).unwrap();
    köpfe.anlegen(1, "gross", 200, 100, 1).unwrap();
    let mut stapel = Stapel::neu();
    let mut w1 = Fenster::auf_kopf(1, "Wandrer", 50, 10, 80, 40, 0);
    w1.körper = ROT;
    let w2 = Fenster::auf_kopf(2, "Riese", 60, 60, 400, 400, 0);
    stapel.öffnen(w1).unwrap();
    stapel.öffnen(w2).unwrap();
    stapel.klicke(55, 15); // trifft nur w1 — der Riese beginnt bei (60,60).
    assert_eq!(stapel.fokussiert().map(|f| f.id), Some(1));

    köpfe.abmelden(0).expect("kleiner Kopf fort");
    let umzüge = stapel.bergen(&köpfe);
    assert_eq!(umzüge, 2, "beide Fenster des verlorenen Kopfes wandern");
    assert_eq!(stapel.obdachlose(), 0);
    let gerettet = stapel.finde(1).expect("w1 lebt");
    assert_eq!(gerettet.kopf, 1, "Bergung auf den groessten Kopf");
    assert_eq!(
        (gerettet.x, gerettet.y),
        (50, 10),
        "Platz passte — unangetastet"
    );
    let riese = stapel.finde(2).expect("w2 lebt");
    assert_eq!(
        (riese.breite, riese.höhe, riese.x, riese.y),
        (200, 100, 0, 0),
        "der Riese wird auf den Zielkopf geklemmt"
    );
    assert_eq!(
        stapel.fokussiert().map(|f| f.id),
        Some(1),
        "Fokus wandert mit, er ist weiterhin sichtbar"
    );
}

#[test]
fn ohne_koepfe_bleibt_obdachlos_und_der_frei() {
    let mut köpfe = Köpfe::neu();
    köpfe.anlegen(0, "einziger", 100, 100, 1).unwrap();
    let mut stapel = Stapel::neu();
    stapel
        .öffnen(Fenster::auf_kopf(1, "Heim", 5, 5, 40, 20, 0))
        .unwrap();
    assert_eq!(stapel.fokussiert().map(|f| f.id), Some(1));

    köpfe.abmelden(0).expect("letzter Kopf fort");
    assert!(
        köpfe.ist_leer(),
        "Register meldet leer — Wirt gibt an Konsole zurueck"
    );
    assert_eq!(stapel.bergen(&köpfe), 0, "kein Ziel, keine Umzuege");
    assert_eq!(
        stapel.obdachlose(),
        1,
        "Fenster bleibt obdachlos, nicht geloescht"
    );
    assert_eq!(
        stapel.fokussiert().map(|f| f.id),
        None,
        "§21: ein obdachloser Fokus wird frei — unsichtbar ist unbedienbar"
    );

    // Hotplug an: neuer Kopf kommt spaeter dazu, Bergung holt heim.
    köpfe.anlegen(7, "ersatz", 120, 80, 1).unwrap();
    assert_eq!(stapel.bergen(&köpfe), 1, "Heimholung nach Anmelden");
    assert_eq!(stapel.finde(1).unwrap().kopf, 7);
    assert_eq!(
        stapel.fokus_weiter().ok(),
        Some(1),
        "der freie Fokus findet das Fenster wieder"
    );
}

#[test]
fn einkopf_sitte_malt_alle_unveraendert() {
    // Die alte Regel gilt weiter: zeichne kennt keine Koepfe und malt
    // alles — auch obdachlose Fenster (kein Kopf wurde je angelegt).
    let mut stapel = Stapel::neu();
    stapel
        .öffnen(Fenster::neu(1, "Konsole", 40, 40, 240, 120))
        .unwrap();
    assert_eq!(stapel.obdachlose(), 1, "neu() ist obdachlos per Definition");
    let mut f = Flaeche::neu(640, 480, DUNKEL);
    stapel.zeichne(&mut f);
    assert_eq!(f.pixel(40, 40), Some(FOKUS), "Goldring bei (40,40) wie je");
    assert_eq!(f.pixel(100, 100), Some(KOERPER));
}
