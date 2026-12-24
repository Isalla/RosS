//! Goldproben (M6-1): Fähigkeiten-Deutung und Steuerungslehre.
//!
//! Die ersten Fixtures sind **synthetisch** — sie bauen die Lehre der
//! Capability-Hälften aus den im Sourcespiegel `vmx.h` genannten
//! Pflichtmengen nach (Pin `ALWAYSON_WITHOUT_TRUE_MSR 0x16`, Exit
//! `0x00036dff`, Entry `0x000011ff`). Seit dem Beweisboot M6-1a steht
//! dazu eine zweite Fixture mit **gemessenen** Werten (`kvm_sat`).
//!
//! Form aller Steuer-Fixtures: `erlaubt1 << 32 | pflicht1` — die untere
//! Hälfte trägt die Pflicht-Einsen direkt (Linux-Kommentar: „bit == 1 in
//! low word ==> must be one“), die obere zählt die erlaubten Einsen.

use rosshyp::steuerungen::{SteuerGrund, SteuerSaetze, SteuerZiel};
use rosshyp::{Faehigkeiten, FaehigkeitsGrund as Grund, MsrSatz};

/// Baue ein Capability-MSR aus Pflicht- und Erlaubnisseite.
fn paar(pflicht: u32, erlaubt: u32) -> u64 {
    ((erlaubt as u64) << 32) | pflicht as u64
}

/// Ein QEMU-treuer, aber gelegter MSR-Satz: Sperre + VMX-Beistift,
/// Basic mit Kennung 0x1A, Größe 4096, WB, echte Steuerungen; EPT-Kappe
/// mit Page-Walk 4, WB/UC, 2 MiB und 1 GiB.
fn satz() -> MsrSatz {
    MsrSatz {
        merkmale: 0b101,
        grund: 0x1A | (4096 << 32) | (6 << 50) | (1 << 55),
        // Pin: Pflicht 0x16 (Bits 1,2,4), Erlaubnis ergänzt Bit 6 (Preempt).
        echt_nadel: paar(0x0000_0016, 0x0000_0056),
        // Trieb: Pflicht 0x0401_e172, Erlaubnis zusätzlich HLT (Bit 7)
        // und der Zugriff auf die zweite Hand (Bit 31).
        echt_trieb: paar(0x0401_e172, 0x8601_e1f2),
        // Exit: Pflicht 0x0003_6dff, Erlaubnis zusätzlich Bits 9, 19, 21.
        echt_ause: paar(0x0003_6dff, 0x002b_6fff),
        // Entry: Pflicht 0x0000_11ff, Erlaubnis zusätzlich IA-32e (Bit 9).
        echt_ein: paar(0x0000_11ff, 0x0000_13ff),
        // Trieb zweite Hand: EPT (Bit 1) erlaubt, nichts erzwungen.
        trieb_zweitens: paar(0x0000_0000, 0x0000_0003),
        // EPT-Kappe: PWL4 (6), UC (8), WB (14), 2 MiB (16), 1 GiB (17).
        ept_vpid: (1 << 6) | (1 << 8) | (1 << 14) | (1 << 16) | (1 << 17),
        sonstiges: 0x07,
        kr0_fixed0: 0x11,
        kr0_fixed1: 0x8001_001F,
        kr4_fixed0: 0,
        kr4_fixed1: 0x0000_3020,
        ..MsrSatz::default()
    }
}

#[test]
fn deutet_den_ganzen_satz() {
    let f = Faehigkeiten::deute(&satz()).expect("Fixture muss VMX können");
    assert_eq!(f.vmcs_kennung, 0x1A);
    assert_eq!(f.vmcs_groesse, 4096);
    assert!(f.echte_steurungen && f.ept_geh4 && f.ept_2mib && f.ept_1gib);
    assert_eq!(f.speichertyp, 6);
    assert_eq!(f.preempt_takt, 7);
    assert_eq!(f.kr0_muss1, 0x11);
    assert_eq!(f.kr0_darf1, 0x8001_001F);
}

#[test]
fn weist_widersprueche_namentlich_ab() {
    // Basic Bit 31 gesetzt → kein VMX-Kopf.
    let mut m = satz();
    m.grund |= 1 << 31;
    assert_eq!(Faehigkeiten::deute(&m), Err(Grund::KopfBitGesetzt));
    // Größe Null → Lüge.
    let mut m = satz();
    m.grund &= !(0x1FFF << 32);
    assert_eq!(Faehigkeiten::deute(&m), Err(Grund::GroesseNull));
    // Sperre fehlt → Absage mit eigenem Grund.
    let mut m = satz();
    m.merkmale = 0b100;
    assert_eq!(Faehigkeiten::deute(&m), Err(Grund::NichtGesperrt));
    // Sperre da, VMX-Beistift fehlt.
    let mut m = satz();
    m.merkmale = 0b001;
    assert_eq!(Faehigkeiten::deute(&m), Err(Grund::KeinVmxBit));
    // EPT ohne Page-Walk 4 → Endstation.
    let mut m = satz();
    m.ept_vpid &= !(1 << 6);
    assert_eq!(Faehigkeiten::deute(&m), Err(Grund::EptFehlt));
    // EPT ohne WB → eigene Absage (UC allein trägt Ross nicht).
    let mut m = satz();
    m.ept_vpid &= !(1 << 14);
    assert_eq!(Faehigkeiten::deute(&m), Err(Grund::EptWbFehlt));
}

#[test]
fn cr_masken_pruefen_den_gastwert() {
    let f = Faehigkeiten::deute(&satz()).unwrap();
    // CR0: PE und ET sind Pflicht (fixed0 0x11), PG (Bit 31) erlaubt.
    assert!(f.kr0_erlaubt(0x8001_0011));
    assert!(f.kr0_erlaubt(0x11), "das kleinste Erlaubte");
    assert!(!f.kr0_erlaubt(0x8001_0010), "PE fehlt");
    assert!(!f.kr0_erlaubt(0x8001_0001), "ET fehlt");
    assert!(!f.kr0_erlaubt(0x0002_0011), "festes Bit 17 steht");
    // CR4: VMXE (Bit 13) ist erlaubt (fixed1 0x3020 trägt es), Pflicht fehlt.
    assert!(f.kr4_erlaubt(1 << 13));
    assert!(!f.kr4_erlaubt(1 << 14), "SMX (Bit 14) bleibt verboten");
}

#[test]
fn steuerungspflicht_und_erlaubnis() {
    // Die untere Hälfte trägt die Pflicht-Einsen: Zerlegung und Setzung.
    let ziel = SteuerZiel::zerlege(paar(0x0000_0016, 0x0000_0036));
    assert_eq!(ziel.pflicht1, 0x16);
    assert_eq!(ziel.darf1, 0x36);
    // Wunsch Null ⇒ nur die Pflicht.
    assert_eq!(ziel.setze(0), Ok(0x16));
    // Erlaubte Eins wird durchgereicht.
    assert_eq!(ziel.setze(1 << 5), Ok(0x36));
    // Verbotenes Eins wird mit den Bits genannt.
    assert_eq!(ziel.setze(1 << 8), Err(SteuerGrund::Verboten(1 << 8)));
}

#[test]
fn hardware_widerspruch_wird_benannt() {
    // Pflicht (Bit 8) und Verbot (obere Hälfte ohne Bit 8) zugleich:
    // diese Steuerung hat keine gültige Setzung — der Fehler nennt die
    // Bits, statt stillschweigend ein unzulässiges Wort zu liefern.
    let ziel = SteuerZiel::zerlege(paar(0x0100, 0x00FF));
    assert_eq!(ziel.setze(0), Err(SteuerGrund::Widerspruch(0x0100)));
}

/// Messwerte aus der Kernel-Sonde: verschachteltes VMX (KVM) auf einem
/// Intel i3-N305, bytegleich zum Beweisboot `.tmp/ross/m6/boot-m6c.log`
/// (Zeilen „VMX-Sonde (M6-1) Roh/Roh2“). Nicht gemessen — vom Kernel
/// nicht ausgegeben und hier gleichgültig — sind `sonstiges`,
/// `aufzaehlung` und die Ankerstufe (0x481..0x484).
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
fn echte_kvm_werte_deuten_und_setzen() {
    let m = kvm_sat();
    let f = Faehigkeiten::deute(&m).expect("Messwerte belegen: der KVM-Gast kann VMX");
    assert_eq!(f.vmcs_kennung, 0x11E5_7ED0);
    assert_eq!(f.vmcs_groesse, 4096);
    assert_eq!(f.speichertyp, 6);
    assert!(f.echte_steurungen && f.ept_geh4 && f.ept_2mib && f.ept_1gib && f.ept_wb);
    // CR0-Pflicht aus dem MSR; CR4 verlangt hier VMXE (Bit 13).
    assert!(f.kr0_erlaubt(0x8000_0021));
    assert!(f.kr4_erlaubt(1 << 13));
    assert!(!f.kr4_erlaubt(0), "CR4.VMXE steht in der Pflicht");
    // Die Setzung nach der Bit-31-Korrektur: nadel 0x56 trieb 0x840061F2
    // zweit 0x82 (EPT+UG) aus 0x2B6FFB ein 0x13FB. Die alte Erwartung
    // (trieb 0x060061F2, zweit 0x2) zementierte den Blindgänger: Bit 25
    // ist TSC-Offsetting, nicht die Sekundär-Freigabe. Seit M6-3b trägt
    // trieb zusätzlich Bit 24 (IO-Bitmap): die Erlaubnisseite des
    // gemessenen MSR 0x48E (0xFFF9_FFFE) erlaubt sie — der KVM-Gast
    // fängt jedes `in`/`out` des Gasts ab, der Käfig ist auch hier dicht.
    let s = SteuerSaetze::demo(&m).expect("der KVM-Gast traegt den Ross-Demo-Gast");
    assert_eq!(
        s,
        SteuerSaetze {
            nadel: 0x0000_0056,
            trieb: 0x8500_61F2,
            trieb_zweitens: 0x0000_0082,
            ause: 0x002B_6FFB,
            ein: 0x0000_13FB,
        }
    );
}

#[test]
fn demo_setzt_alle_funf_felder() {
    let s = SteuerSaetze::demo(&satz()).expect("Fixture erlaubt den Demo-Gast");
    assert_eq!(s.nadel, 0x56, "Preemption-Bit 6 ergänzt");
    assert_eq!(s.trieb, 0x8401_e1f2, "Sekundär an, HLT an");
    assert_eq!(s.trieb_zweitens, 2, "EPT an");
    assert_eq!(s.ause & 0x0028_0000, 0x0028_0000, "PAT/EFER laden");
    assert_eq!(s.ause & (1 << 9), 1 << 9, "64-Bit-Wirt");
    assert_eq!(s.ein & (1 << 9), 1 << 9, "IA-32e-Eingang");
    // Pflichten bleiben gesetzt:
    assert_eq!(s.nadel & 0x16, 0x16);
    assert_eq!(s.ause & 0x0003_6dff, 0x0003_6dff);
    assert_eq!(s.ein & 0x11ff, 0x11ff);
}

#[test]
fn demo_fallt_ehrlich_ohne_hlt_exit() {
    let mut m = satz();
    // HLT (Bit 7) aus der Erlaubnis nehmen — Pflicht trägt es nie.
    m.echt_trieb = paar(0x0401_e172, 0x8601_e172);
    let s = SteuerSaetze::demo(&m).expect("ohne HLT geht der Rest weiter");
    assert_eq!(s.trieb & (1 << 7), 0);
    assert_eq!(s.trieb & (1 << 31), 1 << 31);
}

#[test]
fn demo_nimmt_ug_wenn_der_wirt_es_erlaubt() {
    // Unbeschaenkter Gast ist Wunsch: wo die zweite Hand ihn traegt, wird
    // er gesetzt (Bit 1 EPT + Bit 7 UG) — wo nicht, bleibt der Gast ein
    // beschraenkter und traegt nur EPT.
    let mut m = satz();
    m.trieb_zweitens = paar(0x0000_0000, 0x0000_0082);
    let s = SteuerSaetze::demo(&m).expect("UG ist erlaubt");
    assert_eq!(s.trieb_zweitens, 0x82);
    let s = SteuerSaetze::demo(&satz()).expect("ohne UG erlaubt");
    assert_eq!(s.trieb_zweitens, 0x2, "EPT bleibt, UG faellt weg");
}

#[test]
fn demo_verweigert_sich_gegen_ept_verbot() {
    let mut m = satz();
    m.trieb_zweitens = paar(0, 0); // kein EPT erlaubt, nichts erzwungen
    assert!(matches!(
        SteuerSaetze::demo(&m),
        Err(SteuerGrund::Verboten(b)) if b & 2 != 0
    ));
}

#[test]
fn formwahl_zwischen_anker_und_echt() {
    // Bit 55 aus → die alten Anker-MSRs (0x481..0x484) zählen.
    let mut m = satz();
    m.grund &= !(1 << 55);
    m.anker_nadel = m.echt_nadel;
    m.anker_trieb = m.echt_trieb;
    m.anker_ause = m.echt_ause;
    m.anker_ein = m.echt_ein;
    m.echt_nadel = 0;
    m.echt_trieb = 0;
    m.echt_ause = 0;
    m.echt_ein = 0;
    let s = SteuerSaetze::demo(&m).expect("Ankerform trägt den Gast auch");
    assert_eq!(s.nadel, 0x56);
    assert_eq!(s.ein & (1 << 9), 1 << 9);
    // Umgekehrt: mit Bit 55 zählt die Ankerstufe nicht, auch leer nicht.
    let s = SteuerSaetze::demo(&satz()).expect("echte Form ist gefüllt");
    assert_eq!(s.nadel, 0x56);
    assert!(m.grund & (1 << 55) == 0, "Fixture hat Bit 55 aus");
}
