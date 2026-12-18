//! Goldproben des Compositors (M3-2): **erwartete Pixel**, nicht
//! „irgendwas wurde gemalt“. Jede Probe sagt, welche Farbe an welcher
//! Stelle stehen MUSS — und welche nicht.

use rossdisplay::flaeche::{Flaeche, TEXT};
use rossdisplay::font::{glyph, ERSETZUNG, GLYPH_BREITE, GLYPH_HOEHE, ZELLE_BREITE};
use rossdisplay::stapel::{Fehler, Fenster, Stapel, TITEL_BAND};
use rossdisplay::{DUNKEL, FOKUS, KOERPER, RAND, TITEL};

fn flaeche() -> Flaeche {
    Flaeche::neu(64, 32, DUNKEL)
}

#[test]
fn glyph_zeichnen_erwartete_pixel() {
    let mut f = flaeche();
    let weiß = [255, 255, 255, 255];
    f.text(0, 0, "!", weiß);
    // Ausrufezeichen: Strich mittig (Spalte 2), Lücke, Punkt.
    assert_eq!(f.pixel(2, 0), Some(weiß));
    assert_eq!(f.pixel(2, 4), Some(weiß));
    assert_eq!(f.pixel(2, 5), Some(DUNKEL), "unter dem Strich ist Luft");
    assert_eq!(f.pixel(2, 6), Some(weiß), "der Punkt");
    assert_eq!(f.pixel(0, 0), Some(DUNKEL), "neben dem Strich ist nichts");
}

#[test]
fn text_rueckt_pro_zelle_und_kennt_umlaut_und_ersatz() {
    let mut f = flaeche();
    let weiß = [255, 255, 255, 255];
    f.text(0, 0, "öΩ", weiß);
    // 'ö' bei x=0: Punkte-Zeile (0b01010), Spalten 1 und 3
    // (oberstes Bit = links).
    assert_eq!(f.pixel(1, 1), Some(weiß));
    assert_eq!(f.pixel(3, 1), Some(weiß));
    assert_eq!(f.pixel(2, 1), Some(DUNKEL), "zwischen den Punkten ist Luft");
    // 'Ω' ist nicht im Font -> ERSETZUNG: volles Rechteck ab x=ZELLE_BREITE.
    let x2 = ZELLE_BREITE as u32;
    assert_eq!(f.pixel(x2, 0), Some(weiß));
    assert_eq!(
        f.pixel(x2 + (GLYPH_BREITE as u32 - 1), GLYPH_HOEHE as u32 - 1),
        Some(weiß)
    );
    let voll = (0..GLYPH_BREITE)
        .flat_map(|rx| (0..GLYPH_HOEHE).map(move |ry| (rx, ry)))
        .all(|(rx, ry)| f.pixel(x2 + rx as u32, ry as u32) == Some(weiß));
    assert!(voll, "Ersetzung fuellt ihre Zelle");
}

#[test]
fn glyphen_sind_vollstaendig_fuer_druckbares_ascii() {
    for c in 0x20u8..=0x7E {
        let c = c as char;
        let g = glyph(c).expect("jedes druckbare ASCII-Zeichen ist im Font");
        assert_eq!(g.len(), GLYPH_HOEHE);
        // Kein Bit außerhalb der 5 breiten Spalten.
        for zeile in g {
            assert_eq!(zeile & 0b1110_0000, 0, "Bits rechts der Zelle bei {:?}", c);
        }
    }
    assert_eq!(
        glyph('ä').map(|g| g[1]),
        Some(0b01010),
        "Punkte ueber dem a"
    );
    assert_eq!(glyph('ß').map(|g| g[0]), Some(0b01100));
    assert!(
        glyph('\u{03A9}').is_none(),
        "nicht im Vorrat -> None (Ersetzung)"
    );
    assert_eq!(ERSETZUNG[0], 0b11111);
}

#[test]
fn rand_malt_nur_die_kanten() {
    let mut f = flaeche();
    f.rechteck(4, 4, 12, 8, KOERPER);
    f.rand(4, 4, 12, 8, FOKUS);
    assert_eq!(f.pixel(4, 4), Some(FOKUS), "Ecke");
    assert_eq!(f.pixel(15, 4), Some(FOKUS), "obere Kante rechts");
    assert_eq!(f.pixel(4, 11), Some(FOKUS), "linke Kante unten");
    assert_eq!(f.pixel(9, 7), Some(KOERPER), "innen bleibt Koerper");
    assert_eq!(f.pixel(3, 3), Some(DUNKEL), "ausserhalb unveraendert");
}

#[test]
fn setze_ausserhalb_schneidet_ab_ohne_panic() {
    let mut f = Flaeche::neu(2, 2, DUNKEL);
    f.setze(99, 99, FOKUS);
    f.rechteck(1, 1, 50, 50, FOKUS);
    assert_eq!(f.pixel(0, 0), Some(DUNKEL));
    assert_eq!(f.pixel(1, 1), Some(FOKUS));
    assert_eq!(f.pixel(2, 0), None, "kein Pixel jenseits der Flaeche");
    // Text, der ueber den Rand laeuft, verliert Pixel, nicht die Flaeche.
    let mut g = Flaeche::neu(4, 4, DUNKEL);
    g.text(2, 2, "A", FOKUS);
    // 'A' Zeile 0 = 0b01110 -> Spalten 1..3; Spalte 1 liegt bei x=3.
    assert_eq!(g.pixel(3, 2), Some(FOKUS), "der Teil im Rand");
    assert_eq!(g.pixel(0, 0), Some(DUNKEL), "der Rest unveraendert");
}

#[test]
fn stapel_malt_von_hinten_nach_vorn() {
    let mut s = Stapel::neu();
    let mut hinten = Fenster::neu(1, "Hinten", 0, 0, 20, 24);
    hinten.körper = [200, 0, 0, 255];
    s.öffnen(hinten).unwrap();
    s.öffnen(Fenster::neu(2, "Vorn", 10, 4, 20, 24)).unwrap();
    let mut f = flaeche();
    s.zeichne(&mut f);
    // Ueberlappung unterhalb des Titelbands: der Vordere malt drueber.
    assert_eq!(f.pixel(12, 16), Some(KOERPER));
    // Nur der Hintere reicht bis (2, 16) — sein roter Koerper bleibt.
    assert_eq!(f.pixel(2, 16), Some([200, 0, 0, 255]));
    // Titelband des Vordersten ueberdeckt dessen eigene obere Zeile.
    assert_eq!(f.pixel(12, 4 + TITEL_BAND - 1), Some(TITEL));
    // Grundton ausserhalb beider Fenster.
    assert_eq!(f.pixel(60, 30), Some(DUNKEL));
}

#[test]
fn fokus_ist_immer_das_vorderste_und_ring_strahlt() {
    let mut s = Stapel::neu();
    s.öffnen(Fenster::neu(1, "Eins", 0, 0, 12, 10)).unwrap();
    s.öffnen(Fenster::neu(2, "Zwei", 20, 0, 12, 10)).unwrap();
    // Oeffnen gibt dem Neuen den Fokus: Gold bei Zwei, Grau bei Eins.
    let mut f = flaeche();
    s.zeichne(&mut f);
    assert_eq!(f.pixel(20, 0), Some(FOKUS));
    assert_eq!(f.pixel(0, 0), Some(RAND));
    s.nach_vorne(1).unwrap(); // Anheften ohne Klick -> Fokus bleibt bei Zwei.
    assert_eq!(s.fokussiert().map(|x| x.id), Some(2));
    // Klick trifft das VORDERSTE Fenster an der Ueberlappung.
    s.öffnen(Fenster::neu(3, "Ueberall", 5, 5, 30, 10)).unwrap();
    assert_eq!(s.klicke(6, 6), Some(3));
    assert_eq!(s.fokussiert().map(|x| x.id), Some(3));
    s.schließen(3).unwrap();
    assert_eq!(s.klicke(1, 1), Some(1), "Eins ist jetzt das vorderste dort");
    s.zeichne(&mut f);
    assert_eq!(f.pixel(0, 0), Some(FOKUS), "Zeichnen folgt dem Fokus");
    assert_eq!(f.pixel(20, 0), Some(RAND), "der Alte Ring verblasst");
}

#[test]
fn tab_pflegt_den_fokus_ring() {
    let mut s = Stapel::neu();
    assert_eq!(s.fokus_weiter().err(), Some(Fehler::KeinFenster));
    s.öffnen(Fenster::neu(1, "A", 0, 0, 8, 8)).unwrap();
    s.öffnen(Fenster::neu(2, "B", 10, 0, 8, 8)).unwrap();
    s.öffnen(Fenster::neu(3, "C", 20, 0, 8, 8)).unwrap();
    // Oeffnen fokussierte 3 (vorderstes) — weiter schliesst den Ring: 1.
    assert_eq!(s.fokus_weiter().unwrap(), 1);
    assert_eq!(s.fokus_weiter().unwrap(), 2);
    assert_eq!(s.fokus_weiter().unwrap(), 3);
    assert_eq!(s.fokus_weiter().unwrap(), 1);
}

#[test]
fn fenster_sind_eindeutig_und_fokus_followt_dem_schliessen() {
    let mut s = Stapel::neu();
    s.öffnen(Fenster::neu(7, "Sieben", 0, 0, 16, 12)).unwrap();
    assert_eq!(
        s.öffnen(Fenster::neu(7, "Nochmal", 0, 0, 16, 12)).err(),
        Some(Fehler::FensterVorhanden)
    );
    assert_eq!(s.schließen(8).err(), Some(Fehler::FensterFehlt));
    s.schieben(7, 3, 4).unwrap();
    assert_eq!(s.finde(7).map(|f| (f.x, f.y)), Some((3, 4)));
    assert_eq!(s.klicke(1, 1), None, "Klick ins Leere laesst den Fokus");
    assert_eq!(s.fokussiert().map(|f| f.id), Some(7));
    // Geschlossen -> kein Fokus mehr.
    s.schließen(7).unwrap();
    assert_eq!(s.fokussiert().map(|f| f.id), None);
    assert_eq!(s.zahl(), 0);
}

#[test]
fn titel_text_erscheint_im_band() {
    let mut s = Stapel::neu();
    s.öffnen(Fenster::neu(1, "A", 2, 2, 24, 16)).unwrap();
    let mut f = flaeche();
    s.zeichne(&mut f);
    // Titel 'A' beginnt bei x = 2+2 = 4, y = 2+1 = 3.
    // A-Zeile 0 = 0b01110 -> Spalten 1,2,3 in TEXT-Weiss:
    assert_eq!(f.pixel(5, 3), Some(TEXT));
    assert_eq!(f.pixel(6, 3), Some(TEXT));
    assert_eq!(f.pixel(7, 3), Some(TEXT));
    assert_eq!(f.pixel(4, 3), Some(TITEL), "Spalte 0 der Zelle bleibt Band");
    // A-Querbalken (Zeile 3 = 0b11111) bei y = 3+3 = 6: alle fuenf Spalten.
    for rx in 0..5u32 {
        assert_eq!(
            f.pixel(4 + rx, 6),
            Some(TEXT),
            "Querbalken bei x={}",
            4 + rx
        );
    }
}
