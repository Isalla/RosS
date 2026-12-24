//! Goldproben des HTTP-Lesers und -Schreibers (M4-8): der Weg vom
//! stickweisen Strom zur Anfrage — und die Antwort als festes Bytebild.
//! Jeder Widersprach benennt sich; keiner panisch, keiner still.

use rossnet::http::{antwort, lese, Methode, Schritt, KOERPER_KAPPE, KOPF_KAPPE};

/// Kopfzeilen + Leib zu Bytes stapeln (CRLF-Sitte).
fn strom(method: &str, pfad: &str, header: &[String], koerper: &[u8]) -> Vec<u8> {
    let mut s = format!("{method} {pfad} HTTP/1.1\r\n");
    for h in header {
        s.push_str(h);
        s.push_str("\r\n");
    }
    s.push_str("\r\n");
    let mut v = s.into_bytes();
    v.extend_from_slice(koerper);
    v
}

fn laenge(n: usize) -> String {
    format!("Content-Length: {n}")
}

#[test]
fn post_mit_leib_wird_fertig() {
    let leib = br#"{"hallo":"welt"}"#;
    let stoff = strom(
        "POST",
        "/v1/chat/completions",
        &[laenge(leib.len()), "Content-Type: application/json".into()],
        leib,
    );
    match lese(&stoff) {
        Schritt::Fertig(a) => {
            assert_eq!(a.methode, Methode::Post);
            assert_eq!(a.pfad, "/v1/chat/completions");
            assert_eq!(a.koerper, leib.to_vec());
        }
        anderes => panic!("Fertig erwartet, kam: {anderes:?}"),
    }
}

#[test]
fn stickweise_fuettern_bis_zum_leib() {
    let leib = b"12345";
    let stoff = strom("POST", "/x", &[laenge(5)], leib);
    // Nur der Kopf — noch nicht fertig.
    let kopf_only = &stoff[..stoff.len() - leib.len()];
    assert_eq!(lese(kopf_only), Schritt::BrauchtMehr);
    // Halber Leib — noch nicht fertig.
    let halb = strom("POST", "/x", &[laenge(5)], b"12");
    assert_eq!(lese(&halb), Schritt::BrauchtMehr);
    // Ganze Bytes — fertig.
    assert!(matches!(lese(&stoff), Schritt::Fertig(_)));
}

#[test]
fn gelinde_kost_auch_mit_nur_n() {
    // CRLF ist Sitte, nicht Gesetz: nackte LF gehen auch.
    let stoff = b"GET /health HTTP/1.1\nHost: ross\n\n".to_vec();
    match lese(&stoff) {
        Schritt::Fertig(a) => {
            assert_eq!(a.methode, Methode::Get);
            assert_eq!(a.pfad, "/health");
            assert!(a.koerper.is_empty(), "GET ohne Laenge hat keinen Leib");
        }
        anderes => panic!("Fertig erwartet, kam: {anderes:?}"),
    }
}

#[test]
fn laenge_case_insensitive_und_eindeutig() {
    let stoff = strom(
        "POST",
        "/x",
        &["CoNtEnT-lEnGtH: 3".into(), laenge(3)],
        b"abc",
    );
    assert!(matches!(lese(&stoff), Schritt::Fertig(_)));
    // Zwei Laengen, ein Sinn — auch gut. Zwei Widersprueche — benannt.
    let zweimal = strom("POST", "/x", &[laenge(3), laenge(4)], b"abc");
    match lese(&zweimal) {
        Schritt::Misslungen(w) => assert!(w.contains("zwei Content-Length"), "{w}"),
        anderes => panic!("Widerspruch erwartet, kam: {anderes:?}"),
    }
}

#[test]
fn chunked_wird_abgesagt() {
    let stoff = strom(
        "POST",
        "/x",
        &[laenge(3), "Transfer-Encoding: chunked".into()],
        b"abc",
    );
    match lese(&stoff) {
        Schritt::Misslungen(w) => assert!(w.contains("Chunked"), "{w}"),
        anderes => panic!("Absage erwartet, kam: {anderes:?}"),
    }
}

#[test]
fn kappen_halten_die_wacht() {
    // Leib-Deklaration ueber der Kappe — schon der Kopf allein genuegt.
    let stoff = strom("POST", "/x", &[laenge(KOERPER_KAPPE + 1)], b"");
    match lese(&stoff) {
        Schritt::Misslungen(w) => assert!(w.contains("1048576"), "{w}"),
        anderes => panic!("Kappenwort erwartet, kam: {anderes:?}"),
    }
    // Kopf ohne Ende, ueber der Kappe gewachsen — kein endloses Warten.
    let muell = vec![b'a'; KOPF_KAPPE + 1];
    assert!(matches!(lese(&muell), Schritt::Misslungen(_)));
    // Kopf mit Ende, aber uebergross — dasselbe Wort.
    let breit = strom(
        "POST",
        "/x",
        &[format!("X-Full: {}", "z".repeat(KOPF_KAPPE))],
        b"",
    );
    match lese(&breit) {
        Schritt::Misslungen(w) => assert!(w.contains("Kappe"), "{w}"),
        anderes => panic!("Kappenwort erwartet, kam: {anderes:?}"),
    }
    // Zeilen-Kappe: 65 Headerzeilen sind keine Kopfzeilen mehr.
    let viele: Vec<String> = (0..65).map(|i| format!("X-H-{i}: 1")).collect();
    let stoff = strom("POST", "/x", &viele, b"");
    match lese(&stoff) {
        Schritt::Misslungen(w) => assert!(w.contains("64"), "{w}"),
        anderes => panic!("Zeilenwort erwartet, kam: {anderes:?}"),
    }
}

#[test]
fn widersprueche_benennen_sich() {
    // Unbekannte Methode.
    match lese(&strom("TRACE", "/x", &[], b"")) {
        Schritt::Misslungen(w) => assert!(w.contains("TRACE"), "{w}"),
        anderes => panic!("Methodenwort erwartet, kam: {anderes:?}"),
    }
    // Fremde Version.
    let fremd = b"POST /x HTTP/2.0\r\n\r\n".to_vec();
    assert!(matches!(lese(&fremd), Schritt::Misslungen(_)));
    // Leerer Strom wartet; nackter Trenner mahnt die Anfragezeile an.
    assert_eq!(lese(b""), Schritt::BrauchtMehr);
    match lese(b"\r\n\r\n") {
        Schritt::Misslungen(w) => assert!(w.contains("Anfragezeile"), "{w}"),
        anderes => panic!("Zeilenwort erwartet, kam: {anderes:?}"),
    }
    // Pfad ohne Schragsrrag.
    let schief = b"POST x HTTP/1.1\r\n\r\n".to_vec();
    assert!(matches!(lese(&schief), Schritt::Misslungen(_)));
    // Kopfzeile ohne Doppelpunkt.
    let stoff = b"POST /x HTTP/1.1\r\ndurcheinander\r\n\r\n".to_vec();
    match lese(&stoff) {
        Schritt::Misslungen(w) => assert!(w.contains("Doppelpunkt"), "{w}"),
        anderes => panic!("Spaltwort erwartet, kam: {anderes:?}"),
    }
    // Nicht lesbarer Kopf.
    let muell = [
        b'P', b'O', b'S', b'T', b' ', b'/', b' ', b'H', b'T', b'T', b'P', b'/', b'1', b'.', b'1',
        b'\r', b'\n', b'\r', b'\n', 0xff, 0xfe,
    ];
    // Der Muell steht hinter dem Trenner — der Kopf selbst ist lesbar.
    match lese(&muell) {
        Schritt::Fertig(_) => {}
        anderes => panic!("Fertig erwartet, kam: {anderes:?}"),
    }
    let muell_kopf = [0xff, 0xfe, b'\r', b'\n', b'\r', b'\n'];
    assert!(matches!(lese(&muell_kopf), Schritt::Misslungen(_)));
}

#[test]
fn pipeline_bytes_hinter_dem_leib_ruhen() {
    let mut stoff = strom("POST", "/x", &[laenge(3)], b"abc");
    stoff.extend_from_slice(b"POST /y HTTP/1.1\r\n\r\n");
    match lese(&stoff) {
        Schritt::Fertig(a) => assert_eq!(a.koerper, b"abc".to_vec()),
        anderes => panic!("Fertig erwartet, kam: {anderes:?}"),
    }
}

#[test]
fn antwort_bytebild_ist_fest() {
    let feld = antwort(404, "Not Found", "application/json", b"{\"a\":1}");
    assert_eq!(
        feld,
        b"HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: 7\r\nConnection: close\r\n\r\n{\"a\":1}"
    );
}

/// Gate-Fund F6: `Content-Length : 5` (Leerlauf vor dem Doppelpunkt)
/// uebersieht ein strenges Frontend — Ross darf darin keine Leiblaenge
/// sehen (Schleichpfad-Klasse). Ablehnung ist die ehrliche Antwort.
#[test]
fn headername_mit_leerlauf_um_den_doppelpunkt_wird_abgelehnt() {
    for stoff in [
        &b"POST / HTTP/1.1\r\nContent-Length : 5\r\n\r\n"[..],
        &b"POST / HTTP/1.1\r\nContent-Length\t: 5\r\n\r\n"[..],
        &b"POST / HTTP/1.1\r\n Content-Length: 5\r\n\r\n"[..],
    ] {
        match lese(stoff) {
            Schritt::Misslungen(g) => assert!(g.contains("Leerlauf"), "{g}"),
            anderes => panic!("Misslungen erwartet, kam: {anderes:?}"),
        }
    }
    // Namensraum DAHINTER bleibt erlaubt (RFC-Sitte): nur um den
    // Doppelpunkt selbst ist Leerlauf verwaist.
    assert!(matches!(
        lese(&b"POST / HTTP/1.1\r\nContent-Length: 5\r\n\r\n"[..]),
        Schritt::BrauchtMehr
    ));
}

// ——— Klägerseite (M6-4): Antworten lesen ———

use rossnet::http::{anfrage, lese_antwort, Antwortschritt};

/// Runde Bahn: was der eigene Antwort-Schreiber baut, liesst der
/// Antwort-Leser wortgleich zurueck.
#[test]
fn antwort_runde_bahn() {
    let feld = rossnet::http::antwort(200, "OK", "image/jpeg", b"\xff\xd8\xff\xe0 resto");
    match lese_antwort(&feld) {
        Antwortschritt::Fertig(a) => {
            assert_eq!(a.status, 200);
            assert_eq!(a.grund, "OK");
            assert_eq!(a.koerper, b"\xff\xd8\xff\xe0 resto");
        }
        anderes => panic!("Fertig erwartet, kam: {anderes:?}"),
    }
}

#[test]
fn antwort_stueckweise_braucht_mehr() {
    let feld = rossnet::http::antwort(200, "OK", "text/plain", b"zwolf byte");
    for take in 1..feld.len() {
        assert!(
            matches!(lese_antwort(&feld[..take]), Antwortschritt::BrauchtMehr),
            "{take}"
        );
    }
    assert!(matches!(lese_antwort(&feld), Antwortschritt::Fertig(_)));
}

#[test]
fn antwortohne_laenge_ist_leerer_leib() {
    match lese_antwort(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n") {
        Antwortschritt::Fertig(a) => {
            assert_eq!(a.status, 204);
            assert!(a.koerper.is_empty());
        }
        anderes => panic!("Fertig erwartet, kam: {anderes:?}"),
    }
}

#[test]
fn antwort_misslungen_nennt_den_grund() {
    // Transportkodierung: benannt abgelehnt (wie beim Anfragen-Leser).
    match lese_antwort(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n") {
        Antwortschritt::Misslungen(g) => assert!(g.contains("Transportkodierung"), "{g}"),
        anderes => panic!("Misslungen erwartet, kam: {anderes:?}"),
    }
    // Status ausserhalb der Welt.
    match lese_antwort(b"HTTP/1.1 99 Wie?viele\r\nContent-Length: 0\r\n\r\n") {
        Antwortschritt::Misslungen(g) => assert!(g.contains("100..999"), "{g}"),
        anderes => panic!("Misslungen erwartet, kam: {anderes:?}"),
    }
    // Zwei Content-Length, zwei Dinge.
    match lese_antwort(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 3\r\n\r\nabc") {
        Antwortschritt::Misslungen(g) => assert!(g.contains("zwei"), "{g}"),
        anderes => panic!("Misslungen erwartet, kam: {anderes:?}"),
    }
    // Falsche Version.
    match lese_antwort(b"HTTP/2.0 200 OK\r\nContent-Length: 0\r\n\r\n") {
        Antwortschritt::Misslungen(g) => assert!(g.contains("HTTP/1."), "{g}"),
        anderes => panic!("Misslungen erwartet, kam: {anderes:?}"),
    }
}

#[test]
fn anfrage_baut_die_kunde_zeile() {
    let feld = anfrage(rossnet::http::Methode::Get, "10.0.2.2:8099", "/wolke/liste");
    let text = core::str::from_utf8(&feld).unwrap();
    assert!(text.starts_with("GET /wolke/liste HTTP/1.1\r\n"), "{text}");
    assert!(text.contains("Host: 10.0.2.2:8099\r\n"));
    assert!(text.ends_with("Connection: close\r\n\r\n"));
    // Und der eigene Anfragen-Leser versteht die gebaute Kunde.
    match rossnet::http::lese(&feld) {
        Schritt::Fertig(a) => {
            assert_eq!(a.methode, rossnet::http::Methode::Get);
            assert_eq!(a.pfad, "/wolke/liste");
        }
        anderes => panic!("Fertig erwartet, kam: {anderes:?}"),
    }
}
