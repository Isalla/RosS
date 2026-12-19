//! Goldproben (M6-1): Fähigkeiten-Deutung und Steuerungslehre.
//!
//! Die Fixtures sind **synthetisch** — sie bauen die Lehre der Capability-
//! Hälften aus den im Sourcespiegel `vmx.h` genannten Pflichtmengen nach
//! (Pin `ALWAYSON_WITHOUT_TRUE_MSR 0x16`, Exit `0x00036dff`, Entry
//! `0x000011ff`). Echte MSR-Werte aus dem Beweisboot (M6-1a) werden als
//! zweite Fixture-Zeile ergänzt, sobald der Dump läuft.
//!
//! Form aller Steuer-Fixtures: `erlaubt1 << 32 | !pflicht1` — die untere
//! Hälfte trägt 1, wo ein Bit nullbar ist; die obere zählt die erlaubten
//! Einsen.

use rosshyp::steuerungen::{SteuerGrund, SteuerSaetze, SteuerZiel};
use rosshyp::{Faehigkeiten, FaehigkeitsGrund as Grund, MsrSatz};

/// Baue ein Capability-MSR aus Pflicht- und Erlaubnisseite.
fn paar(pflicht: u32, erlaubt: u32) -> u64 {
    ((erlaubt as u64) << 32) | (!(pflicht) as u64)
}

/// Ein QEMU-treuer, aber gelegter MSR-Satz: Sperre + VMX-Beistift,
/// Basic mit Kennung 0x1A, Größe 4096, WB, echte Steuerungen; EPT-Kappe
/// mit Page-Walk 4, WB/UC, 2 MiB und 1 GiB.
fn satz() -> MsrSatz {
    MsrSatz {
        merkmale: 0b101,
        grund: 0x1A | (4096 << 32) | (6 << 50) | (1 << 55),
        // Pin: Pflicht 0x16 (Bits 1,2,4), Erlaubnis ergänzt Bit 5 (Preempt).
        echt_nadel: paar(0x0000_0016, 0x0000_0036),
        // Trieb: Pflicht 0x0401_e172, Erlaubnis zusätzlich HLT (Bit 7).
        echt_trieb: paar(0x0401_e172, 0x0401_e1f2),
        // Exit: Pflicht 0x0003_6dff, Erlaubnis zusätzlich Bits 9, 19, 21.
        echt_ause: paar(0x0003_6dff, 0x002b_6fff),
        // Entry: Pflicht 0x0000_11ff, Erlaubnis zusätzlich IA-32e (Bit 9).
        echt_ein: paar(0x0000_11ff, 0x0000_13ff),
        // Trieb zweite Hand: EPT (Bit 0) erlaubt, nichts erzwungen.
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
    // Niederste Hälfte Null heißt Pflicht: Zerlegung und Setzung.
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
fn demo_setzt_alle_funf_felder() {
    let s = SteuerSaetze::demo(&satz()).expect("Fixture erlaubt den Demo-Gast");
    assert_eq!(s.nadel, 0x36, "Preemption-Bit 5 ergänzt");
    assert_eq!(s.trieb, 0x0401_e1f2, "Sekundär an, HLT an");
    assert_eq!(s.trieb_zweitens, 1, "EPT an");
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
    m.echt_trieb = paar(0x0401_e172, 0x0401_e172);
    let s = SteuerSaetze::demo(&m).expect("ohne HLT geht der Rest weiter");
    assert_eq!(s.trieb & (1 << 7), 0);
    assert_eq!(s.trieb & (1 << 26), 1 << 26);
}

#[test]
fn demo_verweigert_sich_gegen_ept_verbot() {
    let mut m = satz();
    m.trieb_zweitens = paar(0, 0); // kein EPT erlaubt, nichts erzwungen
    assert!(matches!(
        SteuerSaetze::demo(&m),
        Err(SteuerGrund::Verboten(b)) if b & 1 != 0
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
    assert_eq!(s.nadel, 0x36);
    assert_eq!(s.ein & (1 << 9), 1 << 9);
    // Umgekehrt: mit Bit 55 zählt die Ankerstufe nicht, auch leer nicht.
    let s = SteuerSaetze::demo(&satz()).expect("echte Form ist gefüllt");
    assert_eq!(s.nadel, 0x36);
    assert!(m.grund & (1 << 55) == 0, "Fixture hat Bit 55 aus");
}
