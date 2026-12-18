//! Goldproben der Paketschicht (M3-4): Bauen, Lesen, Verwerfen.
//! Adressen und Pruefsummen werden **nachgerechnet wie im echten
//! Rahmen** — erwartet wird stets das ganze Feld, nie ein Detail.

use rossnet::paket::{
    pruefsumme, udp_bauen, udp_lesen, Datagramm, Marke, PaketFehler, ETHERTYP_IPV4, PROTOKOLL_UDP,
    RAHMEN_MAX,
};

const EIGENE_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
const GATEWAY_MAC: [u8; 6] = [0x52, 0x55, 0x0a, 0x00, 0x02, 0x02];
const EIGEN_IP: [u8; 4] = [10, 0, 2, 15];
const GW_IP: [u8; 4] = [10, 0, 2, 2];

fn marke() -> Marke {
    Marke {
        quell_ip: EIGEN_IP,
        ziel_ip: GW_IP,
        quell_port: 5555,
        ziel_port: 7,
    }
}

fn bauen(daten: &[u8]) -> ([u8; RAHMEN_MAX], usize) {
    udp_bauen(&EIGENE_MAC, &GATEWAY_MAC, &marke(), daten).expect("Passender Rahmen")
}

#[test]
fn roundtrip_behaelt_adressen_porte_und_pruefsumme() {
    let (feld, la) = bauen(b"ROSS-UDP-1");
    let d = udp_lesen(&feld[..la]).expect("Korrektes Datagramm");
    let Datagramm {
        quell_mac,
        marke: m,
        daten,
        geprueft,
    } = d;
    assert_eq!(quell_mac, EIGENE_MAC, "Absender-MAC aus dem Kopf");
    assert_eq!(m, marke(), "alle vier Marken wieder da");
    assert_eq!(daten, &b"ROSS-UDP-1"[..]);
    assert!(geprueft, "berechnete Pruefsumme wird bestaetigt");
    // Kopffeld-Identitaet (bytes, keine Detailpruefung).
    assert_eq!(&feld[..6], &GATEWAY_MAC);
    assert_eq!(&feld[6..12], &EIGENE_MAC);
    assert_eq!(u16::from_be_bytes([feld[12], feld[13]]), ETHERTYP_IPV4);
    assert_eq!(feld[14], 0x45, "Version 4, IHL 5");
    assert_eq!(feld[14 + 9], PROTOKOLL_UDP);
}

#[test]
fn leere_last_und_randvolle_last() {
    // Leeres Datagramm: UDP-Laenge 8, polstert auf 60.
    let (feld, la) = bauen(b"");
    assert_eq!(la, 60, "Ethernet-Mindestlaenge");
    let d = udp_lesen(&feld[..la]).expect("Auch leer gueltig");
    assert!(d.daten.is_empty());
    // Randvoll: 214 Byte Nutzdaten fuellen den 256er-Ring exakt aus
    // (256 − 14 Eth − 20 IPv4 − 8 UDP) und gehen noch durch.
    let voll = [0xa5u8; 214];
    let (feld, la) = bauen(&voll);
    assert_eq!(la, 256);
    assert_eq!(udp_lesen(&feld[..la]).unwrap().daten.len(), 214);
    // Die obere Grenze des Baus ist das grosse Ethernet-Feld (1514):
    // 1472 Byte passen, 1473 nicht mehr.
    assert!(udp_bauen(&EIGENE_MAC, &GATEWAY_MAC, &marke(), &[0u8; 1472]).is_some());
    assert!(udp_bauen(&EIGENE_MAC, &GATEWAY_MAC, &marke(), &[0u8; 1473]).is_none());
}

#[test]
fn stuemper_in_den_daten_wird_benannt() {
    let (mut feld, la) = bauen(b"ROSS-UDP-1");
    // Das **letzte Nutzdaten-Byte** kippen (Offset 42 = 14+20+8 ist der
    // Datenanfang — Polsterstellen dahinter deckt die Pruefsumme nicht).
    feld[42 + 9 - 1] ^= 0x01;
    assert_eq!(udp_lesen(&feld[..la]), Err(PaketFehler::PruefsummeUdp));
}

#[test]
fn kopfspiele_werden_schicht_um_schicht_abgewiesen() {
    let (feld, la) = bauen(b"ROSS-UDP-1");
    // 1. Zu kurz fuer jeden Kopf.
    assert_eq!(udp_lesen(&feld[..30]), Err(PaketFehler::KopfZuKurz));
    // 2. Ether-Typ vertauscht (0x0806 wie ARP).
    let mut f = feld;
    f[12] = 0x08;
    f[13] = 0x06;
    assert_eq!(udp_lesen(&f[..la]), Err(PaketFehler::KeinIpv4(0x0806)));
    // 3. Version 6 statt 4.
    let mut f = feld;
    f[14] = 0x65;
    assert_eq!(udp_lesen(&f[..la]), Err(PaketFehler::KopfSatzFalsch));
    // 4. IHL 6 (20 Byte) statt 5.
    let mut f = feld;
    f[14] = 0x46;
    assert_eq!(udp_lesen(&f[..la]), Err(PaketFehler::KopfSatzFalsch));
    // 5. IPv4-Gesamtlaenge hoeher als das Feld.
    let mut f = feld;
    f[16..18].copy_from_slice(&9999u16.to_be_bytes());
    assert_eq!(
        udp_lesen(&f[..la]),
        Err(PaketFehler::LaengeWiderspruechlich)
    );
    // 6. Kopf-Pruefsumme beschadigt (ein Byte im Kopf kippen).
    let mut f = feld;
    f[22] ^= 0xff; // TTL-Feld, von der Kopfpruefsumme gedeckt
    assert_eq!(udp_lesen(&f[..la]), Err(PaketFehler::Kopfpruefsumme));
    // 7. Protokoll TCP (6) statt UDP — Kopfpruefsumme vorher neu rechnen,
    // sonst ruegt der Leser nur die Summe.
    let mut f = feld;
    f[14 + 9] = 6;
    f[14 + 10] = 0;
    f[14 + 11] = 0;
    let klang = pruefsumme(&f[14..34]);
    f[14 + 10..14 + 12].copy_from_slice(&klang.to_be_bytes());
    assert_eq!(udp_lesen(&f[..la]), Err(PaketFehler::KeinUdp(6)));
}

#[test]
fn uebergrosses_gesamt_ueberlebt_ohne_panic() {
    // Ein Angreifer liefert ein Feld, das groesser ist als ein
    // Ethernet-Rahmen (z. B. ein Ringpuffer von 4 KiB), mit widerspruchs-
    // freiem, aber uebergrossem IPv4-Gesamtlaengen-Feld. Ohne die
    // Rahmen-Obergrenze laeuft der Leser bis in die Pseudokopf-Rechnung
    // und schneidet `ps[12..12 + ula]` ueber das 1514-Byte-Feld hinaus —
    // ein Panic, kein Fehler. Die Grenze muss die Ablehnung sein.
    let (feld, _) = bauen(b"x");
    let mut gross = vec![0u8; 4096];
    gross[..feld.len()].copy_from_slice(&feld);
    // Gesamtlaenge auf 3000 (quer zu jedem Ethernet-Rahmen), IHL bleibt 5.
    gross[16..18].copy_from_slice(&3000u16.to_be_bytes());
    assert_eq!(udp_lesen(&gross), Err(PaketFehler::LaengeWiderspruechlich));
}

#[test]
fn kopf_pruefsumme_eigenschaft_und_udp_null_durchgewinkt() {
    let (feld, la) = bauen(b"x");
    // RFC-1071-Eigenschaft: ueber dem fertigen Kopffeld steht 0.
    assert_eq!(pruefsumme(&feld[14..34]), 0);
    // UDP-Pruefsumme auf 0 loeschen (IPv4 erlaubt das, RFC 768): der
    // Leser winkt durch und sagt `geprueft = false`.
    let mut f = feld;
    f[34 + 6] = 0;
    f[34 + 7] = 0;
    let d = udp_lesen(&f[..la]).expect("Null-Pruefsumme ist erlaubt");
    assert!(!d.geprueft);
    assert_eq!(d.daten, b"x");
}

#[test]
fn udp_laenge_widerspruechlich_zu_ipv4() {
    let (mut feld, la) = bauen(b"ROSS-UDP-1");
    // UDP-Laenge auf 100 setzen, IPv4-Laenge bleibt — Widerspruch.
    feld[34 + 4..34 + 6].copy_from_slice(&100u16.to_be_bytes());
    assert_eq!(
        udp_lesen(&feld[..la]),
        Err(PaketFehler::LaengeWiderspruchUdp)
    );
}

#[test]
fn marke_umdrehen_ist_rueckweg() {
    let m = marke();
    let r = m.umdrehen();
    assert_eq!(
        r,
        Marke {
            quell_ip: GW_IP,
            ziel_ip: EIGEN_IP,
            quell_port: 7,
            ziel_port: 5555,
        }
    );
    assert_eq!(r.umdrehen(), m, "zweimal drehen ist der Hinweg");
}

// — TCP (M3-4) —

fn tcp_bauen_test(daten: &[u8]) -> ([u8; RAHMEN_MAX], usize) {
    rossnet::paket::tcp_bauen(
        &EIGENE_MAC,
        &GATEWAY_MAC,
        &marke(),
        1000,
        0,
        rossnet::paket::FAHNE_SYN,
        64240,
        daten,
    )
    .expect("Passendes Segment")
}

#[test]
fn tcp_roundtrip_behaelt_zaehler_fahnen_und_pflichtpruefsumme() {
    let (feld, la) = tcp_bauen_test(b"HALLO-TCP");
    let s = rossnet::paket::tcp_lesen(&feld[..la]).expect("Korrektes Segment");
    assert_eq!(s.quell_mac, EIGENE_MAC);
    assert_eq!(s.marke, marke());
    assert_eq!(s.sequenz, 1000);
    assert_eq!(s.bestaetigung, 0);
    assert_eq!(s.fahnen, rossnet::paket::FAHNE_SYN);
    assert_eq!(s.fenster, 64240);
    assert_eq!(s.daten, &b"HALLO-TCP"[..]);
    // Kopf-Identitaeten.
    assert_eq!(feld[14 + 9], rossnet::paket::PROTOKOLL_TCP);
    assert_eq!(feld[14 + 20 + 12], 0x50, "Data Offset 5");
}

#[test]
fn tcp_stuemper_und_null_pruefsumme_werden_benannt() {
    let (mut feld, la) = tcp_bauen_test(b"TCP-ELEND");
    // Datenbyte (Offset 14+20+20 = 54) kippen — Pruefsumme muss ruegen.
    feld[54] ^= 0x01;
    assert_eq!(
        rossnet::paket::tcp_lesen(&feld[..la]),
        Err(PaketFehler::PruefsummeTcp)
    );
    // Und die TCP-Pruefsumme auf 0 — bei TCP Pflicht, also ein Fehler.
    let (mut feld, la) = tcp_bauen_test(b"x");
    feld[14 + 20 + 16] = 0;
    feld[14 + 20 + 17] = 0;
    assert_eq!(
        rossnet::paket::tcp_lesen(&feld[..la]),
        Err(PaketFehler::PruefsummeTcp)
    );
}

#[test]
fn tcp_fremde_protokolle_und_kopfsaetze_abgewiesen() {
    // UDP-Rahmen als TCP gelesen -> KeinTcp(17). Last lang genug, damit
    // die IPv4-Gesamtlaenge nicht schon den TCP-Minimalkopf verfehlt.
    let (feld, la) = bauen(b"NEIN-NEIN-NEIN");
    assert_eq!(
        rossnet::paket::tcp_lesen(&feld[..la]),
        Err(PaketFehler::KeinTcp(PROTOKOLL_UDP))
    );
    // Zu kurz fuer den TCP-Kopf.
    assert_eq!(
        rossnet::paket::tcp_lesen(&feld[..30]),
        Err(PaketFehler::KopfZuKurz)
    );
    // Data Offset auf 4 (16 Byte) gesetzt -> KopfSatzTcp.
    let (mut feld, la) = tcp_bauen_test(b"x");
    feld[14 + 20 + 12] = 0x40;
    // Kopfpruefsumme andern wir nicht — Data-Offset ist gedeckt, der
    // Leser prueft Laenge vor Pruefsumme; aber der TCP-Pruefsummen-Test
    // kommt erst nach Data-Offset-Pruefung, also direkt KopfSatzTcp.
    assert_eq!(
        rossnet::paket::tcp_lesen(&feld[..la]),
        Err(PaketFehler::KopfSatzTcp)
    );
}

#[test]
fn tcp_leeres_segment_und_randvolle_last() {
    // Handshake-Segment ohne Nutzdaten (SYN).
    let (feld, la) = tcp_bauen_test(b"");
    let s = rossnet::paket::tcp_lesen(&feld[..la]).expect("SYN ist gueltig");
    assert!(s.daten.is_empty());
    assert_eq!(s.fahnen, rossnet::paket::FAHNE_SYN);
    // Rand: 1460 Byte Nutzdaten (20+20+1460 = 1500 Kopf+Daten, Feld 1514).
    assert!(rossnet::paket::tcp_bauen(
        &EIGENE_MAC,
        &GATEWAY_MAC,
        &marke(),
        0,
        0,
        rossnet::paket::FAHNE_ACK,
        0,
        &[0u8; 1460]
    )
    .is_some());
    assert!(rossnet::paket::tcp_bauen(
        &EIGENE_MAC,
        &GATEWAY_MAC,
        &marke(),
        0,
        0,
        rossnet::paket::FAHNE_ACK,
        0,
        &[0u8; 1461]
    )
    .is_none());
}
