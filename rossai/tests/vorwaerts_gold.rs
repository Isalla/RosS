//! Goldproben des Vorwaertspfads (M4-4): ein seediertes Mini-GGUF,
//! von Hand gebaut, und die Logits, die Ross daraus liest.
//!
//! Drei Buergen stehen fuer den Pfad:
//! 1. Bitpinnen — die Logit-Bitmuster eines festgelegten Laufs sind
//!    literal festgehalten; jede Aenderung am Zahlweg faellt auf.
//! 2. Eine unabhaengige Referenz im selben Test rechnet denselben Pfad
//!    in f64 mit der Host-Bibliothek (std) — Struktur und Reihenfolge
//!    muessen stimmen, die Toleranz traegt nur die f32-Weite.
//! 3. Handstufen — das Nullgewichte-Modell laesst sich auf dem Blatt
//!    nachrechnen: jeder Logit ist 1 / sqrt(1 + epsilon).
//!
//! Dazu jeder Fehlerpfad: fremde Bauart, fehlendes Mass, widerspruechliche
//! Massen, fehlendes/verkruppeltes/abgeschnittenes Tensor, gesperrtes
//! Blockformat, Token ueber dem Wortschatz, voller und fremder Schlauch.
//! Und die Gleichheit: Q4_0-Gewichte ergeben bitgenau dieselben Logits
//! wie dieselbe Reihe in F32-Weite.

use rossai::gguf::{lesen, Typ};
use rossai::vorwaerts::{Mass, Modell, ModellFehler, Schlauch};

// --------------------------------------------------------- Determinismus
/// Deterministischer Streuer: jede Zahl exakt in f32 darstellbar,
/// damit Bau und Referenz auf dieselbe Folge kommen.
struct Zerleger {
    zustand: u32,
}

impl Zerleger {
    fn neu(saat: u32) -> Self {
        Zerleger { zustand: saat }
    }
    fn zahl(&mut self) -> f32 {
        self.zustand = self
            .zustand
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        (self.zustand >> 8) as f32 / 16_777_216.0 - 1.0
    }
}

const SAAT: u32 = 20_261_219;

fn fuellen(z: &mut Zerleger, n: usize) -> Vec<f32> {
    (0..n).map(|_| z.zahl()).collect()
}

// --------------------------------------------------------- GGUF-Bau (v3)
#[derive(Clone)]
enum Met {
    U32(u32),
    F32(f32),
    Text(String),
    Tokenliste(Vec<String>),
}

#[derive(Clone)]
struct BTensor {
    name: String,
    form: Vec<u64>,
    typ_kennung: u32,
    daten: Vec<u8>,
}

fn zeichen(p: &mut Vec<u8>, s: &str) {
    p.extend_from_slice(&(s.len() as u64).to_le_bytes());
    p.extend_from_slice(s.as_bytes());
}

fn u32lei(p: &mut Vec<u8>, n: u32) {
    p.extend_from_slice(&n.to_le_bytes());
}

fn u64lei(p: &mut Vec<u8>, n: u64) {
    p.extend_from_slice(&n.to_le_bytes());
}

fn schreibe_met(p: &mut Vec<u8>, schluessel: &str, met: &Met) {
    zeichen(p, schluessel);
    match met {
        Met::U32(v) => {
            u64lei(p, 4);
            u32lei(p, *v);
        }
        Met::F32(v) => {
            u64lei(p, 6);
            p.extend_from_slice(&v.to_le_bytes());
        }
        Met::Text(t) => {
            u64lei(p, 8);
            zeichen(p, t);
        }
        Met::Tokenliste(l) => {
            u64lei(p, 9);
            u64lei(p, 8);
            u64lei(p, l.len() as u64);
            for s in l {
                zeichen(p, s);
            }
        }
    }
}

/// Ein GGUF-Bild Fassung 3: Kopf, Tensor-Tafel, Polster auf 32, Daten.
/// Die Tensor-Abstaende folgen der llama-Sitte: je Tensor auf 32
/// gerundet, vom Anfang des Datenblocks aus gerechnet.
fn bauen(meta: &[(String, Met)], tensoren: &[BTensor]) -> Vec<u8> {
    let mut p: Vec<u8> = Vec::new();
    p.extend_from_slice(b"GGUF");
    u32lei(&mut p, 3);
    u64lei(&mut p, tensoren.len() as u64);
    u64lei(&mut p, meta.len() as u64);
    for (k, m) in meta {
        schreibe_met(&mut p, k, m);
    }
    let mut abstaende = Vec::new();
    let mut schwanz = 0u64;
    for t in tensoren {
        schwanz = (schwanz + 31) & !31;
        abstaende.push(schwanz);
        schwanz += t.daten.len() as u64;
    }
    for (t, &ab) in tensoren.iter().zip(&abstaende) {
        zeichen(&mut p, &t.name);
        u32lei(&mut p, t.form.len() as u32);
        for achse in &t.form {
            u64lei(&mut p, *achse);
        }
        u32lei(&mut p, t.typ_kennung);
        u64lei(&mut p, ab);
    }
    // Polster auf die Ausrichtung, dann die Daten an ihre Abstaende.
    while !p.len().is_multiple_of(32) {
        p.push(0);
    }
    let grund = p.len();
    p.resize(grund + schwanz as usize, 0);
    for (t, &ab) in tensoren.iter().zip(&abstaende) {
        let anfang = grund + ab as usize;
        p[anfang..anfang + t.daten.len()].copy_from_slice(&t.daten);
    }
    p
}

// ---------------------------------------------------------------- Modell
struct Cfg {
    einbettung: usize,
    schichten: usize,
    koepfe: usize,
    kv_koepfe: usize,
    vorgelagert: usize,
    umfang: usize,
    drehgrund: Option<f32>,
    mittel_rand: Option<f32>,
    eigene_ausgabe: bool,
}

impl Cfg {
    fn haupt() -> Cfg {
        Cfg {
            einbettung: 8,
            schichten: 2,
            koepfe: 2,
            kv_koepfe: 1,
            vorgelagert: 16,
            umfang: 11,
            drehgrund: Some(10_000.0),
            mittel_rand: Some(1e-4),
            eigene_ausgabe: true,
        }
    }
    fn geteilt() -> Cfg {
        Cfg {
            drehgrund: None,
            mittel_rand: None,
            eigene_ausgabe: false,
            ..Cfg::haupt()
        }
    }
    fn kv_weite(&self) -> usize {
        self.kv_koepfe * self.einbettung / self.koepfe
    }
}

struct Gewichte {
    tok_embd: Vec<f32>,
    ausgabe: Option<Vec<f32>>,
    end_norm: Vec<f32>,
    norm_att: Vec<f32>,
    norm_ffn: Vec<f32>,
    frage: Vec<f32>,
    schluessel: Vec<f32>,
    wert: Vec<f32>,
    antwort: Vec<f32>,
    tor: Vec<f32>,
    heben: Vec<f32>,
    senken: Vec<f32>,
}

fn f32_daten(w: &[f32]) -> Vec<u8> {
    let mut p = Vec::with_capacity(w.len() * 4);
    for x in w {
        p.extend_from_slice(&x.to_le_bytes());
    }
    p
}

fn reihe_ab(v: &[f32], breite: usize, i: usize) -> &[f32] {
    &v[i * breite..(i + 1) * breite]
}

/// Gewichte in der Leseordnung erzeugen und als Tensor-Tafel verpacken.
fn mini(cfg: &Cfg) -> (Vec<(String, Met)>, Vec<BTensor>, Gewichte) {
    let e = cfg.einbettung;
    let kvw = cfg.kv_weite();
    let f = cfg.vorgelagert;
    let mut z = Zerleger::neu(SAAT);
    let mut g = Gewichte {
        tok_embd: fuellen(&mut z, e * cfg.umfang),
        ausgabe: if cfg.eigene_ausgabe {
            Some(fuellen(&mut z, e * cfg.umfang))
        } else {
            None
        },
        end_norm: fuellen(&mut z, e),
        norm_att: Vec::new(),
        norm_ffn: Vec::new(),
        frage: Vec::new(),
        schluessel: Vec::new(),
        wert: Vec::new(),
        antwort: Vec::new(),
        tor: Vec::new(),
        heben: Vec::new(),
        senken: Vec::new(),
    };
    // Die Schichten in genau der Reihenfolge, die der Lader liest.
    for _ in 0..cfg.schichten {
        g.norm_att.extend(fuellen(&mut z, e));
        g.norm_ffn.extend(fuellen(&mut z, e));
        g.frage.extend(fuellen(&mut z, e * e));
        g.schluessel.extend(fuellen(&mut z, kvw * e));
        g.wert.extend(fuellen(&mut z, kvw * e));
        g.antwort.extend(fuellen(&mut z, e * e));
        g.tor.extend(fuellen(&mut z, f * e));
        g.heben.extend(fuellen(&mut z, f * e));
        g.senken.extend(fuellen(&mut z, e * f));
    }

    let mut meta = vec![
        ("general.architecture".into(), Met::Text("llama".into())),
        ("llama.embedding_length".into(), Met::U32(e as u32)),
        ("llama.block_count".into(), Met::U32(cfg.schichten as u32)),
        (
            "llama.attention.head_count".into(),
            Met::U32(cfg.koepfe as u32),
        ),
        (
            "llama.attention.head_count_kv".into(),
            Met::U32(cfg.kv_koepfe as u32),
        ),
        ("llama.feed_forward_length".into(), Met::U32(f as u32)),
        (
            "tokenizer.ggml.tokens".into(),
            Met::Tokenliste((0..cfg.umfang).map(|i| format!("w{i}")).collect()),
        ),
    ];
    if let Some(basis) = cfg.drehgrund {
        meta.push(("llama.rope.freq_base".into(), Met::F32(basis)));
    }
    if let Some(rand) = cfg.mittel_rand {
        meta.push((
            "llama.attention.layer_norm_rms_epsilon".into(),
            Met::F32(rand),
        ));
    }

    let e64 = e as u64;
    let mut tensoren: Vec<BTensor> = Vec::new();
    tensoren.push(BTensor {
        name: "token_embd.weight".into(),
        form: vec![e64, cfg.umfang as u64],
        typ_kennung: 0,
        daten: f32_daten(&g.tok_embd),
    });
    if let Some(aus) = &g.ausgabe {
        tensoren.push(BTensor {
            name: "output.weight".into(),
            form: vec![e64, cfg.umfang as u64],
            typ_kennung: 0,
            daten: f32_daten(aus),
        });
    }
    tensoren.push(BTensor {
        name: "output_norm.weight".into(),
        form: vec![e64],
        typ_kennung: 0,
        daten: f32_daten(&g.end_norm),
    });
    for s in 0..cfg.schichten {
        tensoren.push(BTensor {
            name: format!("blk.{s}.attn_norm.weight"),
            form: vec![e64],
            typ_kennung: 0,
            daten: f32_daten(reihe_ab(&g.norm_att, e, s)),
        });
        tensoren.push(BTensor {
            name: format!("blk.{s}.ffn_norm.weight"),
            form: vec![e64],
            typ_kennung: 0,
            daten: f32_daten(reihe_ab(&g.norm_ffn, e, s)),
        });
        tensoren.push(BTensor {
            name: format!("blk.{s}.attn_q.weight"),
            form: vec![e64, e64],
            typ_kennung: 0,
            daten: f32_daten(&g.frage[s * e * e..(s + 1) * e * e]),
        });
        tensoren.push(BTensor {
            name: format!("blk.{s}.attn_k.weight"),
            form: vec![e64, kvw as u64],
            typ_kennung: 0,
            daten: f32_daten(&g.schluessel[s * kvw * e..(s + 1) * kvw * e]),
        });
        tensoren.push(BTensor {
            name: format!("blk.{s}.attn_v.weight"),
            form: vec![e64, kvw as u64],
            typ_kennung: 0,
            daten: f32_daten(&g.wert[s * kvw * e..(s + 1) * kvw * e]),
        });
        tensoren.push(BTensor {
            name: format!("blk.{s}.attn_output.weight"),
            form: vec![e64, e64],
            typ_kennung: 0,
            daten: f32_daten(&g.antwort[s * e * e..(s + 1) * e * e]),
        });
        tensoren.push(BTensor {
            name: format!("blk.{s}.ffn_gate.weight"),
            form: vec![e64, f as u64],
            typ_kennung: 0,
            daten: f32_daten(&g.tor[s * f * e..(s + 1) * f * e]),
        });
        tensoren.push(BTensor {
            name: format!("blk.{s}.ffn_up.weight"),
            form: vec![e64, f as u64],
            typ_kennung: 0,
            daten: f32_daten(&g.heben[s * f * e..(s + 1) * f * e]),
        });
        tensoren.push(BTensor {
            name: format!("blk.{s}.ffn_down.weight"),
            form: vec![f as u64, e64],
            typ_kennung: 0,
            daten: f32_daten(&g.senken[s * e * f..(s + 1) * e * f]),
        });
    }
    (meta, tensoren, g)
}

// ------------------------------------------------- Unabhaengige Referenz
fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut s = 0.0f64;
    for i in 0..a.len() {
        s += a[i] * b[i];
    }
    s
}

fn reihe_der(mat: &[f64], spalten: usize, r: usize) -> &[f64] {
    &mat[r * spalten..(r + 1) * spalten]
}

fn matrix_prod(mat: &[f64], zeilen: usize, spalten: usize, x: &[f64]) -> Vec<f64> {
    (0..zeilen)
        .map(|r| dot(reihe_der(mat, spalten, r), x))
        .collect()
}

fn rms(x: &[f64], gewicht: &[f64], eps: f64) -> Vec<f64> {
    let mut s = 0.0f64;
    for v in x {
        s += *v * *v;
    }
    let k = 1.0 / (s / x.len() as f64 + eps).sqrt();
    x.iter().zip(gewicht).map(|(v, ge)| *v * k * *ge).collect()
}

fn weichmax_ref(scores: &mut [f64]) {
    let spitze = scores.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let mut summe = 0.0f64;
    for s in scores.iter_mut() {
        *s = (*s - spitze).exp();
        summe += *s;
    }
    for s in scores.iter_mut() {
        *s /= summe;
    }
}

fn silu_ref(x: f64) -> f64 {
    x / (1.0 + (-x).exp())
}

fn drehe_ref(werte: &mut [f64], weite: usize, halbe: usize, stufen: &[f64], pos: f64) {
    for kopf in werte.chunks_mut(weite) {
        for (j, stufe) in stufen.iter().enumerate() {
            let (s, c) = (pos * stufe).sin_cos();
            let vorne = kopf[j];
            let hinten = kopf[j + halbe];
            kopf[j] = vorne * c - hinten * s;
            kopf[j + halbe] = vorne * s + hinten * c;
        }
    }
}

/// Derselbe Pfad, zweiter Griff: f64 mit der Host-Bibliothek.
fn referenz(cfg: &Cfg, g: &Gewichte, tokens: &[u32]) -> Vec<f64> {
    let e = cfg.einbettung;
    let f = cfg.vorgelagert;
    let kvw = cfg.kv_weite();
    let weite = e / cfg.koepfe;
    let halbe = weite / 2;
    let gruppen = cfg.koepfe / cfg.kv_koepfe;
    let theta = f64::from(cfg.drehgrund.unwrap_or(500_000.0));
    let eps = f64::from(cfg.mittel_rand.unwrap_or(1e-5));
    let kehr_w = 1.0 / (weite as f64).sqrt();
    let stufen: Vec<f64> = (0..halbe)
        .map(|j| theta.powf(-2.0 * j as f64 / weite as f64))
        .collect();
    let tief = |v: &[f32]| -> Vec<f64> { v.iter().map(|x| f64::from(*x)).collect() };
    let tok = tief(&g.tok_embd);
    let aus = tief(g.ausgabe.as_deref().unwrap_or(&g.tok_embd));
    let end_norm = tief(&g.end_norm);
    let norm_att = tief(&g.norm_att);
    let norm_ffn = tief(&g.norm_ffn);
    let frage = tief(&g.frage);
    let schluessel = tief(&g.schluessel);
    let wert = tief(&g.wert);
    let antwort = tief(&g.antwort);
    let tor = tief(&g.tor);
    let heben = tief(&g.heben);
    let senken = tief(&g.senken);

    let kapazitaet = tokens.len().max(1);
    let mut kk = vec![0.0f64; kapazitaet * kvw * cfg.schichten];
    let mut vv = vec![0.0f64; kapazitaet * kvw * cfg.schichten];
    let mut logits: Vec<f64> = Vec::new();

    for (stellung, &token) in tokens.iter().enumerate() {
        let anfang = token as usize * e;
        let mut x = tok[anfang..anfang + e].to_vec();
        for s in 0..cfg.schichten {
            let h = rms(&x, reihe_der(&norm_att, e, s), eps);
            let mut q = matrix_prod(&frage[s * e * e..(s + 1) * e * e], e, e, &h);
            let mut k = matrix_prod(&schluessel[s * kvw * e..(s + 1) * kvw * e], kvw, e, &h);
            let v = matrix_prod(&wert[s * kvw * e..(s + 1) * kvw * e], kvw, e, &h);
            drehe_ref(&mut q, weite, halbe, &stufen, stellung as f64);
            drehe_ref(&mut k, weite, halbe, &stufen, stellung as f64);
            let grund = s * kapazitaet * kvw + stellung * kvw;
            kk[grund..grund + kvw].copy_from_slice(&k);
            vv[grund..grund + kvw].copy_from_slice(&v);
            let mut o = vec![0.0f64; e];
            for kopf in 0..cfg.koepfe {
                let frage_k = &q[kopf * weite..(kopf + 1) * weite];
                let kv_kopf = kopf / gruppen;
                let mut sc: Vec<f64> = (0..=stellung)
                    .map(|t| {
                        let g_t = s * kapazitaet * kvw + t * kvw + kv_kopf * weite;
                        dot(frage_k, &kk[g_t..g_t + weite]) * kehr_w
                    })
                    .collect();
                weichmax_ref(&mut sc);
                for (t, &anteil) in sc.iter().enumerate() {
                    let g_t = s * kapazitaet * kvw + t * kvw + kv_kopf * weite;
                    for i in 0..weite {
                        o[kopf * weite + i] += anteil * vv[g_t + i];
                    }
                }
            }
            let ao = matrix_prod(&antwort[s * e * e..(s + 1) * e * e], e, e, &o);
            for i in 0..e {
                x[i] += ao[i];
            }
            let h = rms(&x, reihe_der(&norm_ffn, e, s), eps);
            let mut gg = matrix_prod(&tor[s * f * e..(s + 1) * f * e], f, e, &h);
            let u = matrix_prod(&heben[s * f * e..(s + 1) * f * e], f, e, &h);
            for i in 0..f {
                gg[i] = silu_ref(gg[i]) * u[i];
            }
            let dn = matrix_prod(&senken[s * e * f..(s + 1) * e * f], e, f, &gg);
            for i in 0..e {
                x[i] += dn[i];
            }
        }
        let h = rms(&x, &end_norm, eps);
        logits = (0..cfg.umfang)
            .map(|r| dot(reihe_der(&aus, e, r), &h))
            .collect();
    }
    logits
}

// ---------------------------------------------------------------- Helfer
/// Ross-Logits (f32) gegen die f64-Referenz: groesste_relative Abweichung.
fn groesste_abweichung(ist: &[f32], referenz: &[f64]) -> f64 {
    let mut schwank = 0.0f64;
    for (a, b) in ist.iter().zip(referenz) {
        let rel = (f64::from(*a) - b).abs() / b.abs().max(1.0);
        schwank = schwank.max(rel);
    }
    schwank
}

fn pinne(logits: &[f32]) -> Vec<u32> {
    logits.iter().map(|l| l.to_bits()).collect()
}

/// Ein Bau muss ablehnen — und zwar genau so.
macro_rules! abgelehnt {
    ($ausdruck:expr, $erwartet:expr) => {
        match $ausdruck {
            Err(grund) => {
                let erwartet: Result<Modell, ModellFehler> = $erwartet;
                match erwartet {
                    Err(grund_weg) => assert_eq!(grund, grund_weg),
                    Ok(_) => panic!("Erwartung war kein Fehler"),
                }
            }
            Ok(_) => panic!("Ablehnung erwartet, bekommen: ein fertiges Modell"),
        }
    };
}

// --------------------------------------------------------------- Proben
/// Der festgelegte Drei-Token-Lauf durch das Hauptmodell — Bitmuster.
const GOLD_HAUPT: [u32; 11] = [
    3219822395, 3219494389, 3222103697, 3219486655, 3224866189, 3223038405, 3227194450, 3219894816,
    3222698622, 3216845084, 3222991976,
];
/// Derselbe Lauf am Modell ohne output.weight (geteilte Einbettung).
const GOLD_GETEILT: [u32; 11] = [
    3223353301, 3218650670, 3217809514, 3217871291, 3217228427, 3216809255, 3217529317, 3217626297,
    3221667926, 3218648247, 3219826020,
];

#[test]
fn hauptpfad_logits_bitgenau() {
    let cfg = Cfg::haupt();
    let (meta, tensoren, g) = mini(&cfg);
    let bild = bauen(&meta, &tensoren);
    let kopf = lesen(&bild).expect("Mini-GGUF liesst sich");
    let modell = Modell::aus_kopf(&kopf, &bild).expect("Mini-Modell baut sich");
    assert_eq!(
        modell.masse(),
        &Mass {
            einbettung: 8,
            schichten: 2,
            koepfe: 2,
            kv_koepfe: 1,
            vorgelagert: 16,
            umfang: 11,
            kopf_weite: 4,
        }
    );
    let mut schlauch = modell.schlauch(3).expect("Schlauch baut sich");
    assert_eq!(schlauch.laenge(), 0);
    let mut logits = Vec::new();
    for token in [4u32, 9, 0] {
        logits = modell.vorwaerts(&mut schlauch, token).expect("Vorwaerts");
    }
    assert_eq!(schlauch.laenge(), 3);
    assert_eq!(schlauch.frei(), 0);
    assert!(logits.iter().all(|l| l.is_finite()));
    let schwank = groesste_abweichung(&logits, &referenz(&cfg, &g, &[4, 9, 0]));
    println!("IST HAUPT: {:?}", pinne(&logits));
    println!("ABWEICHUNG HAUPT: {schwank:e}");
    assert!(schwank < 5e-4, "f64-Referenz nahe, gefunden {schwank:e}");
    assert_eq!(pinne(&logits), GOLD_HAUPT, "Hauptpfad bitgenau");
}

#[test]
fn lauf_ist_wiederholbar_und_leerbar() {
    let cfg = Cfg::haupt();
    let (meta, tensoren, _) = mini(&cfg);
    let bild = bauen(&meta, &tensoren);
    let modell = Modell::aus_kopf(&lesen(&bild).unwrap(), &bild).unwrap();
    let zweiter = Modell::aus_kopf(&lesen(&bild).unwrap(), &bild).unwrap();
    let mut a = modell.schlauch(3).unwrap();
    let mut b = zweiter.schlauch(3).unwrap();
    let mut x = Vec::new();
    let mut y = Vec::new();
    for token in [4u32, 9, 0] {
        x = modell.vorwaerts(&mut a, token).unwrap();
        y = zweiter.vorwaerts(&mut b, token).unwrap();
    }
    assert_eq!(pinne(&x), pinne(&y), "zwei Ladungen, dasselbe Ergebnis");
    a.leeren();
    assert_eq!(a.frei(), 3);
    let mut z = Vec::new();
    for token in [4u32, 9, 0] {
        z = modell.vorwaerts(&mut a, token).unwrap();
    }
    assert_eq!(pinne(&z), pinne(&x), "leeren stellt den Zahlweg neu auf");
}

#[test]
fn geteilte_ausgabe_ohne_output_tensor() {
    let cfg = Cfg::geteilt();
    let (meta, tensoren, g) = mini(&cfg);
    assert!(!tensoren.iter().any(|t| t.name == "output.weight"));
    let bild = bauen(&meta, &tensoren);
    let modell = Modell::aus_kopf(&lesen(&bild).unwrap(), &bild).unwrap();
    let mut schlauch = modell.schlauch(2).unwrap();
    let mut logits = Vec::new();
    for token in [7u32, 3] {
        logits = modell.vorwaerts(&mut schlauch, token).unwrap();
    }
    assert!(logits.iter().all(|l| l.is_finite()));
    let schwank = groesste_abweichung(&logits, &referenz(&cfg, &g, &[7, 3]));
    println!("IST GETEILT: {:?}", pinne(&logits));
    println!("ABWEICHUNG GETEILT: {schwank:e}");
    assert!(schwank < 5e-4);
    assert_eq!(pinne(&logits), GOLD_GETEILT, "geteilte Ausgabe bitgenau");
}

#[test]
fn quantisierte_reihe_ist_bitgleich_ihrer_f32_entsprechung() {
    // ffn_down je Schicht als Q4_0 (d = 0,25) — entpackt muss der Pfad
    // dieselben Logits liefern wie ein F32-Bild mit denselben Werten.
    let cfg = Cfg::haupt();
    let (meta, mut tensoren, mut g) = mini(&cfg);
    let mut geschaerft: Vec<f32> = Vec::new();
    for t in &mut tensoren {
        if !t.name.ends_with("ffn_down.weight") {
            continue;
        }
        let werte: Vec<f32> = t
            .daten
            .as_chunks::<4>()
            .0
            .iter()
            .map(|v| f32::from_le_bytes(*v))
            .collect();
        let d_half: u16 = 0x3400; // 0.25 exakt in IEEE-Halb
        let mut block = Vec::new();
        let mut zurueck = Vec::new();
        for scheibe in werte.as_chunks::<32>().0 {
            block.extend_from_slice(&d_half.to_le_bytes());
            for paar in scheibe.as_chunks::<2>().0 {
                let stufe = |x: f32| -> u8 {
                    let n = (x / 0.25).round() + 8.0;
                    n.clamp(0.0, 15.0) as u8
                };
                let a = stufe(paar[0]);
                let b = stufe(paar[1]);
                block.push(a | (b << 4));
                zurueck.push(0.25 * (f32::from(a) - 8.0));
                zurueck.push(0.25 * (f32::from(b) - 8.0));
            }
        }
        t.daten = block;
        t.typ_kennung = 2; // Q4_0
        geschaerft.extend(zurueck);
    }
    // Die Referenz-Rechnung traegt die entpackten Werte.
    g.senken = geschaerft;

    let bild_q = bauen(&meta, &tensoren);
    let modell_q =
        Modell::aus_kopf(&lesen(&bild_q).unwrap(), &bild_q).expect("Q4-Modell baut sich");

    // Dasselbe Bild, dieselben Werte, nur in F32-Weite geschrieben.
    let mut klartext = tensoren.clone();
    let feld = cfg.vorgelagert * cfg.einbettung;
    let mut ebene = 0usize;
    for t in &mut klartext {
        if t.name.ends_with("ffn_down.weight") {
            t.typ_kennung = 0;
            t.daten = f32_daten(&g.senken[ebene * feld..(ebene + 1) * feld]);
            ebene += 1;
        }
    }
    assert_eq!(ebene, cfg.schichten);
    let bild_f = bauen(&meta, &klartext);
    let modell_f =
        Modell::aus_kopf(&lesen(&bild_f).unwrap(), &bild_f).expect("F32-Modell baut sich");

    let mut sq = modell_q.schlauch(2).unwrap();
    let mut sf = modell_f.schlauch(2).unwrap();
    let mut lq = Vec::new();
    let mut lf = Vec::new();
    for token in [2u32, 5] {
        lq = modell_q.vorwaerts(&mut sq, token).unwrap();
        lf = modell_f.vorwaerts(&mut sf, token).unwrap();
    }
    assert!(lq.iter().all(|l| l.is_finite()));
    assert_eq!(pinne(&lq), pinne(&lf), "Q4_0 == entpacktes F32, bitgleich");
    let schwank = groesste_abweichung(&lq, &referenz(&cfg, &g, &[2, 5]));
    println!("ABWEICHUNG Q4: {schwank:e}");
    assert!(schwank < 5e-4);
}

#[test]
fn nullgewichte_handrechnung() {
    // Alles Null ausser den Normen (1), einer Einbettung aus Einsen und
    // einer sauberen Ausgabe: dann bleibt x die Einbettungsreihe und
    // jeder Logit ist 1 / sqrt(1 + epsilon) — auf dem Blatt nachgerechnet.
    let eins = |n: usize| -> Vec<f32> { vec![1.0; n] };
    let null = |n: usize| -> Vec<f32> { vec![0.0; n] };
    let embd = 4usize;
    let umfang = 2usize;
    let mut aus = null(embd * umfang);
    aus[0] = 1.0;
    aus[embd + 1] = 1.0;
    let tensoren = vec![
        BTensor {
            name: "token_embd.weight".into(),
            form: vec![embd as u64, umfang as u64],
            typ_kennung: 0,
            daten: f32_daten(&eins(embd * umfang)),
        },
        BTensor {
            name: "output.weight".into(),
            form: vec![embd as u64, umfang as u64],
            typ_kennung: 0,
            daten: f32_daten(&aus),
        },
        BTensor {
            name: "output_norm.weight".into(),
            form: vec![embd as u64],
            typ_kennung: 0,
            daten: f32_daten(&eins(embd)),
        },
        BTensor {
            name: "blk.0.attn_norm.weight".into(),
            form: vec![embd as u64],
            typ_kennung: 0,
            daten: f32_daten(&eins(embd)),
        },
        BTensor {
            name: "blk.0.ffn_norm.weight".into(),
            form: vec![embd as u64],
            typ_kennung: 0,
            daten: f32_daten(&eins(embd)),
        },
        BTensor {
            name: "blk.0.attn_q.weight".into(),
            form: vec![embd as u64, embd as u64],
            typ_kennung: 0,
            daten: f32_daten(&null(embd * embd)),
        },
        BTensor {
            name: "blk.0.attn_k.weight".into(),
            form: vec![embd as u64, 2],
            typ_kennung: 0,
            daten: f32_daten(&null(2 * embd)),
        },
        BTensor {
            name: "blk.0.attn_v.weight".into(),
            form: vec![embd as u64, 2],
            typ_kennung: 0,
            daten: f32_daten(&null(2 * embd)),
        },
        BTensor {
            name: "blk.0.attn_output.weight".into(),
            form: vec![embd as u64, embd as u64],
            typ_kennung: 0,
            daten: f32_daten(&null(embd * embd)),
        },
        BTensor {
            name: "blk.0.ffn_gate.weight".into(),
            form: vec![embd as u64, 4],
            typ_kennung: 0,
            daten: f32_daten(&null(4 * embd)),
        },
        BTensor {
            name: "blk.0.ffn_up.weight".into(),
            form: vec![embd as u64, 4],
            typ_kennung: 0,
            daten: f32_daten(&null(4 * embd)),
        },
        BTensor {
            name: "blk.0.ffn_down.weight".into(),
            form: vec![4, embd as u64],
            typ_kennung: 0,
            daten: f32_daten(&null(4 * embd)),
        },
    ];
    let meta = vec![
        ("general.architecture".into(), Met::Text("llama".into())),
        ("llama.embedding_length".into(), Met::U32(embd as u32)),
        ("llama.block_count".into(), Met::U32(1)),
        ("llama.attention.head_count".into(), Met::U32(2)),
        ("llama.attention.head_count_kv".into(), Met::U32(1)),
        ("llama.feed_forward_length".into(), Met::U32(4)),
        (
            "tokenizer.ggml.tokens".into(),
            Met::Tokenliste(vec!["a".into(), "b".into()]),
        ),
    ];
    let bild = bauen(&meta, &tensoren);
    let modell = Modell::aus_kopf(&lesen(&bild).unwrap(), &bild).unwrap();
    let mut schlauch = modell.schlauch(1).unwrap();
    let logits = modell.vorwaerts(&mut schlauch, 1).unwrap();
    let erwartet = 1.0f32 / (1.0f32 + 1e-5f32).sqrt();
    assert_eq!(logits[0].to_bits(), logits[1].to_bits());
    let ord = |x: f32| -> i64 {
        let b = x.to_bits() as i32;
        if b >= 0 {
            i64::from(b)
        } else {
            -2_147_483_648 - i64::from(b)
        }
    };
    for l in &logits {
        let abstand = (ord(*l) - ord(erwartet)).abs();
        assert!(abstand <= 2, "{l} vs {erwartet} — {abstand} ulp");
    }
}

// ------------------------------------------------------------ Fehlerpfade
#[test]
fn fremde_bauart_ist_benannt() {
    let cfg = Cfg::haupt();
    let (mut meta, tensoren, _) = mini(&cfg);
    meta[0].1 = Met::Text("gpt2".into());
    let bild = bauen(&meta, &tensoren);
    let kopf = lesen(&bild).unwrap();
    abgelehnt!(
        Modell::aus_kopf(&kopf, &bild),
        Err(ModellFehler::ArchitekturFremd("gpt2".into()))
    );
}

#[test]
fn fehlendes_mass_und_falsche_art() {
    let cfg = Cfg::haupt();
    let (meta, tensoren, _) = mini(&cfg);
    let ohne: Vec<_> = meta
        .iter()
        .filter(|(k, _)| k != "llama.block_count")
        .cloned()
        .collect();
    let bild = bauen(&ohne, &tensoren);
    let kopf = lesen(&bild).unwrap();
    abgelehnt!(
        Modell::aus_kopf(&kopf, &bild),
        Err(ModellFehler::ZahlWert("llama.block_count"))
    );
    // Drehgrund als Ganzzahl statt Fließ — falsche Art, benannt.
    let mut falsch: Vec<_> = meta
        .iter()
        .filter(|(k, _)| k != "llama.rope.freq_base")
        .cloned()
        .collect();
    falsch.push(("llama.rope.freq_base".into(), Met::U32(10_000)));
    let bild = bauen(&falsch, &tensoren);
    let kopf = lesen(&bild).unwrap();
    abgelehnt!(
        Modell::aus_kopf(&kopf, &bild),
        Err(ModellFehler::ZahlWert("llama.rope.freq_base"))
    );
}

#[test]
fn widerspruechliche_massen() {
    let cfg = Cfg::haupt();
    let (meta, tensoren, _) = mini(&cfg);
    let tausch = |a: (&str, u32), b: Option<(&str, u32)>| -> Vec<(String, Met)> {
        meta.iter()
            .map(|(k, m)| match k.as_str() {
                k2 if k2 == a.0 => (k.clone(), Met::U32(a.1)),
                k2 if b.is_some() && k2 == b.unwrap().0 => (k.clone(), Met::U32(b.unwrap().1)),
                _ => (k.clone(), m.clone()),
            })
            .collect()
    };
    // Einbettung 7 teilt sich nicht auf zwei Koepfe.
    let bild = bauen(&tausch(("llama.embedding_length", 7), None), &tensoren);
    abgelehnt!(
        Modell::aus_kopf(&lesen(&bild).unwrap(), &bild),
        Err(ModellFehler::Masse(
            "Einbettung teilt sich nicht gleich auf die Koepfe"
        ))
    );
    // Kopfweite 3 (Einbettung 6 / 2 Koepfe) laesst RoPE-Paare krumm.
    let bild = bauen(&tausch(("llama.embedding_length", 6), None), &tensoren);
    abgelehnt!(
        Modell::aus_kopf(&lesen(&bild).unwrap(), &bild),
        Err(ModellFehler::Masse("Kopfweite ohne gleiches Paar"))
    );
    // 3 Frage-Koepfe an 8 Breiten: Teilbarkeit scheitert zuerst.
    let bild = bauen(&tausch(("llama.attention.head_count", 3), None), &tensoren);
    abgelehnt!(
        Modell::aus_kopf(&lesen(&bild).unwrap(), &bild),
        Err(ModellFehler::Masse(
            "Einbettung teilt sich nicht gleich auf die Koepfe"
        ))
    );
    // 4 Frage-Koepfe, 3 Gruppen: die Gruppenrechnung scheitert.
    let bild = bauen(
        &tausch(
            ("llama.attention.head_count", 4),
            Some(("llama.attention.head_count_kv", 3)),
        ),
        &tensoren,
    );
    abgelehnt!(
        Modell::aus_kopf(&lesen(&bild).unwrap(), &bild),
        Err(ModellFehler::Masse(
            "Koepfe teilen sich nicht gleich auf die Gruppen"
        ))
    );
}

#[test]
fn vokabel_und_tensorpfade() {
    let cfg = Cfg::haupt();
    let (meta, tensoren, _) = mini(&cfg);
    // Ohne Vokabel-Liste kennt das Bild keinen Umfang.
    let ohne: Vec<_> = meta
        .iter()
        .filter(|(k, _)| k != "tokenizer.ggml.tokens")
        .cloned()
        .collect();
    let bild = bauen(&ohne, &tensoren);
    abgelehnt!(
        Modell::aus_kopf(&lesen(&bild).unwrap(), &bild),
        Err(ModellFehler::VokabelBreite)
    );
    // Ein Tensor fehlt.
    let karg: Vec<_> = tensoren
        .iter()
        .filter(|t| t.name != "blk.1.ffn_up.weight")
        .cloned()
        .collect();
    let bild = bauen(&meta, &karg);
    abgelehnt!(
        Modell::aus_kopf(&lesen(&bild).unwrap(), &bild),
        Err(ModellFehler::TensorFehlt("blk.1.ffn_up.weight".into()))
    );
    // Form passt nicht zu den Massen.
    let verkruppt: Vec<_> = tensoren
        .iter()
        .map(|t| {
            if t.name == "token_embd.weight" {
                let mut f = t.clone();
                f.form[1] = 10;
                f
            } else {
                t.clone()
            }
        })
        .collect();
    let bild = bauen(&meta, &verkruppt);
    abgelehnt!(
        Modell::aus_kopf(&lesen(&bild).unwrap(), &bild),
        Err(ModellFehler::TensorForm {
            name: "token_embd.weight".into(),
            erwartet: [8, 11],
            gefunden: vec![8, 10],
        })
    );
    // Gesperrtes Blockformat (Q2_K) — M4-2 liesst es nicht, M4-4 sagt's.
    let mut klemme = tensoren.clone();
    for t in &mut klemme {
        if t.name == "blk.0.ffn_down.weight" {
            t.typ_kennung = 8;
        }
    }
    let bild = bauen(&meta, &klemme);
    abgelehnt!(
        Modell::aus_kopf(&lesen(&bild).unwrap(), &bild),
        Err(ModellFehler::TensorGesperrt {
            name: "blk.0.ffn_down.weight".into(),
            typ: Typ::Q2K,
        })
    );
}

#[test]
fn abgeschnittene_tensor_daten() {
    let cfg = Cfg::haupt();
    let (meta, tensoren, _) = mini(&cfg);
    let bild = bauen(&meta, &tensoren);
    let kopf = lesen(&bild).unwrap();
    let letzter = tensoren.last().expect("Tensor-Tafel");
    assert_eq!(letzter.name, "blk.1.ffn_down.weight");
    // Abstand des letzten Tors, wie der Bau ihn setzte.
    let mut schwanz = 0u64;
    let mut grund_des_letzten = 0u64;
    for t in &tensoren {
        schwanz = (schwanz + 31) & !31;
        if std::ptr::eq(t, letzter) {
            grund_des_letzten = schwanz;
        }
        schwanz += t.daten.len() as u64;
    }
    let mut kurz = bild.clone();
    kurz.truncate(kopf.daten_anfang + grund_des_letzten as usize + 4);
    assert!(kurz.len() > kopf.daten_anfang, "der Kopf bleibt ganz");
    let kopf_kurz = lesen(&kurz).expect("die Kuerzung trifft nur die Daten");
    abgelehnt!(
        Modell::aus_kopf(&kopf_kurz, &kurz),
        Err(ModellFehler::TensorDaten {
            name: "blk.1.ffn_down.weight".into()
        })
    );
}

#[test]
fn kappe_und_schlauchgrenzen() {
    let cfg = Cfg::haupt();
    let (meta, tensoren, _) = mini(&cfg);
    let bild = bauen(&meta, &tensoren);
    let modell = Modell::aus_kopf(&lesen(&bild).unwrap(), &bild).unwrap();
    // Token ueber dem Wortschatz.
    let mut schlauch = modell.schlauch(4).unwrap();
    assert_eq!(
        modell.vorwaerts(&mut schlauch, 11),
        Err(ModellFehler::TokenKappe { kennung: 11 })
    );
    assert_eq!(schlauch.laenge(), 0, "ein Fehlgriff fuegt nichts hinzu");
    // Schlauch voll: zwei Stellungen, der dritte Ruf sagt es.
    let mut eng = modell.schlauch(2).unwrap();
    assert_eq!(eng.frei(), 2);
    modell.vorwaerts(&mut eng, 0).unwrap();
    modell.vorwaerts(&mut eng, 1).unwrap();
    assert_eq!(
        modell.vorwaerts(&mut eng, 2),
        Err(ModellFehler::SchlauchVoll {
            stellung: 2,
            kapazitaet: 2
        })
    );
    // Ein Schlauch vom falschen Mass passt nicht zum Modell.
    let fremd = Mass {
        einbettung: 4,
        schichten: 1,
        koepfe: 2,
        kv_koepfe: 1,
        vorgelagert: 4,
        umfang: 2,
        kopf_weite: 2,
    };
    let mut fremder = Schlauch::neu(&fremd, 3).unwrap();
    assert_eq!(
        modell.vorwaerts(&mut fremder, 0),
        Err(ModellFehler::Masse("Schlauch passt nicht zum Modell"))
    );
}
