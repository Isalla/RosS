//! Gemeinsamer Baukasten der rossai-Goldproben: ein Mini-GGUF (Fassung 3)
//! mit seedierten Gewichten, von Hand gebaut. Genutzt von M4-4 (Vorwaerts)
//! und M4-5 (Sammler und Schleife) — derselbe Bildbau, damit sich beide
//! Probenfamilien auf dieselbe Realitaet verlassen.
//!
//! Der Modulordner `tests/common/` wird von Cargo nicht als eigenes
//! Testprogramm angesehen; jede Suite bindet ihn mit `mod common;`.

#![allow(dead_code)] // Nicht jede Suite braucht jeden Baustein.

use rossai::bpe::Vokabel;
use rossai::gguf::{lesen, Kopf};
use rossai::vorwaerts::Modell;

// --------------------------------------------------------- Determinismus
/// Deterministischer Streuer: jede Zahl exakt in f32 darstellbar,
/// damit Bau und Referenz auf dieselbe Folge kommen.
pub struct Zerleger {
    zustand: u32,
}

impl Zerleger {
    pub fn neu(saat: u32) -> Self {
        Zerleger { zustand: saat }
    }
    pub fn zahl(&mut self) -> f32 {
        self.zustand = self
            .zustand
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        (self.zustand >> 8) as f32 / 16_777_216.0 - 1.0
    }
}

pub const SAAT: u32 = 20_261_219;

pub fn fuellen(z: &mut Zerleger, n: usize) -> Vec<f32> {
    (0..n).map(|_| z.zahl()).collect()
}

// --------------------------------------------------------- GGUF-Bau (v3)
#[derive(Clone, Debug)]
pub enum Met {
    U32(u32),
    I32(i32),
    F32(f32),
    Text(String),
    Tokenliste(Vec<String>),
    F32liste(Vec<f32>),
}

#[derive(Clone, Debug)]
pub struct BTensor {
    pub name: String,
    pub form: Vec<u64>,
    pub typ_kennung: u32,
    pub daten: Vec<u8>,
}

pub fn zeichen(p: &mut Vec<u8>, s: &str) {
    p.extend_from_slice(&(s.len() as u64).to_le_bytes());
    p.extend_from_slice(s.as_bytes());
}

pub fn u32lei(p: &mut Vec<u8>, n: u32) {
    p.extend_from_slice(&n.to_le_bytes());
}

pub fn u64lei(p: &mut Vec<u8>, n: u64) {
    p.extend_from_slice(&n.to_le_bytes());
}

pub fn schreibe_met(p: &mut Vec<u8>, schluessel: &str, met: &Met) {
    zeichen(p, schluessel);
    match met {
        Met::U32(v) => {
            u64lei(p, 4);
            u32lei(p, *v);
        }
        Met::I32(v) => {
            u64lei(p, 5);
            p.extend_from_slice(&v.to_le_bytes());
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
        Met::F32liste(l) => {
            u64lei(p, 9);
            u64lei(p, 6);
            u64lei(p, l.len() as u64);
            for x in l {
                p.extend_from_slice(&x.to_le_bytes());
            }
        }
    }
}

/// Ein GGUF-Bild Fassung 3: Kopf, Tensor-Tafel, Polster auf 32, Daten.
/// Die Tensor-Abstaende folgen der llama-Sitte: je Tensor auf 32
/// gerundet, vom Anfang des Datenblocks aus gerechnet.
pub fn bauen(meta: &[(String, Met)], tensoren: &[BTensor]) -> Vec<u8> {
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
#[derive(Clone)]
pub struct Cfg {
    pub einbettung: usize,
    pub schichten: usize,
    pub koepfe: usize,
    pub kv_koepfe: usize,
    pub vorgelagert: usize,
    pub umfang: usize,
    pub drehgrund: Option<f32>,
    pub mittel_rand: Option<f32>,
    pub eigene_ausgabe: bool,
}

impl Cfg {
    pub fn haupt() -> Cfg {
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
    pub fn geteilt() -> Cfg {
        Cfg {
            drehgrund: None,
            mittel_rand: None,
            eigene_ausgabe: false,
            ..Cfg::haupt()
        }
    }
    pub fn kv_weite(&self) -> usize {
        self.kv_koepfe * self.einbettung / self.koepfe
    }
}

pub struct Gewichte {
    pub tok_embd: Vec<f32>,
    pub ausgabe: Option<Vec<f32>>,
    pub end_norm: Vec<f32>,
    pub norm_att: Vec<f32>,
    pub norm_ffn: Vec<f32>,
    pub frage: Vec<f32>,
    pub schluessel: Vec<f32>,
    pub wert: Vec<f32>,
    pub antwort: Vec<f32>,
    pub tor: Vec<f32>,
    pub heben: Vec<f32>,
    pub senken: Vec<f32>,
}

pub fn f32_daten(w: &[f32]) -> Vec<u8> {
    let mut p = Vec::with_capacity(w.len() * 4);
    for x in w {
        p.extend_from_slice(&x.to_le_bytes());
    }
    p
}

pub fn reihe_ab(v: &[f32], breite: usize, i: usize) -> &[f32] {
    &v[i * breite..(i + 1) * breite]
}

/// Gewichte in der Leseordnung erzeugen und als Tensor-Tafel verpacken.
pub fn mini(cfg: &Cfg) -> (Vec<(String, Met)>, Vec<BTensor>, Gewichte) {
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

// ------------------------------------------------- Bild mit Vokabel-Ruestzeug
/// Ein Mini-Bild, das auch der Vokabel-Bauer akzeptiert: zusaetzlich zu
/// den Modell-Massen die Punktzahlen (llama-Pflicht) und — wenn gewollt —
/// die Abschiedskennung. Trägt `eos_unsinn` einen Wert, wird er
/// unveraendert geschrieben, damit Fehlerpfade probesitzen koennen.
pub fn bild_mit_sprache(cfg: &Cfg, eos: Option<Met>) -> Vec<u8> {
    let (mut meta, tensoren, _) = mini(cfg);
    meta.push((
        "tokenizer.ggml.scores".into(),
        Met::F32liste((0..cfg.umfang).map(|i| -(i as f32) * 0.1).collect()),
    ));
    if let Some(w) = eos {
        meta.push(("tokenizer.ggml.eos_token_id".into(), w));
    }
    bauen(&meta, &tensoren)
}

/// Bild bauen, Kopf lesen, Modell und Vokabel darauf aufbauen.
/// Panics nur in Proben, die einen Erfolg erwarten — fuer Fehlerpfade
/// liegt das Leseprotokoll unterhalb frei.
pub fn sprachbild(cfg: &Cfg, eos: Option<Met>) -> (Vec<u8>, Kopf, Modell, Vokabel) {
    let bild = bild_mit_sprache(cfg, eos);
    let kopf = lesen(&bild).expect("Mini-Bild mit Sprache liesst sich");
    let modell = Modell::aus_kopf(&kopf, &bild).expect("Modell baut sich");
    let vokabel = Vokabel::aus_kopf(&kopf).expect("Vokabel baut sich");
    (bild, kopf, modell, vokabel)
}

/// Ein Mini-Bild mit **sprechbarer** Vokabel (M4-8): wie
/// `bild_mit_sprache`, doch die Wortliste tauscht die `w{i}`-Namen
/// gegen Buchstaben-Silben in llama-Sitte — je ein nacktes Wort fuer
/// den Textanfang und eine Rasterschienen-Form fuer jedes Wort im
/// Strom (`kode` schreibt vor jedes innere Wort die Schiene). Freie
/// Stellen fuellt ein Unsinn-Wort. Der Wortschatz bleibt gleich lang,
/// also unchangedern sich Tensor-Groessen und Gewichtssatz — dieselbe
/// Realitaet, nur ueber den Textweg begehbar.
pub fn bild_mit_sprechvokabel(cfg: &Cfg, eos: Option<Met>) -> Vec<u8> {
    let (mut meta, tensoren, _) = mini(cfg);
    let silben = ["ab", "cd", "ef", "gh", "ij", "kl", "mn", "op"];
    let mut woerter: Vec<String> = Vec::new();
    for s in &silben {
        if woerter.len() + 2 <= cfg.umfang {
            woerter.push((*s).to_string());
            woerter.push(format!("\u{2581}{s}"));
        }
    }
    while woerter.len() < cfg.umfang {
        woerter.push("<unk>".to_string());
    }
    for (k, v) in meta.iter_mut() {
        if k == "tokenizer.ggml.tokens" {
            *v = Met::Tokenliste(woerter.clone());
        }
    }
    meta.push((
        "tokenizer.ggml.scores".into(),
        Met::F32liste((0..cfg.umfang).map(|i| -(i as f32) * 0.1).collect()),
    ));
    if let Some(w) = eos {
        meta.push(("tokenizer.ggml.eos_token_id".into(), w));
    }
    bauen(&meta, &tensoren)
}
