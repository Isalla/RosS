//! Goldproben der Compute-Schiene (M5-2): die Schiene muss dem
//! direkten Pfad bitgenau gleichen, und jeder Fehlgriff muss einen
//! Namen haben.
//!
//! Vier Buergen:
//! 1. Gleichheit — direkter Pfad und Schiene laufen dieselbe
//!    Tokenfolge Seite an Seite; die Logit-Bitmuster sind in jeder
//!    Stellung gleich, in Haupt- und in geteilter Ausgabeform.
//! 2. Zugzahl — ein Lauf an Stellung n hat eine festgelegte Zahl von
//!    Befehlen; die Maschine zaehlt mit. Jede Aenderung am Zug faellt auf.
//! 3. Handstufen — jeder Befehl wird an kleinen, auf dem Blatt
//!    nachrechenbaren Beispielen geprueft, dazu jede Randwacht
//!    (Puffer grenzt, Nullweite, fehlende Nummer).
//! 4. Fehlerpfade — Fehlerplan wirft die Schiene an jeder Stelle ab,
//!    ohne den Fuellstand zu heben; Token ueber dem Wortschatz, voller
//!    Schlauch und Nullkapazitaet sind benannte Fehler.

mod common;
use common::{bauen, mini, Cfg};
use rossai::geraet::{Befehl, CpuRechner, Rechner, RechnerFehler};
use rossai::gguf::lesen;
use rossai::vorwaerts::Modell;

fn pinne(w: &[f32]) -> Vec<u32> {
    w.iter().map(|x| x.to_bits()).collect()
}

fn modell_bauen(cfg: &Cfg) -> Modell {
    let (meta, tensoren, _) = mini(cfg);
    let bild = bauen(&meta, &tensoren);
    let kopf = lesen(&bild).expect("Mini-GGUF liesst sich");
    Modell::aus_kopf(&kopf, &bild).expect("Mini-Modell baut sich")
}

/// Zuglaenge eines Laufs an Stellung `stellung` fuer das Hauptmini:
/// 2 Kopf-Befehle, je Schicht 17 feste und koepfe * (stellung + 3),
/// am Ende 3.
fn zug_laenge(stellung: usize) -> usize {
    5 + 2 * (17 + 2 * (stellung + 3))
}

// ---------------------------------------------------------- Gleichheit

#[test]
fn schiene_gleicht_dem_direkten_pfad_bitgenau() {
    for cfg in [Cfg::haupt(), Cfg::geteilt()] {
        let modell = modell_bauen(&cfg);
        let mut schlauch = modell.schlauch(4).expect("Schlauch baut sich");
        let mut maschine = CpuRechner::neu();
        let mut werk = modell.schiene(&mut maschine, 4).expect("Schiene baut sich");
        for token in [4u32, 9, 0, 2] {
            let direkt = modell
                .vorwaerts(&mut schlauch, token)
                .expect("direkter Pfad");
            let schiene = modell
                .schiene_vorwaerts(&mut werk, &mut maschine, token)
                .expect("Schiene laeuft");
            assert_eq!(
                pinne(&direkt),
                pinne(&schiene),
                "Divergenz bei Token {token} (maschin: {})",
                maschine.maschine()
            );
            assert!(schiene.iter().all(|l| l.is_finite()));
            assert_eq!(werk.fuellen, schlauch.laenge());
        }
    }
}

#[test]
fn einzelne_stellung_startet_bei_kapazitaet_eins() {
    let cfg = Cfg::haupt();
    let modell = modell_bauen(&cfg);
    let mut schlauch = modell.schlauch(1).expect("Schlauch baut sich");
    let mut maschine = CpuRechner::neu();
    let mut werk = modell.schiene(&mut maschine, 1).expect("Schiene baut sich");
    let direkt = modell.vorwaerts(&mut schlauch, 7).expect("direkter Pfad");
    let schiene = modell
        .schiene_vorwaerts(&mut werk, &mut maschine, 7)
        .expect("Schiene laeuft");
    assert_eq!(pinne(&direkt), pinne(&schiene));
}

// ------------------------------------------------------------- Zugzahl

#[test]
fn zug_zahlt_festgelegte_befehlszahlen() {
    let cfg = Cfg::haupt();
    let modell = modell_bauen(&cfg);
    let mut maschine = CpuRechner::neu();
    let mut werk = modell.schiene(&mut maschine, 3).expect("Schiene baut sich");
    assert_eq!(maschine.gearbeiten(), 0, "nur Anlegen arbeitet nicht");
    let mut erwartet = 0usize;
    for stellung in 0..3 {
        let token = [4u32, 9, 0][stellung];
        modell
            .schiene_vorwaerts(&mut werk, &mut maschine, token)
            .expect("Schiene laeuft");
        erwartet += zug_laenge(stellung);
        assert_eq!(
            maschine.gearbeiten(),
            erwartet,
            "Zuglaenge an Stellung {stellung}"
        );
    }
}

// ------------------------------------------------------------ Handstufen

#[test]
fn befehle_handgerechnet() {
    let mut m = CpuRechner::neu();
    let a = m.puffer_anlegen(6).unwrap();
    let b = m.puffer_anlegen(6).unwrap();

    // Kopieren: a[1..3] nach b[0..2], b behält Rest.
    m.uebergeben(a, 0, &[1.0, 2.0, 3.0, 0.0, 0.0, 0.0]).unwrap();
    m.uebergeben(b, 0, &[9.0, 9.0, 9.0, 9.0, 0.0, 0.0]).unwrap();
    m.ausfuehren(&[Befehl::Kopieren {
        quelle: a,
        quelle_ab: 1,
        laenge: 2,
        ziel: b,
        ziel_ab: 0,
    }])
    .unwrap();
    assert_eq!(&m.ruecklesen(b, 4).unwrap(), &[2.0, 3.0, 9.0, 9.0]);

    // ZeilenProdukt: [[1,2],[3,4]] · [10,20] = [50, 110].
    m.uebergeben(a, 0, &[1.0, 2.0, 3.0, 4.0, 0.0, 0.0]).unwrap();
    m.uebergeben(b, 0, &[10.0, 20.0, 0.0, 0.0, 0.0, 0.0])
        .unwrap();
    m.ausfuehren(&[Befehl::ZeilenProdukt {
        matte: a,
        matte_ab: 0,
        zeilen: 2,
        spalten: 2,
        x: b,
        x_ab: 0,
        ziel: b,
    }])
    .unwrap();
    assert_eq!(&m.ruecklesen(b, 2).unwrap(), &[50.0, 110.0]);

    // ZeigerFenster: Reihen mit Schritt 3, mal Kehrwert 0.5 → [25, 55].
    m.uebergeben(a, 0, &[1.0, 2.0, 9.0, 3.0, 4.0, 9.0]).unwrap();
    m.uebergeben(b, 0, &[10.0, 20.0, 0.0, 0.0, 0.0, 0.0])
        .unwrap();
    m.ausfuehren(&[Befehl::ZeigerFenster {
        matte: a,
        matte_ab: 0,
        schritt: 3,
        zeilen: 2,
        spalten: 2,
        x: b,
        x_ab: 0,
        kehr: 0.5,
        ziel: b,
    }])
    .unwrap();
    assert_eq!(&m.ruecklesen(b, 2).unwrap(), &[25.0, 55.0]);

    // MittelRms: x=[2,2] · rsqrt(4) · 1 = [1, 1].
    m.uebergeben(a, 0, &[2.0, 2.0, 1.0, 1.0, 0.0, 0.0]).unwrap();
    m.ausfuehren(&[Befehl::MittelRms {
        x: a,
        gewicht: a,
        gewicht_ab: 2,
        laenge: 2,
        rand: 0.0,
        ziel: b,
    }])
    .unwrap();
    assert_eq!(&m.ruecklesen(b, 2).unwrap(), &[1.0, 1.0]);

    // Drehung bei Stellung 0: Paare (0, 1); Drehe dreht damit garnicht
    // und legt das Ergebnis von vorn in den Ziel-Puffer.
    m.uebergeben(a, 0, &[0.5, 0.25, 7.0, 8.0, 9.0, 10.0])
        .unwrap();
    m.uebergeben(b, 0, &[0.0; 6]).unwrap();
    m.ausfuehren(&[
        Befehl::Drehung {
            stellung: 0.0,
            stufen: a,
            anzahl: 2,
            ziel: b,
        },
        Befehl::Drehe {
            werte: a,
            ab: 2,
            laenge: 4,
            halbe: 2,
            drehung: b,
            ziel: b,
        },
    ])
    .unwrap();
    assert_eq!(&m.ruecklesen(b, 4).unwrap(), &[7.0, 8.0, 9.0, 10.0]);
    assert_eq!(
        &m.ruecklesen(a, 6).unwrap(),
        &[0.5, 0.25, 7.0, 8.0, 9.0, 10.0]
    );

    // Weichmax: drei gleiche Werte normieren zu je einem Drittel.
    m.uebergeben(a, 0, &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0]).unwrap();
    m.ausfuehren(&[Befehl::Weichmax {
        werte: a,
        ab: 0,
        laenge: 3,
    }])
    .unwrap();
    let drittel = 1.0f32 / 3.0;
    assert_eq!(&m.ruecklesen(a, 3).unwrap(), &[drittel, drittel, drittel]);

    // SwiGlu: silu(0) · u = 0.
    m.uebergeben(a, 0, &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0]).unwrap();
    m.uebergeben(b, 0, &[5.0, 7.0, 0.0, 0.0, 0.0, 0.0]).unwrap();
    m.ausfuehren(&[Befehl::SwiGlu {
        tor: a,
        heben: b,
        laenge: 2,
        ziel: b,
    }])
    .unwrap();
    assert_eq!(&m.ruecklesen(b, 2).unwrap(), &[0.0, 0.0]);

    // AnteilAdd: Kehrzahl liest die Maschine aus kehr_aus[2] = 2.5.
    m.uebergeben(a, 0, &[10.0, 20.0, 2.5, 0.0, 0.0, 0.0])
        .unwrap();
    m.uebergeben(b, 0, &[1.0, 2.0, 3.0, 0.0, 0.0, 0.0]).unwrap();
    m.ausfuehren(&[Befehl::AnteilAdd {
        quelle: a,
        quelle_ab: 0,
        kehr_aus: a,
        kehr_ab: 2,
        laenge: 2,
        ziel: b,
        ziel_ab: 0,
    }])
    .unwrap();
    assert_eq!(&m.ruecklesen(b, 3).unwrap(), &[26.0, 52.0, 3.0]);

    // Addier und Leeren.
    m.ausfuehren(&[
        Befehl::Addier {
            quelle: a,
            ab: 0,
            laenge: 2,
            ziel: b,
            ziel_ab: 0,
        },
        Befehl::Leeren {
            puffer: b,
            ab: 1,
            laenge: 1,
        },
        Befehl::Warten,
    ])
    .unwrap();
    assert_eq!(&m.ruecklesen(b, 3).unwrap(), &[36.0, 0.0, 3.0]);
}

// ----------------------------------------------------------- Randwacht

#[test]
fn randwacht_meldet_zahlen() {
    let mut m = CpuRechner::neu();
    let a = m.puffer_anlegen(4).unwrap();
    assert_eq!(m.puffer_anlegen(2).unwrap(), 1, "Nummerierung zaehlt hoch");

    // Fremde Puffer-Nummer.
    assert_eq!(
        m.uebergeben(9, 0, &[1.0]),
        Err(RechnerFehler::PufferFehlt(9)),
        "Puffer 9 wurde nie ausgegeben"
    );
    // Ueberschriebener Rand mit Zahlen.
    assert_eq!(
        m.uebergeben(a, 3, &[1.0, 2.0]),
        Err(RechnerFehler::PufferZuKlein {
            puffer: a,
            gebraucht: 5,
            hat: 4
        })
    );
    // Befehl mit fehlender Zielnummer.
    assert_eq!(
        m.ausfuehren(&[Befehl::Kopieren {
            quelle: a,
            quelle_ab: 0,
            laenge: 2,
            ziel: 7,
            ziel_ab: 0,
        }]),
        Err(RechnerFehler::PufferFehlt(7))
    );
    // Nullweiten und fremde Massen — jeder Fall benannt.
    for (befehl, grund) in [
        (
            Befehl::ZeilenProdukt {
                matte: a,
                matte_ab: 0,
                zeilen: 0,
                spalten: 2,
                x: a,
                x_ab: 0,
                ziel: a,
            },
            "ZeilenProdukt ohne Mass",
        ),
        (
            Befehl::MittelRms {
                x: a,
                gewicht: a,
                gewicht_ab: 0,
                laenge: 0,
                rand: 0.0,
                ziel: a,
            },
            "MittelRms ohne Breite",
        ),
        (
            Befehl::Weichmax {
                werte: a,
                ab: 0,
                laenge: 0,
            },
            "Weichmax ohne Werte",
        ),
        (
            Befehl::SwiGlu {
                tor: a,
                heben: a,
                laenge: 0,
                ziel: a,
            },
            "SwiGlu ohne Breite",
        ),
        (
            Befehl::AnteilAdd {
                quelle: a,
                quelle_ab: 0,
                kehr_aus: a,
                kehr_ab: 0,
                laenge: 0,
                ziel: a,
                ziel_ab: 0,
            },
            "AnteilAdd ohne Breite",
        ),
        (
            Befehl::Drehe {
                werte: a,
                ab: 0,
                laenge: 3,
                halbe: 2,
                drehung: a,
                ziel: a,
            },
            "Drehe ohne gleiches Paar",
        ),
    ] {
        match m.ausfuehren(&[befehl]) {
            Err(RechnerFehler::Masse(g)) => assert_eq!(g, grund),
            fund => panic!("benannte Masse erwartet fuer {grund}, gefunden {fund:?}"),
        }
    }
    // Ruecklesen ueber den Rand.
    assert_eq!(
        m.ruecklesen(a, 5),
        Err(RechnerFehler::PufferZuKlein {
            puffer: a,
            gebraucht: 5,
            hat: 4
        })
    );
}

// ---------------------------------------------------------- Fehlerpfade

#[test]
fn fehlerplan_wirft_ohne_fuellstand() {
    let modell = modell_bauen(&Cfg::haupt());
    // Die Maschine wirft bei Befehl 3 (global gezaehlt).
    let mut maschine = CpuRechner::mit_fehlerplan(3, RechnerFehler::Abgerissen("Herzsturz"));
    let mut werk = modell.schiene(&mut maschine, 2).expect("Schiene baut sich");
    assert_eq!(
        modell.schiene_vorwaerts(&mut werk, &mut maschine, 4),
        Err(RechnerFehler::Abgerissen("Herzsturz"))
    );
    assert_eq!(maschine.gearbeiten(), 3, "nur die drei vor dem Wurf liefen");
    assert_eq!(werk.fuellen, 0, "ein Fehlwurf hebt den Fuellstand nicht");
    // Auf einer frischen Maschine laeuft derselbe Stellungsschritt wieder
    // — und zwar bitgenau wie der direkte Pfad.
    let mut schlauch = modell.schlauch(2).expect("Schlauch baut sich");
    let mut sauber = CpuRechner::neu();
    let mut werk = modell.schiene(&mut sauber, 2).expect("Schiene baut sich");
    for token in [4u32, 9] {
        let direkt = modell.vorwaerts(&mut schlauch, token).unwrap();
        let schiene = modell
            .schiene_vorwaerts(&mut werk, &mut sauber, token)
            .unwrap();
        assert_eq!(pinne(&direkt), pinne(&schiene), "Neuversuch bei {token}");
    }
}

#[test]
fn schienen_grenzen_sind_benannt() {
    let modell = modell_bauen(&Cfg::haupt());
    let mut maschine = CpuRechner::neu();
    // Nullkapazitaet.
    match modell.schiene(&mut maschine, 0) {
        Err(RechnerFehler::Masse(g)) => assert_eq!(g, "Schlauch ohne Stellung"),
        other => panic!("benannte Masse erwartet, gefunden {other:?}"),
    }
    let mut werk = modell.schiene(&mut maschine, 1).expect("Schiene baut sich");
    // Token ueber dem Wortschatz (umfang = 11).
    assert_eq!(
        werk.fuellen, 0,
        "abgelehnter Token hebt den Fuellstand nicht"
    );
    assert_eq!(
        modell.schiene_vorwaerts(&mut werk, &mut maschine, 11),
        Err(RechnerFehler::Masse("Token ueber dem Wortschatz"))
    );
    // Voller Schlauch.
    modell
        .schiene_vorwaerts(&mut werk, &mut maschine, 4)
        .expect("erste Stellung");
    assert_eq!(
        modell.schiene_vorwaerts(&mut werk, &mut maschine, 5),
        Err(RechnerFehler::Masse("Schlauch voll"))
    );
    // Fremder Puffer im uebergebenen Weg: Maschine mit planloser Nummer.
    assert_eq!(
        maschine.uebergeben(99, 0, &[1.0]),
        Err(RechnerFehler::PufferFehlt(99))
    );
}
