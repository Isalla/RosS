//! Goldproben (M6-1): Postkasten-Rundweg und Exit-Übersetzung.

use rosshyp::post::{schacht, Art, Brief};
use rosshyp::{art_aus_exit_grund, Postkasten, ZAUBER};

#[test]
fn leerer_kasten_ist_keine_nachricht() {
    let k = Postkasten::neu();
    assert_eq!(k.hebe(), Brief::Leere);
}

#[test]
fn lege_und_hebe_sind_der_rundweg() {
    let mut k = Postkasten::neu();
    k.lege(Art::Ruf, 2, 0xdead, 7);
    assert_eq!(
        k.hebe(),
        Brief::Nachricht {
            art: Art::Ruf,
            feld1: 2,
            feld2: 0xdead,
            takt: 7
        }
    );
    k.leere();
    assert_eq!(k.hebe(), Brief::Leere);
    assert_eq!(k.schacht(schacht::ZAUBER), 0);
}

#[test]
fn halb_geschriebene_nachrichten_zerfallen_zu_leere() {
    // Nur die Art ohne Zauber — ein Riss im Schreiben, kein Brief.
    let mut k = Postkasten::neu();
    k.setze_schacht(schacht::ART, Art::Aus as u64);
    assert_eq!(k.hebe(), Brief::Leere);
    // Zauber da, Art Null — kaputter Brief: nicht Leere (sonst bliebe er
    // liegen), sondern Fremdes, damit der Kernel ihn abräumt und merkt.
    let mut k = Postkasten::neu();
    k.setze_schacht(schacht::ZAUBER, ZAUBER);
    match k.hebe() {
        Brief::Nachricht { art, .. } => assert_eq!(art, Art::Fremdes),
        Brief::Leere => panic!("kaputter Brief darf nicht Leere sein"),
    }
    // Zauber + unbekannte Art → ebenso Fremdes, nie ein Abbruch.
    k.setze_schacht(schacht::ART, 99);
    match k.hebe() {
        Brief::Nachricht { art, .. } => assert_eq!(art, Art::Fremdes),
        Brief::Leere => panic!("Fremdes darf nicht Leere sein"),
    }
}

#[test]
fn exit_gruende_werden_zu_botschaften() {
    assert_eq!(art_aus_exit_grund(12), Art::Aus); // HLT
    assert_eq!(art_aus_exit_grund(18), Art::Ruf); // VMCALL
    assert_eq!(art_aus_exit_grund(52), Art::Herz); // Preemption-Timer
    assert_eq!(art_aus_exit_grund(10), Art::Fremdes); // CPUID
    assert_eq!(art_aus_exit_grund(0), Art::Fremdes); // Exception
    assert_eq!(art_aus_exit_grund(1 << 31), Art::Fremdes); // Entry failure
}

#[test]
fn herzschlag_zaehlt_hoch() {
    let mut k = Postkasten::neu();
    for takt in 1..=4u64 {
        k.lege(Art::Herz, takt, 0, takt);
        match k.hebe() {
            Brief::Nachricht { art, takt: g, .. } => {
                assert_eq!(art, Art::Herz);
                assert_eq!(g, takt);
            }
            Brief::Leere => panic!("Herzschlag verloren?"),
        }
    }
}
