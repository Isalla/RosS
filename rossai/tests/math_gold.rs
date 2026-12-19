//! Goldproben des fluessigen Werkzeugs (M4-4): eigene Reihen gegen die
//! Host-Referenz (std) — auf dem Pruefstand darf verglichen werden, im
//! Gerat rechnet Ross selbst. Zusaetzlich Handstufen und Randfaelle.

use rossai::math::{hoch_e, ln, potenz, sin_cos, wurzel};

/// Abstand zweier Floats in ulp — die wuerdige Toleranz.
fn ulp_abstand(a: f32, b: f32) -> u32 {
    if a == b {
        return 0;
    }
    // Vorzeichen-Betrags-Muster in eine monotone Zahl ordnen.
    let ord = |x: f32| -> i64 {
        let b = x.to_bits() as i32;
        if b >= 0 {
            b as i64
        } else {
            -2_147_483_648 - i64::from(b)
        }
    };
    (ord(a) - ord(b)).unsigned_abs() as u32
}

// ------------------------------------------------------------------ wurzel

#[test]
fn wurzel_handstufen_und_randfaelle() {
    assert_eq!(wurzel(0.0), Some(0.0));
    assert_eq!(wurzel(4.0), Some(2.0));
    assert_eq!(wurzel(0.25), Some(0.5));
    assert_eq!(wurzel(-1.0), None, "negative Wurzel ist benannt");
    assert_eq!(wurzel(f32::NAN), None);
    assert_eq!(wurzel(f32::INFINITY), Some(f32::INFINITY));
    // Kleinste normale Stufe: sqrt(2^-126) = 2^-63.
    assert_eq!(wurzel(f32::MIN_POSITIVE), Some(1.084_202_2e-19)); // 2^-63
                                                                  // Groesste endliche Stufe: sqrt(MAX) ~ 1.8446744e19, endlich und knapp.
    let spitze = wurzel(f32::MAX).expect("Wurzel von MAX");
    assert!(spitze > 1.844_670_2e19 && spitze < 1.844_675_6e19);
    // Zweierpotenzen treffen exakt: sqrt(2^-50) = 2^-25.
    assert_eq!(wurzel(8.881_784e-16f32), Some(2.980_232_2e-8));
    // Subnormale Winzlinge: endlicher Wert, kein Panic, keine Null.
    let winzig = wurzel(f32::from_bits(1)).expect("Winzling ohne Panic");
    assert!(winzig.is_finite() && winzig > 0.0);
}

#[test]
fn wurzel_entspricht_der_host_referenz() {
    let mut fehler = 0u32;
    for i in 1..4096u32 {
        let x = i as f32 / 64.0;
        let eigen = wurzel(x).expect("positive Eingabe");
        fehler = fehler.max(ulp_abstand(eigen, x.sqrt()));
    }
    assert!(fehler <= 1, "hochstens ein ulp daneben, gefunden {fehler}");
    // Ueber die Exponenten hinweg: 10^-38 bis 10^38.
    for z in -38..38i32 {
        for grund in [1.7f32, 3.1, 9.9] {
            let x = grund * 10f32.powi(z - z / 2 * 2) * 10f32.powi(z / 2 * 2);
            let eigen = wurzel(x).expect("positiv");
            let fremd = x.sqrt();
            let d = ulp_abstand(eigen, fremd);
            assert!(d <= 1, "bei {x}: {eigen} vs {fremd} ({d} ulp)");
        }
    }
}

// ------------------------------------------------------------------ hoch_e

#[test]
fn exponierende_handstufen() {
    assert_eq!(hoch_e(0.0), 1.0);
    assert!(ulp_abstand(hoch_e(1.0), std::f32::consts::E) <= 1);
    assert!(ulp_abstand(hoch_e(-1.0), 1.0 / std::f32::consts::E) <= 1);
    assert_eq!(hoch_e(f32::INFINITY), f32::INFINITY);
    assert_eq!(hoch_e(f32::NEG_INFINITY), 0.0);
    assert!(hoch_e(200.0).is_infinite());
    assert_eq!(hoch_e(-300.0), 0.0, "untergeglichen ist Null, nicht Panic");
    assert!(hoch_e(f32::NAN).is_nan());
    // Ganze Stufen von Hand: e^2 ~ 7.389056.
    let zwoelf = hoch_e(2.0);
    assert!((zwoelf - 7.389_056).abs() < 1e-5, "e^2 = {zwoelf}");
}

#[test]
fn hoch_e_entspricht_der_host_referenz() {
    let mut fehler = 0u32;
    for i in -1000..900i32 {
        let x = i as f32 * 0.1;
        let eigen = hoch_e(x);
        let fremd = x.exp();
        fehler = fehler.max(ulp_abstand(eigen, fremd));
    }
    assert!(fehler <= 2, "hochstens zwei ulp, gefunden {fehler}");
}

// ---------------------------------------------------------------------- ln

#[test]
fn logarithmus_handstufen_und_fehler() {
    assert_eq!(ln(1.0), Some(0.0));
    assert!(ulp_abstand(ln(std::f32::consts::E).expect("ln e"), 1.0) <= 1);
    let zweier = ln(2.0).expect("ln 2");
    assert!((zweier - std::f64::consts::LN_2 as f32).abs() < 1e-7);
    assert_eq!(ln(0.0), None, "kein Logarithmus der Null");
    assert_eq!(ln(-1.0), None);
    assert_eq!(ln(f32::NAN), None);
    assert_eq!(ln(f32::INFINITY), Some(f32::INFINITY));
    // Subnormaler Winzling: ln(2^-149) = -149 ln 2, ueber den Hebe-Weg.
    let tief = ln(f32::from_bits(1)).expect("Subnormaler Logarithmus");
    assert!((tief + 103.279_56).abs() < 1e-3, "ln(2^-149) = {tief}");
}

#[test]
fn logarithmus_entspricht_der_host_referenz() {
    let mut fehler = 0u32;
    for i in 1..20_000i32 {
        let x = i as f32 * 0.013;
        let eigen = ln(x).expect("positiv");
        fehler = fehler.max(ulp_abstand(eigen, x.ln()));
    }
    // Die weiten Spannen (Exponenten-Rand).
    for z in -44..126i32 {
        for grund in [1.3f32, 5.9] {
            let x = grund * 2f32.powi(z);
            let eigen = ln(x).expect("positiv");
            let fremd = x.ln();
            let d = ulp_abstand(eigen, fremd);
            assert!(d <= 2, "bei {x}: {eigen} vs {fremd} ({d} ulp)");
        }
    }
    assert!(fehler <= 2, "hochstens zwei ulp, gefunden {fehler}");
}

// ---------------------------------------------------------------- sin_cos

#[test]
fn kreis_handstufen() {
    let (s, c) = sin_cos(0.0);
    assert_eq!((s, c), (0.0, 1.0));
    let (s, c) = sin_cos(std::f32::consts::FRAC_PI_2);
    assert!(
        s > 0.999_99 && c.abs() < 1e-6,
        "sin(pi/2)=1, cos ~ 0: {s},{c}"
    );
    let (s, c) = sin_cos(std::f32::consts::PI);
    assert!(s.abs() < 1e-6 && c < -0.999_99);
    let (s, c) = sin_cos(-std::f32::consts::FRAC_PI_2);
    assert!(s < -0.999_99 && c.abs() < 1e-6);
    assert!(sin_cos(f32::NAN).0.is_nan());
    assert!(sin_cos(f32::INFINITY).0.is_nan());
}

#[test]
fn kreis_entspricht_der_host_referenz() {
    let mut fehler = 0u32;
    for i in -3_000..3_000i32 {
        let x = i as f32 * 0.021;
        let (s, c) = sin_cos(x);
        fehler = fehler.max(ulp_abstand(s, x.sin()));
        fehler = fehler.max(ulp_abstand(c, x.cos()));
    }
    assert!(fehler <= 2, "hochstens zwei ulp, gefunden {fehler}");
    // Weite Ausleger: viele Perioden — das Vorfalten traegt bis in die
    // Groessenordnung, in der RoPE je Positionellen braucht (4096).
    for x in [1_000.0f32, 4_096.0] {
        let (s, c) = sin_cos(x);
        assert!(ulp_abstand(s, x.sin()) <= 2, "sin({x})");
        assert!(ulp_abstand(c, x.cos()) <= 2, "cos({x})");
    }
    // Jenseits davon bleibt es brauchbar (Restfehler ~ q * eps der
    // Kreis-Konstanten): Groessenordnungen bis 1e9 pruefen.
    for x in [65_536.0f32, 1e6, 1e9] {
        let (s, c) = sin_cos(x);
        assert!(
            ulp_abstand(s, x.sin()) <= 8,
            "sin({x}) = {s} vs {}",
            x.sin()
        );
        assert!(
            ulp_abstand(c, x.cos()) <= 8,
            "cos({x}) = {c} vs {}",
            x.cos()
        );
    }
}

// ------------------------------------------------------------------ potenz

#[test]
fn potenzen_der_rope_stufen() {
    // Die RoPE-Rechnung: theta^(-2j/d) fuer theta=500000, d=64.
    let theta = 500_000.0f32;
    for j in 0..32u32 {
        let zeiger = -2.0 * j as f32 / 64.0;
        let eigen = potenz(theta, zeiger).expect("positive Basis");
        let fremd = theta.powf(zeiger);
        assert!(ulp_abstand(eigen, fremd) <= 6, "j={j}");
    }
    assert_eq!(potenz(1.0, 123.4), Some(1.0));
    assert_eq!(potenz(0.0, 2.0), Some(0.0));
    assert_eq!(potenz(0.0, 0.0), Some(1.0));
    assert_eq!(potenz(0.0, -1.0), Some(f32::INFINITY));
    assert_eq!(potenz(-2.0, 3.0), None, "negative Basis ist benannt");
    assert_eq!(potenz(f32::NAN, 1.0), None);
    assert_eq!(potenz(2.0, 0.0), Some(1.0));
    assert_eq!(potenz(2.0, 10.0), Some(1024.0));
}
