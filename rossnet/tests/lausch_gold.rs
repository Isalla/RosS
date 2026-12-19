//! Goldproben des TCP-Lauschs (M4-8): Handlauf, Datenweg, Lücken,
//! Fenster und die zwei Weisen des Endes. Jede Rauschung wird gegen die
//! Zähler geprüft — der Lauscher lügt nie.

use rossnet::lausch::{Lausch, Zustand, MSS};
use rossnet::paket::{Marke, Segment, FAHNE_ACK, FAHNE_FIN, FAHNE_PSH, FAHNE_RST, FAHNE_SYN};

const EIGEN: [u8; 4] = [10, 0, 2, 15];
const EIGEN_PORT: u16 = 8080;
const GAST: [u8; 4] = [10, 0, 2, 2];
const GAST_PORT: u16 = 55555;
const GAST_MAC: [u8; 6] = [0x52, 0x54, 0, 0, 0, 1];

/// Marke Gast → Ross.
fn marke_gast() -> Marke {
    Marke {
        quell_ip: GAST,
        ziel_ip: EIGEN,
        quell_port: GAST_PORT,
        ziel_port: EIGEN_PORT,
    }
}

fn segment(marke: Marke, fahnen: u8, sequenz: u32, bestaetigung: u32, daten: &[u8]) -> Segment<'_> {
    Segment {
        quell_mac: GAST_MAC,
        marke,
        sequenz,
        bestaetigung,
        fahnen,
        fenster: 65535,
        daten,
    }
}

fn lauscher() -> Lausch {
    Lausch::neu(EIGEN, EIGEN_PORT, 7)
}

/// Handlauf bis in den offenen Stand; gibt (Lauscher, nächsten Sequenz
/// des Gastes, nächsten Sequenz von Ross) zurück.
fn bis_offen() -> (Lausch, u32, u32) {
    let mut l = lauscher();
    let ant = l.verarbeite(&segment(marke_gast(), FAHNE_SYN, 1000, 0, b""));
    assert_eq!(ant.len(), 1, "SYN ruft genau eine Anmeldung");
    assert_eq!(ant[0].fahnen, FAHNE_SYN | FAHNE_ACK);
    assert_eq!(ant[0].sequenz, 7);
    assert_eq!(ant[0].bestaetigung, 1001);
    assert_eq!(
        ant[0].fenster, 16384,
        "das volle Speisefenster wird offeriert"
    );
    assert_eq!(l.zustand(), Zustand::Angemeldet);
    // Der Gegenbeweis: nackter ACK auf Ross' nächsten Zähler.
    let ant = l.verarbeite(&segment(marke_gast(), FAHNE_ACK, 1001, 8, b""));
    assert!(
        ant.is_empty(),
        "der nackte ACK am Stand bleibt unbeantwortet"
    );
    assert_eq!(l.zustand(), Zustand::Offen);
    (l, 1001, 8)
}

// ------------------------------------------------------------------ Handlauf

#[test]
fn handlauf_und_wiederholung() {
    let (l, _, _) = bis_offen();
    assert_eq!(l.zustand(), Zustand::Offen);
    // Wiederholtes SYN in Angemeldet: dieselbe Anmeldung, derselbe Zähler.
    let mut l = lauscher();
    l.verarbeite(&segment(marke_gast(), FAHNE_SYN, 1000, 0, b""));
    let ant = l.verarbeite(&segment(marke_gast(), FAHNE_SYN, 1000, 0, b""));
    assert_eq!(ant.len(), 1);
    assert_eq!(ant[0].fahnen, FAHNE_SYN | FAHNE_ACK);
    assert_eq!(ant[0].sequenz, 7, "kein zweiter Anfang — derselbe Zähler");
    assert_eq!(ant[0].bestaetigung, 1001);
}

#[test]
fn fremde_ruhen_still() {
    let mut l = lauscher();
    // SYN an fremden Port — kein Wort, kein Zähler.
    let fremd = Marke {
        ziel_port: 9999,
        ..marke_gast()
    };
    assert!(l
        .verarbeite(&segment(fremd, FAHNE_SYN, 1, 0, b""))
        .is_empty());
    assert_eq!(l.zustand(), Zustand::Lauschend);
    // Und nach der Anmeldung: Segmente anderer Absender verschluckt er.
    let (mut l, seq, ack) = bis_offen();
    let anderer = Marke {
        quell_ip: [10, 0, 2, 99],
        ..marke_gast()
    };
    assert!(l
        .verarbeite(&segment(anderer, FAHNE_PSH | FAHNE_ACK, seq, ack, b"weg!"))
        .is_empty());
    assert_eq!(l.zustand(), Zustand::Offen, "fremdes Gut macht nichts mit");
}

#[test]
fn syn_ins_offene_zimmer_wird_rst() {
    let (mut l, seq, snd) = bis_offen();
    let ant = l.verarbeite(&segment(marke_gast(), FAHNE_SYN | FAHNE_ACK, seq, snd, b""));
    assert_eq!(ant.len(), 1);
    assert_eq!(
        ant[0].fahnen, FAHNE_RST,
        "widersprüchliches SYN — RST sagt es"
    );
    assert_eq!(ant[0].sequenz, snd, "der RST zählt vom nackten Stand");
}

// ------------------------------------------------------------------ Datenweg

#[test]
fn daten_werden_quittiert_und_lesen_sich() {
    let (mut l, seq, ack) = bis_offen();
    let ant = l.verarbeite(&segment(
        marke_gast(),
        FAHNE_PSH | FAHNE_ACK,
        seq,
        ack,
        b"POST /x",
    ));
    assert_eq!(ant.len(), 1);
    assert_eq!(ant[0].fahnen, FAHNE_ACK);
    assert_eq!(ant[0].bestaetigung, seq + 7, "Quittung hinter den Bytes");
    let mut puffer = [0u8; 64];
    let n = l.nimm(&mut puffer);
    assert_eq!(&puffer[..n], &b"POST /x"[..]);
    assert_eq!(l.nimm(&mut puffer), 0, "zweimal greift ins Leere");
}

#[test]
fn lucke_wird_verworfen_und_doppelt_bestaetigt() {
    let (mut l, seq, ack) = bis_offen();
    // Aussen vor: fünf Bytes fehlen — verworfen, Lücke belegt.
    let ant = l.verarbeite(&segment(
        marke_gast(),
        FAHNE_PSH | FAHNE_ACK,
        seq + 5,
        ack,
        b"spater",
    ));
    assert_eq!(
        ant.len(),
        1,
        "die Doppel-Bestätigung meldet den nackten Stand"
    );
    assert_eq!(ant[0].bestaetigung, seq, "kein Zähler lügt über die Lücke");
    assert_eq!(ant[0].fahnen, FAHNE_ACK);
    // Die Wiederholung desselben Verspäteten: noch eine Doppel-Quittung.
    let ant = l.verarbeite(&segment(
        marke_gast(),
        FAHNE_PSH | FAHNE_ACK,
        seq + 5,
        ack,
        b"spater",
    ));
    assert_eq!(ant[0].bestaetigung, seq);
    // Und der Nachsatz vom Stand an wird angenommen.
    let ant = l.verarbeite(&segment(
        marke_gast(),
        FAHNE_PSH | FAHNE_ACK,
        seq,
        ack,
        b"hallo",
    ));
    assert_eq!(ant[0].bestaetigung, seq + 5);
    let mut puffer = [0u8; 64];
    let n = l.nimm(&mut puffer);
    assert_eq!(&puffer[..n], &b"hallo"[..], "Verworfenenes ruht für immer");
}

#[test]
fn wiederholte_bytes_zehlen_kein_zweitmal() {
    let (mut l, seq, ack) = bis_offen();
    l.verarbeite(&segment(
        marke_gast(),
        FAHNE_PSH | FAHNE_ACK,
        seq,
        ack,
        b"abc",
    ));
    // Dieselben drei Bytes erneut (Quittung verloren): verworfen,
    // Doppel-Quittung auf dem alten Stand.
    let ant = l.verarbeite(&segment(
        marke_gast(),
        FAHNE_PSH | FAHNE_ACK,
        seq,
        ack,
        b"abc",
    ));
    assert_eq!(ant[0].bestaetigung, seq + 3, "rcv zählt nicht noch einmal");
    let mut puffer = [0u8; 64];
    assert_eq!(l.nimm(&mut puffer), 3);
}

// ------------------------------------------------------------------- Fenster

/// Stoff in MSS-gerechten Brocken einspeisen.
fn brockenweise(l: &mut Lausch, seq: &mut u32, ack: u32, gesamt: usize) {
    let muell = vec![b'f'; MSS];
    let mut rest = gesamt;
    while rest > 0 {
        let n = core::cmp::min(rest, MSS);
        l.verarbeite(&segment(
            marke_gast(),
            FAHNE_PSH | FAHNE_ACK,
            *seq,
            ack,
            &muell[..n],
        ));
        *seq += n as u32;
        rest -= n;
    }
}

#[test]
fn volles_fenster_meldet_null_und_offnet_wieder() {
    let (mut l, mut seq, ack) = bis_offen();
    // 16 KiB speisen: 11 volle MSS, dann 324 — das Fenster schmilzt.
    brockenweise(&mut l, &mut seq, ack, 16 * 1024);
    let ant = l.verarbeite(&segment(
        marke_gast(),
        FAHNE_PSH | FAHNE_ACK,
        seq,
        ack,
        b"x",
    ));
    assert_eq!(ant.len(), 1);
    assert_eq!(ant[0].fenster, 0, "das volle Speisefenster zeigt Null");
    assert_eq!(
        ant[0].bestaetigung, seq,
        "das über Fenster ragende Gut verwelkt"
    );
    // Der Leser räumt die Hälfte — die Öffnung meldet sich genau einmal.
    let mut puffer = [0u8; 8192];
    assert_eq!(l.nimm(&mut puffer), 8192);
    let offnung = l.fenster_melden().expect("die Öffnung wird gemeldet");
    assert_eq!(offnung.fahnen, FAHNE_ACK);
    assert_eq!(offnung.fenster, 8192);
    assert!(
        l.fenster_melden().is_none(),
        "dieselbe Öffnung meldet sich nicht noch einmal"
    );
    // Ohne offene Verbindung: keine Meldung.
    l.zuruecksetzen();
    assert!(l.fenster_melden().is_none());
}

// ----------------------------------------------------------------- Ross sendet

#[test]
fn antwort_wird_in_mss_stuecken_berieselt() {
    let (mut l, _, _) = bis_offen();
    let leib = vec![b'x'; 3 * MSS + 80];
    let ant = l.senden(&leib);
    assert_eq!(ant.len(), 4, "drei volle MSS und ein Rest");
    assert_eq!(ant[0].fahnen, FAHNE_PSH | FAHNE_ACK);
    assert_eq!(ant[0].daten.len(), MSS);
    assert_eq!(
        ant[1].sequenz,
        ant[0].sequenz + MSS as u32,
        "lückenlos weitergezählt"
    );
    assert_eq!(ant[3].sequenz, 8 + 3 * MSS as u32);
    assert_eq!(ant[3].daten.len(), 80);
    // Marke und MAC sitzen auf dem Rückweg.
    assert_eq!(ant[0].marke.quell_ip, EIGEN);
    assert_eq!(ant[0].marke.ziel_ip, GAST);
    assert_eq!(ant[0].marke.quell_port, EIGEN_PORT);
    assert_eq!(ant[0].marke.ziel_port, GAST_PORT);
    assert_eq!(ant[0].ziel_mac, GAST_MAC);
    // Leerstoff und lauschender Stand senden nichts.
    assert!(l.senden(b"").is_empty());
    let mut l2 = lauscher();
    assert!(
        l2.senden(b"hallo").is_empty(),
        "ohne Verbindung keine Antwort"
    );
}

#[test]
fn ross_schliesst_und_wartet_die_quittung() {
    let (mut l, seq, _ack) = bis_offen();
    let fin = l.schliessen().expect("Ross schließt aktiv");
    assert_eq!(fin.fahnen, FAHNE_FIN | FAHNE_ACK);
    assert_eq!(fin.sequenz, 8);
    assert_eq!(l.zustand(), Zustand::WarteEnde);
    // Die Quittung aufs eigene FIN: Geschichte — gelauscht wird wieder.
    let ant = l.verarbeite(&segment(marke_gast(), FAHNE_ACK, seq, 9, b""));
    assert!(ant.is_empty());
    assert_eq!(l.zustand(), Zustand::Lauschend);
    // Ein neuer Gast findet den Lauscher unverbraucht vor.
    let ant = l.verarbeite(&segment(marke_gast(), FAHNE_SYN, 500, 0, b""));
    assert_eq!(ant[0].fahnen, FAHNE_SYN | FAHNE_ACK);
    assert_eq!(
        ant[0].sequenz, 7,
        "derselbe Vorratszähler, eine neue Verbindung"
    );
    assert_eq!(ant[0].bestaetigung, 501);
}

#[test]
fn gaeste_ende_und_verweigerter_antrag() {
    // Gast-FIN: Bestätigung plus eigenes FIN, zurück ans Lauschen —
    // die Bitte bleibt lesbar, sie war schon angenommen.
    let (mut l, seq, ack) = bis_offen();
    l.verarbeite(&segment(
        marke_gast(),
        FAHNE_PSH | FAHNE_ACK,
        seq,
        ack,
        b"bye",
    ));
    let ant = l.verarbeite(&segment(
        marke_gast(),
        FAHNE_FIN | FAHNE_ACK,
        seq + 3,
        ack,
        b"",
    ));
    assert_eq!(ant[0].fahnen, FAHNE_FIN | FAHNE_ACK);
    assert_eq!(ant[0].bestaetigung, seq + 4, "das FIN zahlt ein Byte Miete");
    assert_eq!(l.zustand(), Zustand::Lauschend);
    let mut puffer = [0u8; 16];
    assert_eq!(
        l.nimm(&mut puffer),
        3,
        "das Gast-FIN kostet die Bitte nicht"
    );
    // RST zerreißt alles — auch den ungelesenen Rest.
    let (mut l, seq, ack) = bis_offen();
    l.verarbeite(&segment(
        marke_gast(),
        FAHNE_PSH | FAHNE_ACK,
        seq,
        ack,
        b"rest",
    ));
    assert!(l
        .verarbeite(&segment(marke_gast(), FAHNE_RST, seq + 4, ack, b""))
        .is_empty());
    assert_eq!(l.zustand(), Zustand::Lauschend);
    assert_eq!(l.nimm(&mut puffer), 0, "der RST macht alles zunichte");
    // Schließen ohne Verbindung: nichts.
    assert!(lauscher().schliessen().is_none());
}

/// Gate-Fund F7: Nach dem Gast-FIN bleibt die Bitte lesbar — aber der
/// naechste SYN eroeffnet eine VERBINDUNG NEU. Alte Bytes duerfen einem
/// neuen Gaest nicht vor den Kopf gesetzt werden.
#[test]
fn neue_verbindung_uebernimmt_kein_altes_stuben() {
    let (mut l, seq, ack) = bis_offen();
    l.verarbeite(&segment(
        marke_gast(),
        FAHNE_PSH | FAHNE_ACK,
        seq,
        ack,
        b"alt",
    ));
    l.verarbeite(&segment(
        marke_gast(),
        FAHNE_FIN | FAHNE_ACK,
        seq + 3,
        ack,
        b"",
    ));
    assert_eq!(l.zustand(), Zustand::Lauschend);
    // Vor der Kur war das Stuben noch da — ein nimm Haette es geliefert.
    let ant = l.verarbeite(&segment(marke_gast(), FAHNE_SYN, 5000, 0, b""));
    assert_eq!(ant.len(), 1, "ein neuer SYN eroeffnet neu");
    let ant = l.verarbeite(&segment(
        marke_gast(),
        FAHNE_ACK,
        5001,
        ant[0].sequenz + 1,
        b"",
    ));
    assert!(ant.is_empty());
    let mut puffer = [0u8; 16];
    assert_eq!(
        l.nimm(&mut puffer),
        0,
        "der neue Gaest sieht kein altes Stuben"
    );
    // Und die neue Bitte liesse sich normal lesen.
    l.verarbeite(&segment(
        marke_gast(),
        FAHNE_PSH | FAHNE_ACK,
        5001,
        8,
        b"neu",
    ));
    assert_eq!(l.nimm(&mut puffer), 3);
    assert_eq!(&puffer[..3], b"neu");
}
