//! Goldproben (M6-1): Füllplan, Kopfwort und die Vorprüfung des
//! VM-Eintrags.

use rosshyp::vmcs::{feld_name, kopf_wort, vmcs_feld, EingangsGrund, Plan, PLAN_MAX};
use rosshyp::{Ept, FELDER};

/// Ein vollständiger, gültiger Ross-Demo-Gast-Plan.
fn gast_plan() -> Plan {
    let mut p = Plan::neu();
    p.schreibe(vmcs_feld::VPID, 1);
    p.schreibe(vmcs_feld::NADEL_STEUER, 0x36);
    p.schreibe(vmcs_feld::TRIEB_STEUER, 0x0401_e172);
    p.schreibe(vmcs_feld::TRIEB_ZWEIT, 1);
    p.schreibe(vmcs_feld::AUSE_STEUER, 0x002b_6dff);
    p.schreibe(vmcs_feld::EIN_STEUER, 0x13ff);
    p.schreibe(vmcs_feld::EPT_POINTER, Ept::zeiger(0x1_0000));
    p.schreibe(vmcs_feld::GAST_EFER, 0x0D00); // SCE|LME|NX
    p.schreibe(vmcs_feld::GAST_KR0, 0x8001_0011);
    p.schreibe(vmcs_feld::GAST_KR3, 0x2000);
    p.schreibe(vmcs_feld::GAST_KR4, 1 << 13);
    p.schreibe(vmcs_feld::GAST_STATUS, 0x2);
    p.schreibe(vmcs_feld::GAST_ANWEISUNG, 0x10_0000);
    p.schreibe(vmcs_feld::GAST_STACK, 0x20_0000);
    p.schreibe(vmcs_feld::GAST_CS, 0x08);
    p.schreibe(vmcs_feld::GAST_SS, 0x10);
    p.schreibe(vmcs_feld::WIRT_KR0, 0x8001_0011);
    p.schreibe(vmcs_feld::WIRT_KR3, 0x3000);
    p.schreibe(vmcs_feld::WIRT_KR4, (1 << 13) | 0x20);
    p.schreibe(vmcs_feld::WIRT_STACK, 0x9_0000);
    p.schreibe(vmcs_feld::WIRT_RIP, 0x9_1234);
    p
}

#[test]
fn kopfwort_traegt_nur_die_kennung() {
    assert_eq!(kopf_wort(0x1A), 0x1A);
    assert_eq!(kopf_wort(0x1A | (1 << 31)), 0x1A, "Schatten-Bit bleibt aus");
    assert_eq!(kopf_wort(0x7FFF_FFFF), 0x7FFF_FFFF);
}

#[test]
fn plan_ueberschreibt_und_zaehlt() {
    let mut p = Plan::neu();
    assert!(p.schreibe(vmcs_feld::GAST_ANWEISUNG, 7));
    p.schreibe(vmcs_feld::GAST_ANWEISUNG, 9);
    assert_eq!(p.eintraege().len(), 1);
    assert_eq!(p.wert(vmcs_feld::GAST_ANWEISUNG), Some(9));
    // Rand: PLAN_MAX Schlitze voll, der eine zu viel wird abgewiesen.
    let mut q = Plan::neu();
    for i in 0..PLAN_MAX as u32 {
        assert!(q.schreibe(0x6000_0000 + i, i as u64));
    }
    assert!(!q.schreibe(0x6FFF_FFFF, 1), "kein Platz mehr");
    assert_eq!(q.eintraege().len(), PLAN_MAX);
}

#[test]
fn vorpruefung_laesst_den_gueltigen_gast_durch() {
    assert_eq!(gast_plan().pruefe_eingang(), Ok(()));
}

#[test]
fn vorpruefung_findet_jeden_verstoss() {
    let mut p = gast_plan();
    p.schreibe(vmcs_feld::EIN_STEUER, 0x11ff);
    assert_eq!(p.pruefe_eingang(), Err(EingangsGrund::KeinIa32e));

    let mut p = gast_plan();
    p.schreibe(vmcs_feld::GAST_KR4, 0);
    assert_eq!(p.pruefe_eingang(), Err(EingangsGrund::GastK4OhneVmx));

    let mut p = gast_plan();
    p.schreibe(vmcs_feld::GAST_KR0, 0x8001_0010);
    assert_eq!(p.pruefe_eingang(), Err(EingangsGrund::GastK0Falsch));

    let mut p = gast_plan();
    p.schreibe(vmcs_feld::GAST_STATUS, 0);
    assert_eq!(p.pruefe_eingang(), Err(EingangsGrund::StatusBitFehlt));

    let mut p = gast_plan();
    p.schreibe(vmcs_feld::EPT_POINTER, 0x1_0000); // ohne Typ und Stufenzahl
    assert_eq!(p.pruefe_eingang(), Err(EingangsGrund::EptZeigerFalsch));

    // Ein Pflichtfeld gezielt weglassen: ohne WIRT_RIP bleibt der Plan ab.
    let mut q = Plan::neu();
    for (k, v) in gast_plan().eintraege().iter() {
        if *k != vmcs_feld::WIRT_RIP {
            q.schreibe(*k, *v);
        }
    }
    assert_eq!(
        q.pruefe_eingang(),
        Err(EingangsGrund::FeldFehlt("WIRT_ANWEISUNG"))
    );
}

#[test]
fn feldernamen_sind_der_spiegel() {
    assert_eq!(feld_name(0x0000_201a), "EPT_POINTER");
    assert_eq!(feld_name(0x0000_681e), "GAST_ANWEISUNG");
    assert_eq!(feld_name(0x0000_6c16), "WIRT_ANWEISUNG");
    assert_eq!(feld_name(0x0000_4402), "AUSE_GRUND");
    assert_eq!(feld_name(0xdead_beef), "?");
    // Keine Doppelung im Spiegel:
    for (i, a) in FELDER.iter().enumerate() {
        for b in &FELDER[i + 1..] {
            assert_ne!(a.kodierung, b.kodierung, "Doppeleintrag {}", a.name);
        }
    }
}
