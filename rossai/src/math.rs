//! Flussiges Werkzeug (M4-4) — no_std kennt keine libm-Funktionen.
//!
//! Der Vorwaertspad braucht Wurzel, Exponentialfunktion, naturalen
//! Logarithmus und Sinus/Cosinus. Alle vier entstehen aus Kern-
//! Operationen (Vergleich, Addieren, Multiplizieren, Rest) plus
//! Reihenentwicklung — wie beim JPEG-Cosinus seit M2: auf f64-Zwischen-
//! stufe genau genug fuer f32-Ergebnisse, mit festgelegter Schrittzahl,
//! damit das Ergebnis auf jeder Maschine bitgleich ausfaellt.
//!
//! Grenzfaelle sind benannt, nicht still: `wurzel` und `ln` antworten
//! auf krumme Eingaben mit `None`; `hoch_e` saeuft in die Randwerte ab
//! (Null oder Unendlich), wie es die Float-Sitte verlangt; `sin_cos`
//! liefert fuer Unendliches und Undenkliches zwei NaN — nie ein Panic.

/// Die Konstanten als f64 — die Rechenstufe der Reihen.
const PI: f64 = core::f64::consts::PI;
const HALBE_PI: f64 = core::f64::consts::FRAC_PI_2;
const ZWEI_PI: f64 = 2.0 * PI;
const LN2: f64 = core::f64::consts::LN_2;
const LOG2_E: f64 = core::f64::consts::LOG2_E;

/// e^x an der oberen Kante von f32 und an der unteren (Subnormale).
const EXP_OBEN: f32 = 88.72284;
const EXP_UNTEN: f32 = -103.97208;

/// Quadratwurzel. Negative Zahlen, NaN: `None`; Null und Unendlich
/// bleiben sie selbst. Auf normalem Weg: `x = m * 2^e` mit `m` in
/// `[1, 2)`, Newton-Reihe fuer `sqrt(m * 2^r)`, Skalierung bitweise.
pub fn wurzel(x: f32) -> Option<f32> {
    if x.is_nan() || x < 0.0 {
        return None;
    }
    if x == 0.0 || x.is_infinite() {
        return Some(x);
    }
    if x < f32::MIN_POSITIVE {
        // Subnormal: mit 2^44 ins normale Fahrwasser heben, dort
        // rechnen, mit sqrt(2^-44) = 2^-22 zurueckrudern.
        let groesser = wurzel(x * 17_592_186_044_416.0)?;
        return Some(groesser * 2.384_185_8e-7); // 2^-22, exakt darstellbar
    }
    let bits = x.to_bits();
    let e = ((bits >> 23) & 0xFF) as i32 - 127;
    let m = f32::from_bits((bits & 0x007F_FFFF) | 0x3F80_0000); // 1,mantisse
    let a = e.div_euclid(2);
    let r = e - 2 * a; // 0 oder 1
    let s = if r == 0 { m } else { m * 2.0 }; // s in [1, 4)
                                              // Newton: y_{n+1} = (y + s/y) / 2, Start 1.5 — fuer s in [1,4)
                                              // nach sechs Schritten unter 1e-11 relativ.
    let mut y = 1.5f32;
    for _ in 0..6 {
        y = 0.5 * (y + s / y);
    }
    // Ergebnis y * 2^a — bitweise im Exponenten, der Bereich [-75, 63]
    // haelt jede Wurzel einer endlichen positiven f32-Zahl normal.
    Some(f32::from_bits(y.to_bits().wrapping_add((a << 23) as u32)))
}

/// e^x. Fuer x jenseits von f32 rechnet die Funktion in die Rander:
/// oben Unendlich, unten Null — NaN bleibt NaN.
pub fn hoch_e(x: f32) -> f32 {
    if x.is_nan() {
        return f32::NAN;
    }
    e_tief(x as f64)
}

/// e^a von einer f64-Stufe aus — die innere Kante fuer `potenz`, damit
/// ein Logarithmus-Zwischenergebnis nicht erst durch f32 gequetscht
/// wird. Randwerte: ab 88.73 nach oben Unendlich, ab -104.0 auf Null.
fn e_tief(a: f64) -> f32 {
    if a >= EXP_OBEN as f64 {
        return f32::INFINITY;
    }
    if a <= EXP_UNTEN as f64 {
        return 0.0;
    }
    // a = k * ln2 + r mit kleinem r: die Reihenglieder konvergieren schnell.
    let k = (a * LOG2_E + if a >= 0.0 { 0.5 } else { -0.5 }) as i64;
    let r = a - (k as f64) * LN2;
    let mut glied = 1.0f64;
    let mut summe = 1.0f64;
    for n in 1..12 {
        glied *= r / n as f64;
        summe += glied;
    }
    // summe * 2^k — der Exponentenspielraum (k bis ~151) bleibt weit
    // innerhalb der f64-Normalen.
    let skaliert = f64::from_bits((summe.to_bits() as i64 + (k << 52)) as u64);
    skaliert as f32
}

/// Natuerlicher Logarithmus. Nur fuer strikt positives x definiert;
/// Null, Negative und NaN antworten `None`, Unendlich bleibt Unendlich.
pub fn ln(x: f32) -> Option<f32> {
    Some(ln_tief(x)? as f32)
}

/// ln von f64-Stufe aus — fuer `potenz` die genaue Innenlaeufe.
fn ln_tief(x: f32) -> Option<f64> {
    if x.is_nan() || x <= 0.0 {
        return None;
    }
    if x.is_infinite() {
        return Some(f64::INFINITY);
    }
    if x < f32::MIN_POSITIVE {
        // Subnormal: mit 2^24 heraufholen, ln(2^24) wieder abziehen.
        let groesser = ln_tief(x * 16_777_216.0)?;
        return Some(groesser - 24.0 * LN2);
    }
    let bits = x.to_bits();
    let e = ((bits >> 23) & 0xFF) as i64 - 127;
    let m = f64::from(f32::from_bits((bits & 0x007F_FFFF) | 0x3F80_0000));
    // ln(m) mit m in [1, 2): atanh-Reihe ueber t = (m-1)/(m+1), |t| < 1/3.
    let t = (m - 1.0) / (m + 1.0);
    let t2 = t * t;
    let mut glied = t;
    let mut summe = t;
    for n in 1..30 {
        glied *= t2;
        summe += glied / (2 * n + 1) as f64;
    }
    Some(e as f64 * LN2 + 2.0 * summe)
}

/// Sinus und Cosinus in einem Zug. Die Periode wird mit Kern-Rest auf
/// [-pi, pi) gefaltet, dann zaehlt der Quadrant; die Reihen laufen auf
/// f64, das Ergebnis ist f32. NaN und Unendlich ergeben (NaN, NaN).
pub fn sin_cos(x: f32) -> (f32, f32) {
    if x.is_nan() || x.is_infinite() {
        return (f32::NAN, f32::NAN);
    }
    let mut a = x as f64;
    // Vorfalten: |a| < pi, damit der Quadrant klein und genau bleibt.
    a %= ZWEI_PI;
    if a >= PI {
        a -= ZWEI_PI;
    } else if a < -PI {
        a += ZWEI_PI;
    }
    let q = (a / HALBE_PI + if a >= 0.0 { 0.5 } else { -0.5 }) as i64; // -2..=2
    let r = a - (q as f64) * HALBE_PI; // |r| <= pi/4
    let sin_r = sin_reihe(r);
    let cos_r = cos_reihe(r);
    let (s, c) = match ((q % 4) + 4) % 4 {
        0 => (sin_r, cos_r),
        1 => (cos_r, -sin_r),
        2 => (-sin_r, -cos_r),
        _ => (-cos_r, sin_r),
    };
    (s as f32, c as f32)
}

/// basis^zeiger fuer positive Basis — die RoPE-Stufenrechnung.
/// Ungeeignete Basis (null, negativ, NaN, endlich mit undenklichem
/// Zeiger) antwortet `None`; Basis 1 ist immer 1.
pub fn potenz(basis: f32, zeiger: f32) -> Option<f32> {
    if basis.is_nan() || zeiger.is_nan() || basis < 0.0 {
        return None;
    }
    if basis == 0.0 {
        return match zeiger {
            z if z > 0.0 => Some(0.0),
            0.0 => Some(1.0),
            _ => Some(f32::INFINITY),
        };
    }
    if zeiger == 0.0 {
        return Some(1.0);
    }
    // Auf f64-Stufe verkettet — so bleibt der Logarithmus-Zwischenwert
    // scharf und das Ergebnis naeher an der exakten Potenz.
    let produkt = ln_tief(basis)? * zeiger as f64;
    Some(e_tief(produkt))
}

/// sin(r) fuer |r| <= pi/4 — acht Glieder, Rest unter 1e-16.
fn sin_reihe(r: f64) -> f64 {
    let r2 = r * r;
    let mut glied = r;
    let mut summe = r;
    for k in 1..8 {
        glied *= -r2 / ((2 * k) as f64 * (2 * k + 1) as f64);
        summe += glied;
    }
    summe
}

/// cos(r) fuer |r| <= pi/4 — acht Glieder wie beim JPEG-Cosinus.
fn cos_reihe(r: f64) -> f64 {
    let r2 = r * r;
    let mut glied = 1.0;
    let mut summe = 1.0;
    for k in 1..8 {
        glied *= -r2 / ((2 * k - 1) as f64 * (2 * k) as f64);
        summe += glied;
    }
    summe
}
