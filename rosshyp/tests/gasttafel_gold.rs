//! Goldproben (M6-1b): die Gast-Seitentafel — Identität in 2-MiB-Stufen
//! nach Recht der normalen Longmode-Tafeln.

use rosshyp::ept::{SEITE, STUFE};
use rosshyp::gasttafel::{GastGrund, GastTafel, EINTRAG};

const BASIS: u64 = 0x2_0000;
const GIB: u64 = 1u64 << 30;

#[test]
fn identitaet_bis_vier_gib_in_sechs_seiten() {
    let t = GastTafel::baue(BASIS, 4 * GIB).expect("baut");
    assert_eq!(t.seitenanzahl, 6, "PML4 + PDPT + 4×PD");
    assert_eq!(t.rahmen_anzahl, 4);
    // PML4-Eintrag 0 zeigt auf die eine PDPT-Seite.
    assert_eq!(t.bild[0], (BASIS + SEITE as u64) | 0x3);
    assert_eq!(t.bild[1], 0, "kein zweiter PML4-Eintrag bis 512 GiB");
    // PDPT-Einträge 0..3 zeigen auf die PD-Seiten 2..5.
    for r in 0..4 {
        assert_eq!(
            t.bild[512 + r],
            (BASIS + (2 + r) as u64 * SEITE as u64) | 0x3
        );
    }
    // Blatt bei 0: vorhanden | schreibbar | riesig — kein NX, kein U.
    assert_eq!(t.stufe_fuer(0), Some(EINTRAG), "0x83: P|RW|PS");
    assert_eq!(t.stufe_fuer(6 * STUFE), Some((6 * STUFE) | EINTRAG));
    assert_eq!(
        t.stufe_fuer(4 * GIB - STUFE),
        Some((4 * GIB - STUFE) | EINTRAG)
    );
    assert_eq!(t.stufe_fuer(4 * GIB), None, "über der Tafel");
    assert_eq!(GastTafel::zeiger(BASIS), BASIS, "CR3 = nackte PML4-Basis");
}

#[test]
fn jeder_gib_rahmen_bekommt_einen_pdpt_eintrag_und_eine_pd() {
    let t = GastTafel::baue(BASIS, 2 * GIB).expect("baut");
    assert_eq!(t.seitenanzahl, 4);
    // PML4: nur Eintrag 0; PDPT: zwei Einträge auf PD-Seiten 2 und 3.
    assert_eq!(t.bild[0], (BASIS + SEITE as u64) | 0x3);
    assert_eq!(t.bild[1], 0);
    assert_eq!(t.bild[512], (BASIS + 2 * SEITE as u64) | 0x3);
    assert_eq!(t.bild[513], (BASIS + 3 * SEITE as u64) | 0x3);
    // PD (Seite 2): Slot 256 = halber GiB = 512 MiB.
    assert_eq!(t.bild[2 * 512 + 256], (GIB / 2) | EINTRAG);
    // Der zweite Rahmen liegt in PD-Seite 3, nicht in einem neuen PML4-Eintrag.
    assert_eq!(t.bild[3 * 512], GIB | EINTRAG);
}

#[test]
fn pml4_ueber_512_gib_verwendet_zweite_pdpt_seite() {
    let t = GastTafel::baue(BASIS, 513 * GIB).expect("baut");
    assert_eq!(t.seitenanzahl, 516, "PML4 + 2×PDPT + 513×PD");
    assert_eq!(t.bild[0], (BASIS + SEITE as u64) | 0x3);
    assert_eq!(t.bild[1], (BASIS + 2 * SEITE as u64) | 0x3);
    // Zweite PDPT-Seite, Slot 0 = Rahmen 512 -> PD-Seite 515.
    assert_eq!(t.bild[2 * 512], (BASIS + 515 * SEITE as u64) | 0x3);
    assert_eq!(t.stufe_fuer(512 * GIB), Some((512 * GIB) | EINTRAG));
    assert_eq!(t.stufe_fuer(513 * GIB), None);
}

#[test]
fn grenzen_wehren_schieues_ab() {
    assert!(matches!(
        GastTafel::baue(BASIS + 7, 4 * GIB),
        Err(GastGrund::BasisFalsch)
    ));
    assert!(matches!(
        GastTafel::baue(BASIS, 0),
        Err(GastGrund::BisStufeFalsch)
    ));
    assert!(matches!(
        GastTafel::baue(BASIS, STUFE / 2),
        Err(GastGrund::BisStufeFalsch)
    ));
    assert!(matches!(
        GastTafel::baue(BASIS, 1022 * GIB),
        Err(GastGrund::ZuViel)
    ));
    assert!(matches!(
        GastTafel::baue(1u64 << 48, STUFE),
        Err(GastGrund::PhysikRahmen)
    ));
}
