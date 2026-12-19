//! Goldproben (M6-1): die gebaute EPT-Identitäts-Tafel.

use rosshyp::ept::{eintrag, Ept, EptGrund, FENSTER, RAM, SEITE, STUFE};

/// Eintrag an (Seitennummer, Slot) im flachen Bild.
fn lade(e: &Ept, seite: usize, slot: usize) -> u64 {
    e.bild[seite * 512 + slot]
}

const BASIS: u64 = 0x1_0000;

#[test]
fn deckt_ram_lueckenlos_und_fenster_als_uc() {
    // 128 MiB RAM, Fenster bei 4 GiB — braucht fünf 1-GiB-Rahmen.
    let e = Ept::baue(BASIS, 128 * STUFE, &[4 << 30]).expect("baut");
    assert_eq!(e.seitenanzahl, 11, "PML4 + 5×(PDPT+PD)");
    assert_eq!(e.bild.len(), e.seitenanzahl * 512);
    // PML4: jeder Rahmen zeigt seitengerein auf seine PDPT (nur RWX).
    for r in 0..5 {
        let pdpt = BASIS + (1 + r) as u64 * SEITE as u64;
        assert_eq!(lade(&e, 0, r), pdpt | eintrag::RWX);
    }
    // PDPT: je Rahmen genau eine PD.
    for r in 0..5 {
        let pd = BASIS + (1 + 5 + r) as u64 * SEITE as u64;
        assert_eq!(lade(&e, 1 + r, 0), pd | eintrag::RWX);
    }
    // RAM: Stufen 0..127 in PD-Seite 6 — WB, RWX, riesig.
    assert_eq!(lade(&e, 6, 0), RAM);
    assert_eq!(lade(&e, 6, 1), STUFE | RAM);
    assert_eq!(lade(&e, 6, 127), (127 * STUFE) | RAM);
    assert_eq!(lade(&e, 6, 128), 0, "hinter dem RAM ist Ruh");
    // Fenster bei 4 GiB: Rahmen 4, Slot 0 — UC, kein Execute, kein WB.
    assert_eq!(lade(&e, 10, 0), (4u64 << 30) | FENSTER);
    // Unbenutzte Stellen im Bild sind Null.
    assert_eq!(lade(&e, 8, 511), 0);
}

#[test]
fn fenster_teilt_sich_den_rahmen_mit_dem_ram() {
    // 512 MiB RAM, Fenster direkt dahinter (noch Rahmen 0).
    let ram = 256 * STUFE;
    let e = Ept::baue(BASIS, ram, &[ram]).expect("baut");
    assert_eq!(e.seitenanzahl, 3, "ein Rahmen genügt");
    assert_eq!(lade(&e, 2, 256), ram | FENSTER, "Slot 256 = 512 MiB");
    assert_eq!(lade(&e, 2, 255), (255 * STUFE) | RAM);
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
    let e = Ept::baue(BASIS, 128 * STUFE, &[4 << 30]).expect("baut");
    assert_eq!(e.stufe_fuer(0), Some(RAM));
    assert_eq!(e.stufe_fuer(6 * STUFE), Some((6 * STUFE) | RAM));
    assert_eq!(e.stufe_fuer(4 << 30), Some((4u64 << 30) | FENSTER));
    assert_eq!(e.stufe_fuer(3 << 30), None, "ungerahmtes Niemandsland");
    assert_eq!(e.stufe_fuer(5 << 30), None, "über dem letzten Rahmen");
    assert_eq!(Ept::zeiger(BASIS), BASIS | 0x1E, "WB | Page-Walk 4");
}

#[test]
fn grenzen_wehren_schieues_ab() {
    assert!(matches!(
        Ept::baue(BASIS + 1, 128 * STUFE, &[]),
        Err(EptGrund::BasisFalsch)
    ));
    assert!(
        matches!(Ept::baue(BASIS, 0, &[]), Err(EptGrund::RamStufeFalsch)),
        "kein RAM"
    );
    assert!(
        matches!(
            Ept::baue(BASIS, 100 * 1024, &[]),
            Err(EptGrund::RamStufeFalsch)
        ),
        "Ram-Obergrenze nicht 2-MiB-rein"
    );
    assert!(
        matches!(
            Ept::baue(BASIS, 128 * STUFE, &[STUFE / 2]),
            Err(EptGrund::FensterFalsch)
        ),
        "Fenster nicht stufengerein"
    );
    assert!(
        matches!(
            Ept::baue(BASIS, 128 * STUFE, &[64 * STUFE]),
            Err(EptGrund::Ueberlappung)
        ),
        "Fenster im RAM"
    );
    assert!(
        matches!(
            Ept::baue(BASIS, 128 * STUFE, &[0]),
            Err(EptGrund::Ueberlappung)
        ),
        "Fenster bei Null"
    );
    assert!(matches!(
        Ept::baue(BASIS, 128 * STUFE, &[1u64 << 48]),
        Err(EptGrund::PhysikRahmen)
    ));
    assert!(matches!(
        Ept::baue(BASIS, 1u64 << 48, &[]),
        Err(EptGrund::ZuViel)
    ));
}
