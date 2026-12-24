//! Goldproben (M6-1): die gebaute EPT-Identitäts-Tafel.
//!
//! Seit M6-1b trägt die Tafel drei Rechte: RAM (WB) im Kern, Raum (UC)
//! darüber — Bildstreifen und Geräte wohnen über dem RAM, den der Wirt in
//! der Root weiter braucht — und Fenster (UC), die das RAM-Recht an einer
//! Stelle **überlagern**: der Postkasten liegt im RAM und bleibt doch UC.

use rosshyp::ept::{eintrag, Ept, EptGrund, FENSTER, RAM, SEITE, STUFE};

/// Eintrag an (Seitennummer, Slot) im flachen Bild.
fn lade(e: &Ept, seite: usize, slot: usize) -> u64 {
    e.bild[seite * 512 + slot]
}

const BASIS: u64 = 0x1_0000;
const GIB: u64 = 1u64 << 30;

#[test]
fn deckt_ram_als_wb_und_raum_darueber_als_uc() {
    // 128 MiB RAM, Raum bis 5 GiB — fünf 1-GiB-Rahmen, alles über dem
    // RAM UC (Bildstreifen, Gerätefenster), darunter WB.
    let e = Ept::baue(BASIS, 128 * STUFE, 5 * GIB, &[], None, None).expect("baut");
    assert_eq!(e.seitenanzahl, 7, "PML4 + PDPT + 5×PD");
    assert_eq!(e.rahmen_anzahl, 5);
    assert_eq!(e.bild.len(), e.seitenanzahl * 512);
    // PML4: ein Eintrag für den 512-GiB-Bereich, nicht einer je GiB.
    assert_eq!(lade(&e, 0, 0), (BASIS + SEITE as u64) | eintrag::RWX);
    for slot in 1..5 {
        assert_eq!(lade(&e, 0, slot), 0, "PML4-Slot {slot} bleibt leer");
    }
    // PDPT: je Rahmen genau eine PD; die PD-Seiten stehen ab Seite 2.
    for r in 0..5 {
        let pd = BASIS + (2 + r) as u64 * SEITE as u64;
        assert_eq!(lade(&e, 1, r), pd | eintrag::RWX);
    }
    // RAM: Stufen 0..127 in PD-Seite 2 — WB, RWX, riesig.
    assert_eq!(lade(&e, 2, 0), RAM);
    assert_eq!(lade(&e, 2, 1), STUFE | RAM);
    assert_eq!(lade(&e, 2, 127), (127 * STUFE) | RAM);
    // Raum: hinter dem RAM regiert UC — ohne Execute, mit IPAT.
    assert_eq!(lade(&e, 2, 128), (128 * STUFE) | FENSTER, "256 MiB: UC");
    assert_eq!(
        lade(&e, 6, 0),
        (4 * GIB) | FENSTER,
        "4 GiB (Bildstreifen-Gegend): UC"
    );
    // Jenseits des Raums ist Ruh: der letzte Slot des letzten Rahmens
    // (4 GiB + 1022 MiB) liegt noch im Raum — UC — und dahinter nichts.
    assert_eq!(
        lade(&e, 6, 511),
        (4 * GIB + 511 * STUFE) | FENSTER,
        "letzter Stufenschritt des Raums"
    );
}

#[test]
fn pml4_ueber_512_gib_verwendet_zweite_pdpt_seite() {
    // 513 GiB: PML4[0] und PML4[1], zwei PDPT-Seiten und 513 PD-Seiten.
    let e = Ept::baue(BASIS, 128 * STUFE, 513 * GIB, &[], None, None).expect("baut");
    assert_eq!(e.seitenanzahl, 516, "PML4 + 2×PDPT + 513×PD");
    assert_eq!(lade(&e, 0, 0), (BASIS + SEITE as u64) | eintrag::RWX);
    assert_eq!(lade(&e, 0, 1), (BASIS + 2 * SEITE as u64) | eintrag::RWX);
    // Der zweite PDPT-Eintrag gehört zu Rahmen 512 und zeigt auf PD-Seite 515.
    assert_eq!(lade(&e, 2, 0), (BASIS + 515 * SEITE as u64) | eintrag::RWX);
    assert_eq!(e.stufe_fuer(512 * GIB), Some((512 * GIB) | FENSTER));
    assert_eq!(e.stufe_fuer(513 * GIB), None);
}

#[test]
fn fenster_ueberlagert_ram_recht() {
    // 256 MiB RAM, Raum 512 MiB, Postkasten-Fenster bei 128 MiB — UC
    // gewinnt über WB, die Nachbarn bleiben WB.
    let e = Ept::baue(BASIS, 128 * STUFE, 256 * STUFE, &[64 * STUFE], None, None).expect("baut");
    assert_eq!(
        lade(&e, 2, 64),
        (64 * STUFE) | FENSTER,
        "Stufe 64 = 128 MiB: UC überlagert"
    );
    assert_eq!(lade(&e, 2, 63), (63 * STUFE) | RAM, "davor WB");
    assert_eq!(lade(&e, 2, 65), (65 * STUFE) | RAM, "dahinter WB");
    assert_eq!(
        e.stufe_fuer(64 * STUFE),
        Some((64 * STUFE) | FENSTER),
        "Rückleseweg zeigt UC"
    );
}

#[test]
fn eintrags_bits_sind_die_rechten() {
    // RAM: WB dazu lesen/schreiben/ausführen, riesig, kein IPAT.
    assert_eq!(RAM & eintrag::RWX, eintrag::RWX);
    assert_eq!(RAM & eintrag::WB, eintrag::WB);
    assert_eq!(RAM & eintrag::RIESEN, eintrag::RIESEN);
    assert_eq!(RAM & eintrag::IPAT, 0);
    // Fenster: nur lesen/schreiben, kein Execute, kein WB (UC), IPAT + riesig.
    assert_eq!(FENSTER & eintrag::RWX, 0b011);
    assert_eq!(FENSTER & eintrag::WB, 0);
    assert_eq!(FENSTER & eintrag::IPAT, eintrag::IPAT);
    assert_eq!(FENSTER & eintrag::RIESEN, eintrag::RIESEN);
}

#[test]
fn ruecklesepfad_und_ept_zeiger() {
    let e = Ept::baue(BASIS, 128 * STUFE, 5 * GIB, &[3 * GIB], None, None).expect("baut");
    assert_eq!(e.stufe_fuer(0), Some(RAM));
    assert_eq!(e.stufe_fuer(6 * STUFE), Some((6 * STUFE) | RAM));
    assert_eq!(
        e.stufe_fuer(3 * GIB),
        Some((3 * GIB) | FENSTER),
        "Fenster UC"
    );
    assert_eq!(e.stufe_fuer(2 * GIB), Some((2 * GIB) | FENSTER), "Raum UC");
    assert_eq!(e.stufe_fuer(5 * GIB), None, "über dem letzten Rahmen");
    assert_eq!(Ept::zeiger(BASIS), BASIS | 0x1E, "WB | Page-Walk 4");
}

#[test]
fn umlenkung_legt_null_stufe_versetzt() {
    // M6-3: das Gast-Blatt wohnt frei vergeben, der Blob spricht es von
    // Null an — die ersten acht Gast-Seiten müssen auf dem Blatt landen,
    // der Rest der Null-Stufe bleibt Identität.
    let blatt = 64 * STUFE; // frei gewählte, seitengereine Grundlage
    let e = Ept::baue(
        BASIS,
        128 * STUFE,
        5 * GIB,
        &[3 * GIB],
        Some((blatt, 8)),
        None,
    )
    .expect("baut mit Umlenkung");
    assert_eq!(e.seitenanzahl, 1 + 1 + 5 + 1, "eine PT-Seite mehr");
    // PD-Eintrag 0 zeigt jetzt auf die PT (kein RIESEN-Bit) — die letzte
    // Seite des Bilds.
    let pd0 = e.pd_eintrag(0);
    assert_eq!(pd0 & eintrag::RIESEN, 0, "Null-Stufe ist 4 KiB");
    assert_eq!(pd0 & !0xFFF, BASIS + 7 * SEITE as u64, "PT = letzte Seite");
    // PT-Bild: Einträge 0..8 versetzt, Rest Identität, alle WB und RWX.
    let pt_anfang = (1 + 1 + 5) * 512;
    let pt = &e.bild[pt_anfang..pt_anfang + 512];
    for (s, eintrag) in pt.iter().enumerate().take(8) {
        assert_eq!(
            *eintrag,
            (blatt + (s as u64) * SEITE as u64) | eintrag::WB | eintrag::RWX,
            "Blattseite {s}"
        );
    }
    assert_eq!(
        pt[8],
        (8 * SEITE as u64) | eintrag::WB | eintrag::RWX,
        "danach Identität"
    );
    assert_eq!(pt[511], (511 * SEITE as u64) | eintrag::WB | eintrag::RWX);
    assert!(
        pt.iter().all(|e| e & eintrag::WB != 0),
        "kein UC im Blatt-Bereich"
    );
    // Die Stufe dahinter (2 MiB) bleibt die Riesenseite wie zuvor.
    assert_eq!(e.stufe_fuer(STUFE), Some(STUFE | RAM));
}

#[test]
fn umlenkung_wehrt_unsauberes_ab() {
    assert!(matches!(
        Ept::baue(
            BASIS,
            128 * STUFE,
            256 * STUFE,
            &[],
            Some((0x1234, 8)),
            None
        ),
        Err(EptGrund::FensterFalsch)
    ));
    assert!(matches!(
        Ept::baue(
            BASIS,
            128 * STUFE,
            256 * STUFE,
            &[],
            Some((64 * STUFE, 0)),
            None
        ),
        Err(EptGrund::FensterFalsch)
    ));
    assert!(matches!(
        Ept::baue(
            BASIS,
            128 * STUFE,
            256 * STUFE,
            &[],
            Some((64 * STUFE, 513)),
            None
        ),
        Err(EptGrund::FensterFalsch)
    ));
}

#[test]
fn grenzen_wehren_schieues_ab() {
    assert!(matches!(
        Ept::baue(BASIS + 1, 128 * STUFE, 256 * STUFE, &[], None, None),
        Err(EptGrund::BasisFalsch)
    ));
    assert!(
        matches!(
            Ept::baue(BASIS, 0, 256 * STUFE, &[], None, None),
            Err(EptGrund::RamStufeFalsch)
        ),
        "kein RAM"
    );
    assert!(
        matches!(
            Ept::baue(BASIS, 100 * 1024, 256 * STUFE, &[], None, None),
            Err(EptGrund::RamStufeFalsch)
        ),
        "Ram-Obergrenze nicht 2-MiB-rein"
    );
    assert!(
        matches!(
            Ept::baue(BASIS, 256 * STUFE, 128 * STUFE, &[], None, None),
            Err(EptGrund::RaumStufeFalsch)
        ),
        "Raum kleiner als RAM"
    );
    assert!(
        matches!(
            Ept::baue(BASIS, 128 * STUFE, 128 * STUFE + STUFE / 2, &[], None, None),
            Err(EptGrund::RaumStufeFalsch)
        ),
        "Raum-Obergrenze nicht stufengerein"
    );
    assert!(
        matches!(
            Ept::baue(BASIS, 128 * STUFE, 256 * STUFE, &[STUFE / 2], None, None),
            Err(EptGrund::FensterFalsch)
        ),
        "Fenster nicht stufengerein"
    );
    assert!(
        matches!(
            Ept::baue(BASIS, 128 * STUFE, 256 * STUFE, &[0], None, None),
            Err(EptGrund::FensterFalsch)
        ),
        "Fenster bei Null"
    );
    assert!(
        matches!(
            Ept::baue(BASIS, 128 * STUFE, 256 * STUFE, &[256 * STUFE], None, None),
            Err(EptGrund::FensterFalsch)
        ),
        "Fenster außerhalb des Raums"
    );
    assert!(matches!(
        Ept::baue(1u64 << 48, 128 * STUFE, 256 * STUFE, &[], None, None),
        Err(EptGrund::PhysikRahmen)
    ));
    assert!(matches!(
        Ept::baue(BASIS, 128 * STUFE, 1022 * GIB, &[], None, None),
        Err(EptGrund::ZuViel)
    ));
}

#[test]
fn loch_legt_die_geraetestufe_ohne_jedes_recht() {
    // M6-3b (docs/22 §M6-3): das Geraetefenster wohnt ueber dem RAM als
    // unbelegte 2-MiB-Stufe — wer sie anfasst, steigt mit Grund 48 aus.
    let loch = 200 * STUFE;
    let e = Ept::baue(BASIS, 128 * STUFE, 256 * STUFE, &[], None, Some(loch)).expect("baut");
    assert!(
        matches!(e.stufe_fuer(loch), None | Some(0)),
        "die Lochstufe tragt keinen Eintrag"
    );
    assert_eq!(e.pd_eintrag(loch), 0);
    assert_eq!(
        e.stufe_fuer(loch - STUFE).unwrap() & eintrag::RIESEN,
        eintrag::RIESEN
    );
    assert_eq!(
        e.stufe_fuer(loch + STUFE).unwrap() & eintrag::RIESEN,
        eintrag::RIESEN
    );
    // Der Rest der Tafel bleibt ungeroehrt: RAM WB, Raum UC.
    assert_eq!(e.stufe_fuer(0).unwrap() & 0x3F, RAM & 0x3F);
    assert_eq!(e.stufe_fuer(255 * STUFE).unwrap() & 0x3F, FENSTER & 0x3F);
}

#[test]
fn loch_wehrt_unvereinbares_ab() {
    // Ein Loch im RAM, schief oder ausserhalb des Raums — nie gebaut.
    assert!(matches!(
        Ept::baue(BASIS, 128 * STUFE, 256 * STUFE, &[], None, Some(64 * STUFE)),
        Err(EptGrund::FensterFalsch)
    ));
    assert!(matches!(
        Ept::baue(
            BASIS,
            128 * STUFE,
            256 * STUFE,
            &[],
            None,
            Some(200 * STUFE + 4096)
        ),
        Err(EptGrund::FensterFalsch)
    ));
    assert!(matches!(
        Ept::baue(
            BASIS,
            128 * STUFE,
            256 * STUFE,
            &[],
            None,
            Some(256 * STUFE)
        ),
        Err(EptGrund::FensterFalsch)
    ));
    // Und ein Fenster, das das Loch zupflastern will, ist unvereinbar.
    assert!(matches!(
        Ept::baue(
            BASIS,
            128 * STUFE,
            256 * STUFE,
            &[200 * STUFE],
            None,
            Some(200 * STUFE)
        ),
        Err(EptGrund::FensterFalsch)
    ));
}
