//! Goldproben des TCP-Klägers (M6-4): aktive Öffnung, Datenweg, Lücken,
//! Fenster und die zwei Weisen des Endes — und der Zweikampf: Kläger
//! gegen Lauscher, Segment für Segment, bis die Bytes beider Seiten
//! gleich sind. Jede Rauschung wird gegen die Zähler geprüft.

use rossnet::lausch::{Lausch, Zustand};
use rossnet::paket::{Marke, Segment, FAHNE_ACK, FAHNE_FIN, FAHNE_PSH, FAHNE_RST, FAHNE_SYN};
use rossnet::verbindung::{Stand, Verbindung};

const EIGEN: [u8; 4] = [10, 0, 2, 15];
const EIGEN_PORT: u16 = 51000;
const DIENST: [u8; 4] = [10, 0, 2, 2];
const DIENST_PORT: u16 = 80;
const DIENST_MAC: [u8; 6] = [0x52, 0x54, 0x55, 0x44, 0x33, 0x22];
const ISN: u32 = 4242;

/// Marke Dienst → Ross (der Kläger erwartet genau diese).
fn marke_dienst() -> Marke {
    Marke {
        quell_ip: DIENST,
        ziel_ip: EIGEN,
        quell_port: DIENST_PORT,
        ziel_port: EIGEN_PORT,
    }
}

fn segment(marke: Marke, fahnen: u8, sequenz: u32, bestaetigung: u32, daten: &[u8]) -> Segment<'_> {
    Segment {
        quell_mac: DIENST_MAC,
        marke,
        sequenz,
        bestaetigung,
        fahnen,
        fenster: 65535,
        daten,
    }
}

fn segment_fenster(
    marke: Marke,
    fahnen: u8,
    sequenz: u32,
    bestaetigung: u32,
    fenster: u16,
    daten: &[u8],
) -> Segment<'_> {
    Segment {
        quell_mac: DIENST_MAC,
        marke,
        sequenz,
        bestaetigung,
        fahnen,
        fenster,
        daten,
    }
}

fn klaeger() -> Verbindung {
    Verbindung::neu(EIGEN, EIGEN_PORT, DIENST, DIENST_PORT, DIENST_MAC, ISN)
}

/// Handlauf bis in den offenen Stand; gibt (Kläger, nächsten Zähler des
/// Dienstes) zurück. Der Dienst antwortet mit Anfangsfolge 9000.
fn bis_offen() -> (Verbindung, u32) {
    let mut v = klaeger();
    let syn = v.oeffne().expect("das SYN geht hinaus");
    assert_eq!(syn.fahnen, FAHNE_SYN);
    assert_eq!(syn.sequenz, ISN);
    assert_eq!(
        syn.bestaetigung, 0,
        "ohne Empfangenes quittiert Ross nichts"
    );
    assert_eq!(syn.marke.ziel_ip, DIENST);
    assert_eq!(
        syn.ziel_mac, DIENST_MAC,
        "der Rahmen zielt auf die gateway-MAC"
    );
    assert_eq!(v.stand(), Stand::SynGewartet);
    assert!(v.oeffne().is_none(), "wer klopft, klopft nicht zweimal");
    // Die erbetene Antwort: SYN/ACK auf Ross' Zähler.
    let ant = v.verarbeite(&segment(
        marke_dienst(),
        FAHNE_SYN | FAHNE_ACK,
        9000,
        ISN + 1,
        b"",
    ));
    assert_eq!(ant.len(), 1);
    assert_eq!(ant[0].fahnen, FAHNE_ACK);
    assert_eq!(ant[0].bestaetigung, 9001, "des Dienstes SYN ist genommen");
    assert_eq!(v.stand(), Stand::Offen);
    (v, 9001)
}

#[test]
fn fremde_und_falsche_antworten_werden_verschluckt() {
    let mut v = klaeger();
    v.oeffne().unwrap();
    // SYN/ACK mit falscher Bestaetigung: kein Treffer, keine Antwort.
    assert!(v
        .verarbeite(&segment(
            marke_dienst(),
            FAHNE_SYN | FAHNE_ACK,
            9000,
            ISN,
            b""
        ))
        .is_empty());
    // SYN/ACK von fremder Marke (angesagter Dienst, fremder Absender):
    let fake = Marke {
        quell_ip: [1, 2, 3, 4],
        ziel_ip: EIGEN,
        quell_port: DIENST_PORT,
        ziel_port: EIGEN_PORT,
    };
    assert!(v
        .verarbeite(&segment(fake, FAHNE_SYN | FAHNE_ACK, 1, ISN + 1, b""))
        .is_empty());
    assert_eq!(v.stand(), Stand::SynGewartet, "kein Treffer aendert nichts");
}

#[test]
fn daten_werden_angenommen_und_quittiert() {
    let (mut v, nxt) = bis_offen();
    let ant = v.verarbeite(&segment(
        marke_dienst(),
        FAHNE_PSH | FAHNE_ACK,
        nxt,
        ISN + 1,
        b"WOLKE",
    ));
    assert_eq!(ant.len(), 1);
    assert_eq!(ant[0].fahnen, FAHNE_ACK);
    assert_eq!(ant[0].bestaetigung, nxt + 5);
    let mut puffer = [0u8; 16];
    assert_eq!(v.nimm(&mut puffer), 5);
    assert_eq!(&puffer[..5], b"WOLKE");
}

#[test]
fn luecke_quittiert_doppelt_und_verwirft() {
    let (mut v, nxt) = bis_offen();
    // Eins voraus: am falschen Stand angenommene Gutsscheibe.
    let ant = v.verarbeite(&segment(
        marke_dienst(),
        FAHNE_PSH | FAHNE_ACK,
        nxt + 1,
        ISN + 1,
        b"XY",
    ));
    assert_eq!(ant.len(), 1, "die Lücke meldet die Doppel-Quittung");
    assert_eq!(ant[0].bestaetigung, nxt, "quittiert wird der alte Stand");
    let mut puffer = [0u8; 16];
    assert_eq!(v.nimm(&mut puffer), 0, "verspätetes Gut bleibt verworfen");
}

#[test]
fn volles_fenster_nimmt_nur_den_platz_und_zeigt_null() {
    let (mut v, mut nxt) = bis_offen();
    // Das Speisefenster bis auf 100 Byte fuellen (16 KiB Kappe).
    let fueller = vec![7u8; 16 * 1024 - 100];
    for brocken in fueller.chunks(1460) {
        v.verarbeite(&segment(
            marke_dienst(),
            FAHNE_PSH | FAHNE_ACK,
            nxt,
            ISN + 1,
            brocken,
        ));
        nxt = nxt.wrapping_add(brocken.len() as u32);
    }
    let ant = v.verarbeite(&segment(
        marke_dienst(),
        FAHNE_PSH | FAHNE_ACK,
        nxt,
        ISN + 1,
        &[8u8; 1460],
    ));
    assert_eq!(ant.len(), 1);
    assert_eq!(
        ant[0].bestaetigung,
        nxt + 100,
        "nur der Platz wird angenommen"
    );
    assert_eq!(ant[0].fenster, 0, "das volle Fenster meldet Null");
    // Raeumen und melden: die Oeffnung geht als nackter ACK hinaus.
    let mut ab = vec![0u8; 4096];
    assert!(v.fenster_melden().is_none(), "ohne Raeumen keine Oeffnung");
    assert_eq!(v.nimm(&mut ab), 4096);
    let offnung = v
        .fenster_melden()
        .expect("geraeumt — die Oeffnung geht hinaus");
    assert_eq!(offnung.fahnen, FAHNE_ACK);
    assert!(offnung.fenster > 0);
}

#[test]
fn senden_teilt_in_mss_stuecke_und_achtet_das_fenster() {
    let (mut v, _nxt) = bis_offen();
    // Des Dienstes Fenster steht von der Anmeldung an auf 65535.
    let bitte = vec![65u8; 3000];
    let ant = v.senden(&bitte);
    assert_eq!(ant.len(), 3, "3000 Byte sind 1460 + 1460 + 80");
    assert_eq!(ant[0].fahnen, FAHNE_PSH | FAHNE_ACK);
    assert_eq!(ant[0].daten.len(), 1460);
    assert_eq!(ant[2].daten.len(), 80);
    assert_eq!(ant[2].sequenz, ISN + 1 + 2920);
    // Kleines Fenster: nur was passt.
    let mut v2 = klaeger();
    v2.oeffne().unwrap();
    v2.verarbeite(&segment(
        marke_dienst(),
        FAHNE_SYN | FAHNE_ACK,
        100,
        ISN + 1,
        b"",
    ));
    // Quittung mit Fenster 100 trifft Ross' Stand (nur SYN gesendet):
    v2.verarbeite(&segment(marke_dienst(), FAHNE_ACK, 101, ISN + 1, b""));
    let ant = v2.senden(b"0123456789 abcdefghij");
    assert_eq!(ant.len(), 1, "100 Byte Fenster lassen ein Stueck");
    assert_eq!(ant[0].daten.len(), 21);
    // Fenster Null: gar nichts.
    v2.verarbeite(&segment_fenster(
        marke_dienst(),
        FAHNE_ACK,
        101,
        ISN + 22,
        0,
        b"",
    ));
    assert!(v2.senden(b"mehr").is_empty(), "Null-Fenster sendet nicht");
}

#[test]
fn passives_ende_und_quittung() {
    let (mut v, nxt) = bis_offen();
    // Letzte Scheibe mit FIN: Bestaetigung plus Ross' eigenes FIN.
    let ant = v.verarbeite(&segment(
        marke_dienst(),
        FAHNE_PSH | FAHNE_ACK | FAHNE_FIN,
        nxt,
        ISN + 1,
        b"ENDE",
    ));
    assert_eq!(ant.len(), 1);
    assert_eq!(ant[0].fahnen, FAHNE_FIN | FAHNE_ACK);
    assert_eq!(ant[0].bestaetigung, nxt + 5, "Daten und FIN sind genommen");
    assert_eq!(v.stand(), Stand::WarteEnde);
    // Quittung des Dienstes: zu. Die Bytes bleiben lesbar.
    let ant = v.verarbeite(&segment(marke_dienst(), FAHNE_ACK, nxt + 5, ISN + 2, b""));
    assert!(ant.is_empty());
    assert_eq!(v.stand(), Stand::Zu);
    let mut puffer = [0u8; 16];
    assert_eq!(v.nimm(&mut puffer), 4);
    assert_eq!(&puffer[..4], b"ENDE");
}

#[test]
fn rst_beendet_und_laesst_lesbares_da() {
    let (mut v, nxt) = bis_offen();
    v.verarbeite(&segment(
        marke_dienst(),
        FAHNE_PSH | FAHNE_ACK,
        nxt,
        ISN + 1,
        b"ROH",
    ));
    let mut puffer = [0u8; 16];
    assert_eq!(v.nimm(&mut puffer), 3);
    assert_eq!(&puffer[..3], b"ROH");
    assert!(v
        .verarbeite(&segment(marke_dienst(), FAHNE_RST, nxt + 3, ISN + 1, b""))
        .is_empty());
    assert_eq!(v.stand(), Stand::Zu);
    // Nach dem RST kommt nichts mehr heraus.
    assert!(v.senden(b"bitte").is_empty());
    assert!(v.schliessen().is_none());
}

#[test]
fn aktives_ende_warteende_dann_zu() {
    let (mut v, _nxt) = bis_offen();
    let fin = v.schliessen().expect("Ross schliesst aktiv");
    assert_eq!(fin.fahnen, FAHNE_FIN | FAHNE_ACK);
    assert_eq!(v.stand(), Stand::WarteEnde);
    // Des Dienstes FIN (er schloss gleichzeitig): quittiert und zu.
    let ant = v.verarbeite(&segment(
        marke_dienst(),
        FAHNE_FIN | FAHNE_ACK,
        9500,
        ISN + 2,
        b"",
    ));
    assert_eq!(ant.len(), 1);
    assert_eq!(v.stand(), Stand::Zu);
}

#[test]
fn zusammenspiel_klaeger_gegen_lauscher() {
    // Der Lauscher (Dienst auf 8080, Ross-Kunde) gegen den Kläger:
    // Handlauf, Bitte, Antwort, Ende — beide Seiten sehen dieselben Bytes.
    let mut lausch = Lausch::neu(DIENST, DIENST_PORT, 7);
    let mut v = Verbindung::neu(EIGEN, EIGEN_PORT, DIENST, DIENST_PORT, DIENST_MAC, ISN);

    // Ross klopft an.
    let syn = v.oeffne().unwrap();
    let gegen_syn = segment(
        Marke {
            quell_ip: EIGEN,
            ziel_ip: DIENST,
            quell_port: EIGEN_PORT,
            ziel_port: DIENST_PORT,
        },
        FAHNE_SYN,
        syn.sequenz,
        0,
        &syn.daten,
    );
    let ant = lausch.verarbeite(&gegen_syn);
    assert_eq!(ant[0].fahnen, FAHNE_SYN | FAHNE_ACK);
    assert_eq!(ant[0].bestaetigung, ISN + 1);
    // Der Kläger nimmt die Anmeldung.
    let ant2 = v.verarbeite(&segment(
        marke_dienst(),
        ant[0].fahnen,
        ant[0].sequenz,
        ant[0].bestaetigung,
        &ant[0].daten,
    ));
    assert_eq!(ant2.len(), 1, "das ACK geht hinaus");
    // Und der Lauscher nimmt das ACK ab — erst jetzt ist die Verbindung
    // auf beiden Seiten offen.
    let am_dienst = segment(
        Marke {
            quell_ip: EIGEN,
            ziel_ip: DIENST,
            quell_port: EIGEN_PORT,
            ziel_port: DIENST_PORT,
        },
        ant2[0].fahnen,
        ant2[0].sequenz,
        ant2[0].bestaetigung,
        &ant2[0].daten,
    );
    assert!(lausch.verarbeite(&am_dienst).is_empty());
    assert_eq!(v.stand(), Stand::Offen);
    assert_eq!(lausch.zustand(), Zustand::Offen);

    // Ross' Bitte hinüber; der Lauscher liesst genau die Bytes.
    let bitte = b"GET /liste HTTP/1.1\r\nHost: 10.0.2.2\r\n\r\n";
    for r in v.senden(bitte) {
        let am_dienst = segment(
            Marke {
                quell_ip: EIGEN,
                ziel_ip: DIENST,
                quell_port: EIGEN_PORT,
                ziel_port: DIENST_PORT,
            },
            r.fahnen,
            r.sequenz,
            r.bestaetigung,
            &r.daten,
        );
        for zurueck in lausch.verarbeite(&am_dienst) {
            v.verarbeite(&segment(
                marke_dienst(),
                zurueck.fahnen,
                zurueck.sequenz,
                zurueck.bestaetigung,
                &zurueck.daten,
            ));
        }
    }
    let mut empfangen = vec![0u8; 128];
    let n = lausch.nimm(&mut empfangen);
    assert_eq!(&empfangen[..n], bitte, "die Bitte kam wortgleich an");

    // Die Antwort des Lauschers hinüber; der Kläger liesst sie.
    let antwort = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok";
    for r in lausch.senden(antwort) {
        let beim_klaeger = segment(
            marke_dienst(),
            r.fahnen,
            r.sequenz,
            r.bestaetigung,
            &r.daten,
        );
        for quittung in v.verarbeite(&beim_klaeger) {
            let am_dienst = segment(
                Marke {
                    quell_ip: EIGEN,
                    ziel_ip: DIENST,
                    quell_port: EIGEN_PORT,
                    ziel_port: DIENST_PORT,
                },
                quittung.fahnen,
                quittung.sequenz,
                quittung.bestaetigung,
                &quittung.daten,
            );
            lausch.verarbeite(&am_dienst);
        }
    }
    let mut antwort_puffer = vec![0u8; 128];
    let m = v.nimm(&mut antwort_puffer);
    assert_eq!(
        &antwort_puffer[..m],
        antwort,
        "die Antwort kam wortgleich an"
    );

    // Ross schliesst; der Lauscher antwortet mit seinem FIN; zu.
    let fin = v.schliessen().unwrap();
    let am_dienst = segment(
        Marke {
            quell_ip: EIGEN,
            ziel_ip: DIENST,
            quell_port: EIGEN_PORT,
            ziel_port: DIENST_PORT,
        },
        fin.fahnen,
        fin.sequenz,
        fin.bestaetigung,
        &fin.daten,
    );
    let ant = lausch.verarbeite(&am_dienst);
    assert!(
        ant.iter().any(|r| r.fahnen & FAHNE_FIN != 0),
        "der Lauscher schliesst mit"
    );
    for r in ant {
        v.verarbeite(&segment(
            marke_dienst(),
            r.fahnen,
            r.sequenz,
            r.bestaetigung,
            &r.daten,
        ));
    }
    assert_eq!(v.stand(), Stand::Zu);
    assert_eq!(lausch.zustand(), Zustand::Lauschend);
}
