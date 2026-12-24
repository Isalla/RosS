//! Goldproben (M6-1): Füllplan, Kopfwort und die Vorprüfung des
//! VM-Eintrags.

use rosshyp::vmcs::{
    feld_name, fuellplan, kopf_wort, vmcs_feld, Betrieb, EingangsGrund, Plan, PLAN_MAX,
};
use rosshyp::{Ept, Faehigkeiten, MsrSatz, SteuerSaetze, FELDER};

/// Ein vollständiger, gültiger Ross-Demo-Gast-Plan.
fn gast_plan() -> Plan {
    let mut p = Plan::neu();
    p.schreibe(vmcs_feld::VPID, 1);
    p.schreibe(vmcs_feld::NADEL_STEUER, 0x36);
    p.schreibe(vmcs_feld::TRIEB_STEUER, 0x8401_e172); // Bit 31 = zweite Hand an
    p.schreibe(vmcs_feld::TRIEB_ZWEIT, 0x82); // EPT (Bit 1) + UG (Bit 7)
    p.schreibe(vmcs_feld::AUSE_STEUER, 0x002b_6dff);
    p.schreibe(vmcs_feld::EIN_STEUER, 0x13ff);
    p.schreibe(vmcs_feld::EPT_POINTER, Ept::zeiger(0x1_0000));
    p.schreibe(vmcs_feld::GAST_PAT, 0x0007_0406_0007_0406);
    p.schreibe(vmcs_feld::GAST_EFER, 0x0D00); // SCE|LME|NX
    p.schreibe(vmcs_feld::WIRT_PAT, 0x0007_0406_0007_0406);
    p.schreibe(vmcs_feld::WIRT_EFER, 0x0D00);
    p.schreibe(vmcs_feld::GAST_KR0, 0x8001_0011);
    p.schreibe(vmcs_feld::GAST_KR3, 0x2000);
    p.schreibe(vmcs_feld::GAST_KR4, (1 << 13) | (1 << 5)); // VMXE + PAE (Bit 5)
    p.schreibe(vmcs_feld::GAST_RFLAGS, 0x2);
    p.schreibe(vmcs_feld::GAST_ANWEISUNG, 0x10_0000);
    p.schreibe(vmcs_feld::GAST_STACK, 0x20_0000);
    p.schreibe(vmcs_feld::GAST_CS, 0x08);
    p.schreibe(vmcs_feld::GAST_SS, 0x10);
    p.schreibe(vmcs_feld::GAST_TR, 0x28);
    p.schreibe(vmcs_feld::GAST_TR_AR, 0x8B); // Present, Typ 0xB — KVMs tr_valid
    p.schreibe(vmcs_feld::WIRT_KR0, 0x8001_0011);
    p.schreibe(vmcs_feld::WIRT_KR3, 0x3000);
    p.schreibe(vmcs_feld::WIRT_KR4, (1 << 13) | 0x20);
    p.schreibe(vmcs_feld::WIRT_STACK, 0x9_0000);
    p.schreibe(vmcs_feld::WIRT_RIP, 0x9_1234);
    // Der Wirt-TR (0x0C0C — ein Wirt-LDTR gibt es nicht) darf nicht 0
    // sein: `nested_vmx_check_host_state` verwirft Selektor 0.
    p.schreibe(vmcs_feld::WIRT_TR, 0x38);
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
    // M6-5: die verworfene Schreibung meldet sich in der Vorpruefung.
    assert_eq!(q.pruefe_eingang(), Err(EingangsGrund::PlanZuGross));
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

    // VMXE allein genügt nicht — der IA-32e-Modus verlangt PAE (Bit 5).
    let mut p = gast_plan();
    p.schreibe(vmcs_feld::GAST_KR4, 1 << 13);
    assert_eq!(p.pruefe_eingang(), Err(EingangsGrund::GastK4OhnePae));

    let mut p = gast_plan();
    p.schreibe(vmcs_feld::GAST_KR0, 0x8001_0010);
    assert_eq!(p.pruefe_eingang(), Err(EingangsGrund::GastK0Falsch));

    let mut p = gast_plan();
    p.schreibe(vmcs_feld::GAST_RFLAGS, 0);
    assert_eq!(p.pruefe_eingang(), Err(EingangsGrund::StatusBitFehlt));

    // Der Gast-TR darf nicht unbenutzbar sein — KVMs `tr_valid`
    // verwirft ihn sonst und synthetisiert den Einlassfehler 33.
    let mut p = gast_plan();
    p.schreibe(vmcs_feld::GAST_TR_AR, 0x1_0000);
    assert_eq!(p.pruefe_eingang(), Err(EingangsGrund::GastTrKeinTss));

    // Dasselbe gilt wirtsseitig — verworfene Selektoren bleiben in
    // KVMs `nested_vmx_check_host_state` an der Einlassprüfung hängen
    // (Fehler 8); die Kodierungsgeschichte steht in docs/22, Regel 4.
    let mut p = gast_plan();
    p.schreibe(vmcs_feld::WIRT_TR, 0);
    assert_eq!(p.pruefe_eingang(), Err(EingangsGrund::WirtTrFehlend));
    let mut p = gast_plan();
    p.schreibe(vmcs_feld::WIRT_TR, 0x3B); // RPL 3 — auch verworfen
    assert_eq!(p.pruefe_eingang(), Err(EingangsGrund::WirtTrFehlend));

    let mut p = gast_plan();
    p.schreibe(vmcs_feld::EPT_POINTER, 0x1_0000); // ohne Typ und Stufenzahl
    assert_eq!(p.pruefe_eingang(), Err(EingangsGrund::EptZeigerFalsch));

    // Die zweite Hand ohne Bit 31 der ersten ist ein Blindgaenger — genau
    // die Lehre aus M6-1b(3): der Wirt liest EPT/UG nicht und der Einlass
    // endet als „ungueltiger Gastzustand" (Grund 33, Folge 0).
    let mut p = gast_plan();
    p.schreibe(vmcs_feld::TRIEB_STEUER, 0x0401_e172);
    assert_eq!(p.pruefe_eingang(), Err(EingangsGrund::ZweitOhneAktivierung));
    // Ohne Bits in der zweiten Hand darf Bit 31 fehlen.
    let mut p = gast_plan();
    p.schreibe(vmcs_feld::TRIEB_STEUER, 0x0401_e172);
    p.schreibe(vmcs_feld::TRIEB_ZWEIT, 0);
    assert_eq!(p.pruefe_eingang(), Ok(()));

    // Die Tafelschranke 0xFFFF ist in IA-32e reserviert — der Prozessor
    // verwirft den Einlass ohne jede Wirtspruefung (die Lehre aus dem
    // vierten Blindgaenger von M6-1b(3)).
    let mut p = gast_plan();
    p.schreibe(vmcs_feld::GAST_IDTR_LIMIT, 0xFFFF);
    assert_eq!(
        p.pruefe_eingang(),
        Err(EingangsGrund::TafelSchrankeReserviert)
    );
    let mut p = gast_plan();
    p.schreibe(vmcs_feld::GAST_GDTR_LIMIT, 0xFFFF);
    assert_eq!(
        p.pruefe_eingang(),
        Err(EingangsGrund::TafelSchrankeReserviert)
    );
    // Gast-TSS mit Schranke 0xFFFFFFFF: Messung M6-1b(3) — die Hardware
    // verwirft den Einlass still; die Vorpruefung muss den Plan vorher ab.
    let mut p = gast_plan();
    p.schreibe(vmcs_feld::GAST_TR_LIMIT, 0xFFFF_FFFF);
    assert_eq!(p.pruefe_eingang(), Err(EingangsGrund::TrGrenzeReserviert));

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
    assert_eq!(feld_name(0x0000_2804), "GAST_PAT");
    // Die 16-Bit-Wirt-Endungen: der Bereich endet beim TR 0x0C0C —
    // 0x0C0E ist reserviert (ein Wirt-LDTR existiert nicht, der sitzt
    // nur im Gast-Bereich bei 0x080C).
    assert_eq!(feld_name(0x0000_0c0c), "WIRT_TR");
    assert_eq!(feld_name(0x0000_0c0e), "?");
    // Keine Doppelung im Spiegel:
    for (i, a) in FELDER.iter().enumerate() {
        for b in &FELDER[i + 1..] {
            assert_ne!(a.kodierung, b.kodierung, "Doppeleintrag {}", a.name);
        }
    }
}

/// Die Messwerte des KVM-Beweisboots (`.tmp/ross/m6/boot-m6c.log`) —
/// dieselbe Fixture wie in `faehigkeiten_gold.rs`.
fn kvm_sat() -> MsrSatz {
    MsrSatz {
        merkmale: 0x0000_0000_0010_0005,
        grund: 0x00D8_1000_11E5_7ED0,
        echt_nadel: 0x0000_00FF_0000_0016,
        echt_trieb: 0xFFF9_FFFE_0400_6172,
        echt_ause: 0x007F_FFFF_0003_6DFB,
        echt_ein: 0x0000_F3FF_0000_11FB,
        trieb_zweitens: 0x0613_7BFF_0000_0000,
        ept_vpid: 0x0000_0F01_0633_4041,
        kr0_fixed0: 0x8000_0021,
        kr0_fixed1: 0xFFFF_FFFF,
        kr4_fixed0: 0x0000_2000,
        kr4_fixed1: 0x0077_2FFF,
        ..MsrSatz::default()
    }
}

#[test]
fn fuellplan_aus_den_kvm_messwerten_besteht_die_vorpruefung() {
    let m = kvm_sat();
    let f = Faehigkeiten::deute(&m).expect("der KVM-Gast kann VMX");
    let saetze = SteuerSaetze::demo(&m).expect("Ross-Setzung gültig");
    let b = Betrieb {
        saetze,
        eptp: Ept::zeiger(0x9_0000),
        io_bitmapa: 0x9_2000,
        gast_kr3: 0x9_1000,
        gast_rip: 0x8_0000,
        gast_stack_spitze: 0x8_1000,
        gast_pat: 0x0007_0406_0007_0406,
        ausnahme_bild: 0,
        wirt_kr0: 0x8001_0033,
        wirt_kr3: 0x111_0000,
        wirt_kr4: 0x2668,
        wirt_pat: 0x0007_0406_0007_0406,
        wirt_efer: 0x0D01,
        wirt_cs: 0x08,
        wirt_ss: 0x10,
        wirt_ds: 0x10,
        wirt_es: 0x10,
        wirt_fs: 0x10,
        wirt_gs: 0x10,
        wirt_tr: 0x28,
        wirt_fs_basis: 0,
        wirt_gs_basis: 0,
        wirt_gdtr_basis: 0x1122_3344_0000_0000,
        wirt_idtr_basis: 0x5566_7788_0000_0000,
        wirt_rip: 0x4_5678,
        wirt_stack_spitze: 0x9_2000,
        preemption_wert: 0x00FF_FFFF,
    };
    let p = fuellplan(&b, &f).expect("der Füllplan steht");
    // Steuerungen = genau die gemessene Ross-Setzung.
    assert_eq!(p.wert(vmcs_feld::NADEL_STEUER), Some(0x56));
    assert_eq!(p.wert(vmcs_feld::TRIEB_STEUER), Some(0x8500_61F2));
    assert_eq!(p.wert(vmcs_feld::TRIEB_ZWEIT), Some(0x82));
    assert_eq!(p.wert(vmcs_feld::AUSE_STEUER), Some(0x2B_6FFB));
    assert_eq!(p.wert(vmcs_feld::EIN_STEUER), Some(0x13FB));
    // CRs aus der Rastung: VMXE (Rastung) und PAE + OSFXSR (Wunsch).
    assert_eq!(p.wert(vmcs_feld::GAST_KR0), Some(0x8001_0031));
    assert_eq!(p.wert(vmcs_feld::GAST_KR4), Some(0x2220));
    // Link-Zeiger auf -1 (kein Schatten-VMCS), EFER auf LME|LMA.
    assert_eq!(p.wert(vmcs_feld::VMCS_LINK), Some(u64::MAX));
    assert_eq!(p.wert(vmcs_feld::GAST_EFER), Some(0x500));
    // Die Wirt-Tabellenbasen wandern unveraendert hinein (SDM 22.2.4).
    assert_eq!(
        p.wert(vmcs_feld::WIRT_GDTR_BASIS),
        Some(0x1122_3344_0000_0000)
    );
    assert_eq!(
        p.wert(vmcs_feld::WIRT_IDTR_BASIS),
        Some(0x5566_7788_0000_0000)
    );
    // Eintrittspunkt und Rücksprung.
    assert_eq!(p.wert(vmcs_feld::GAST_ANWEISUNG), Some(0x8_0000));
    assert_eq!(p.wert(vmcs_feld::WIRT_RIP), Some(0x4_5678));
    // Der Gast-TR ist ein echter TSS (KVMs tr_valid), nicht unbenutzbar.
    assert_eq!(p.wert(vmcs_feld::GAST_TR), Some(0x28));
    assert_eq!(p.wert(vmcs_feld::GAST_TR_AR), Some(0x8B));
    // Der Gast ist ein Vollbild: 103 Schlitze (die zwei IO-Bitmap-Zeiger
    // seit M6-3 mitgezählt), und die Vorprüfung nickt.
    assert!(p.eintraege().len() <= PLAN_MAX, "Plan passt");
    assert_eq!(p.eintraege().len(), 103);
    assert_eq!(p.pruefe_eingang(), Ok(()));
}
