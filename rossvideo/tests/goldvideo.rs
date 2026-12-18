//! Goldproben (M3-6): Die drei Zeugen treffen sich. `scripts/mkmjpeg.py`
//! schreibt JPEGs von Hand (eigenständige Zweit-Implementierung nach
//! ITU-T.81 Annex K), `rossvideo` muss sie treffen — und die erwarteten
//! Farben stehen in diesem Test, weil die Vorlage sie kannte, bevor ein
//! Decoder existierte. Was beide behaupten, ist Format; wo sie
//! auseinanderlaufen, ist ein Fehler.

use rossvideo::{dekodieren, Takt};

fn sonde(name: &str) -> Vec<u8> {
    let pfad = format!("{}/testfixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&pfad).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Mittelwert aller Pixel eines einfarbigen Bildes.
fn mittel(b: &rossvideo::Bild) -> (i32, i32, i32) {
    let n = usize::from(b.breite) * usize::from(b.hoehe);
    let (mut r, mut g, mut bl) = (0i64, 0i64, 0i64);
    for p in b.rgb.as_chunks::<3>().0 {
        r += i64::from(p[0]);
        g += i64::from(p[1]);
        bl += i64::from(p[2]);
    }
    (
        (r / n as i64) as i32,
        (g / n as i64) as i32,
        (bl / n as i64) as i32,
    )
}

/// Toleranz: JPEG ist verlustbehaftet — aber ein 4:4:4-Rundlauf durch
/// DCT, Quantisierung (Annex-K-Felder) und Huffman darf nur wenige
/// Einheiten kosten.
const TOL: i32 = 8;

fn nah(wert: i32, soll: i32) {
    assert!((wert - soll).abs() <= TOL, "_farbe {wert} statt {soll}_");
}

#[test]
fn rot_trift_rot() {
    let b = dekodieren(&sonde("probe-rot.jpg")).expect("rot-dekodierung");
    assert_eq!((b.breite, b.hoehe), (16, 16));
    let (r, g, bl) = mittel(&b);
    nah(r, 255);
    nah(g, 0);
    nah(bl, 0);
}

#[test]
fn gruen_und_blau_treffen() {
    let (r, g, bl) = mittel(&dekodieren(&sonde("probe-gruen.jpg")).expect("gruen"));
    nah(r, 0);
    nah(g, 255);
    nah(bl, 0);
    let (r, g, bl) = mittel(&dekodieren(&sonde("probe-blau.jpg")).expect("blau"));
    nah(r, 0);
    nah(g, 0);
    nah(bl, 255);
}

#[test]
fn weiss_schwarz_grau() {
    let (r, g, bl) = mittel(&dekodieren(&sonde("probe-weiss.jpg")).expect("weiss"));
    nah(r, 255);
    nah(g, 255);
    nah(bl, 255);
    let (r, g, bl) = mittel(&dekodieren(&sonde("probe-schwarz.jpg")).expect("schwarz"));
    nah(r, 0);
    nah(g, 0);
    nah(bl, 0);
    let (r, g, bl) = mittel(&dekodieren(&sonde("probe-grau.jpg")).expect("grau"));
    nah(r, 128);
    nah(g, 128);
    nah(bl, 128);
    // Grau ist der Symmetrietest: alle Kanäle dürfen nicht auseinanderlaufen.
    assert!(
        (r - g).abs() <= 2 && (g - bl).abs() <= 2,
        "grau kippt: {r},{g},{bl}"
    );
}

#[test]
fn film_zeigt_bewegung() {
    let a = dekodieren(&sonde("film-0.jpg")).expect("rahmen 0");
    let b = dekodieren(&sonde("film-1.jpg")).expect("rahmen 1");
    let c = dekodieren(&sonde("film-2.jpg")).expect("rahmen 2");
    assert_eq!((a.breite, a.hoehe), (64, 48));
    assert_eq!((b.breite, b.hoehe), (64, 48));
    assert_eq!((c.breite, c.hoehe), (64, 48));
    // Die Bänder wandern: je zwei Rahmen unterscheiden sich deutlich.
    assert!(a.unterschied(&b).unwrap() > 20, "0 gegen 1 zu ruhig");
    assert!(b.unterschied(&c).unwrap() > 20, "1 gegen 2 zu ruhig");
    assert_eq!(a.unterschied(&a), Some(0), "sich selbst gegen");
    // Farbzuordnung: bei Rahmen 0 liegt oben (Zeile 6) das rote Band;
    // bei Rahmen 2 ist dort unten das grüne und in der Mitte das blaue
    // eingewandert — dieselbe Stelle, andere Farbe: Bewegung.
    let (r0, g0, b0) = a.pixel(2, 6);
    assert!(
        r0 > 150 && g0 < 90 && b0 < 90,
        "Rahmen 0 oben nicht rot: {r0},{g0},{b0}"
    );
    let (r2, g2, b2) = c.pixel(2, 6);
    assert!(
        g2 > 120 && r2 < 90,
        "Rahmen 2 oben nicht gruen: {r2},{g2},{b2}"
    );
    let (r2, g2, b2) = c.pixel(2, 20);
    assert!(
        b2 > 150 && r2 < 90,
        "Rahmen 2 Mitte nicht blau: {r2},{g2},{b2}"
    );
}

#[test]
fn angehaengter_strom_liefert_erstes_bild() {
    let mut strom = sonde("film-0.jpg");
    strom.extend_from_slice(&sonde("film-1.jpg"));
    let b = dekodieren(&strom).expect("erster Rahmen");
    assert_eq!((b.breite, b.hoehe), (64, 48));
    // Es ist tatsächlich der erste: oben rot wie in film-0.
    let (r, g, bl) = b.pixel(2, 6);
    assert!(r > 150 && g < 90 && bl < 90, "{r},{g},{bl}");
}

// ------------------------------------------------------------ Ablehnungen
//
// Jede kaputte Datei nennt ihren Grund — das ist das Geschäftsmodell
// des Decoders, nicht das Bild.

#[test]
fn lehnt_fremde_profil_ab() {
    let grund = sonde("probe-rot.jpg");
    // Kein JPEG überhaupt.
    assert_eq!(
        dekodieren(b"willkuerliche datei").unwrap_err(),
        rossvideo::Fehler::KeineSoi
    );
    // SOF0 → SOF2 (progressiv): den Marken-Code hinter dem 0xFF ändern.
    let mut prog = grund.clone();
    let stelle = find_marke(&prog, 0xC0);
    prog[stelle + 1] = 0xC2;
    assert!(matches!(
        dekodieren(&prog).unwrap_err(),
        rossvideo::Fehler::Profil(_)
    ));
    // Abtastung 1×1 → 2×1: das Sampling-Byte der ersten Komponente im
    // SOF (Payload: Präzision 1 + Höhe 2 + Breite 2 + Anzahl 1 + Kennung 1).
    let mut samp = grund.clone();
    let stelle = find_marke(&samp, 0xC0);
    samp[stelle + 2 + 2 + 6 + 1] = 0x21;
    assert!(matches!(
        dekodieren(&samp).unwrap_err(),
        rossvideo::Fehler::Profil(_)
    ));
}

#[test]
fn lehnt_abgebrochene_stroeme_ab() {
    let grund = sonde("probe-rot.jpg");
    // Mitten im Datenstrom abgeschnitten: Blende fehlt.
    let ab = &grund[..grund.len() - 20];
    let f = dekodieren(ab).unwrap_err();
    assert!(
        matches!(
            f,
            rossvideo::Fehler::Abgeschnitten | rossvideo::Fehler::DatenStromEnde
        ),
        "{f:?}"
    );
    // Tabelle abgehauen: hinter DHT abschneiden.
    let stelle = find_marke(&grund, 0xDA);
    let f = dekodieren(&grund[..stelle]).unwrap_err();
    assert!(
        matches!(
            f,
            rossvideo::Fehler::Abgeschnitten | rossvideo::Fehler::DatenStromEnde
        ),
        "{f:?}"
    );
}

#[test]
fn lehnt_widersprueche_ab() {
    let grund = sonde("probe-rot.jpg");
    // Erste DHT ist die DC-Tafel: ein HUFFVAL-Wert 0x40 wäre Kategorie
    // 64 — außerhalb dessen, was ein DC-Koeffizent je braucht.
    let mut kaputt = grund.clone();
    let stelle = find_marke(&kaputt, 0xC4);
    let erster_wert = stelle + 2 + 2 + 1 + 16; // Kennung + 16 BITS
    kaputt[erster_wert] = 0x40;
    assert!(matches!(
        dekodieren(&kaputt).unwrap_err(),
        rossvideo::Fehler::Tabelle(_)
    ));
    // DQT: der erste Quantisierungswert auf Null — Division wäre Raterei.
    let mut null = grund.clone();
    let stelle = find_marke(&null, 0xDB);
    null[stelle + 2 + 2 + 1] = 0x00; // hinter Kennung: erster Wert
    assert_eq!(
        dekodieren(&null).unwrap_err(),
        rossvideo::Fehler::Tabelle("Quantisierung mit Null")
    );
    // Zweite SOI direkt vor dem Bild.
    let mut doppel = vec![0xFF, 0xD8];
    doppel.extend_from_slice(&grund);
    assert!(matches!(
        dekodieren(&doppel).unwrap_err(),
        rossvideo::Fehler::Profil(_)
    ));
}

/// Fundstelle der Marke `code` (das 0xFF davor), Suche von vorn.
fn find_marke(daten: &[u8], code: u8) -> usize {
    let von = if code == 0xD9 || code == 0xDA {
        // EOI/SOS: Suche hinter dem Kopf, sonst trifft 0xFFD8 am Anfang.
        2
    } else {
        2
    };
    for i in von..daten.len().saturating_sub(1) {
        if daten[i] == 0xFF && daten[i + 1] == code {
            return i;
        }
    }
    panic!("Marke {code:#04x} nicht gefunden");
}

// ------------------------------------------------------------------ Takt

#[test]
fn takt_stellt_blenden_nach_proben() {
    // 8000 Proben/s, 10 Blenden/s → Blende alle 800 Proben.
    let t = Takt::neu(8000, 10, 3).expect("takt");
    assert_eq!(t.schritt(), 800);
    assert_eq!(t.rahmen(0), 0);
    assert_eq!(t.rahmen(799), 0);
    assert_eq!(t.rahmen(800), 1);
    assert_eq!(t.rahmen(1600), 2);
    assert_eq!(t.rahmen(2399), 2);
    // Über den Abspann hinaus: letzte Blende bleibt stehen.
    assert_eq!(t.rahmen(999999), 2);
    assert!(!t.fertig(2399));
    assert!(t.fertig(2400));
    assert_eq!(t.dauer_proben(), 2400);
    assert_eq!(t.promille(1200), 500);
    assert_eq!(t.promille(999999), 1000);
}

#[test]
fn takt_verwirft_unmoegliches() {
    assert!(Takt::neu(0, 10, 3).is_none());
    assert!(Takt::neu(8000, 0, 3).is_none());
    assert!(Takt::neu(8000, 10, 0).is_none());
    assert!(Takt::neu(4000, 8000, 2).is_none()); // Schritt wäre 0
}
