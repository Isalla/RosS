//! Vorwaertspfad (M4-4) — vom Token zu den Logits, Schicht fuer Schicht.
//!
//! Ross fuehrt die llama-Bauart auf der CPU aus: Einbettung, dann je
//! Schicht (RMSNorm → Attention mit Gruppe-Koepfen → Restadder,
//! RMSNorm → SwiGLU-Vorgelagert → Restadder), am Ende RMSNorm und
//! Ausgabe-Kopf. Gewichte kommen aus dem Datenblock des GGUF-Bildes
//! und werden ueber das M4-2-Werk entpackt — quantisierte Reihen
//! bleiben quantisiert gelesen, was die Blockformate hergeben.
//!
//! Der Zahlweg ist festgelegt, damit Logits bitgenau wiederkehren:
//! Summen laufen stets links nach rechts, Zwischenschritt ist f32,
//! Transzendentes kommt aus dem eigenen Werkzeug (`math`). Die
//! Tensorordnung folgt der GGUF-Sitte: `form[0]` aendert sich am
//! schnellsten, die Daten liegen zeilenweise — ein Tensor `form =
//! [breite, tiefe]` traegt `tiefe` Reihen zu `breite` Spalten.
//!
//! Grenzen dieses Pakets: es traegt die llama-Bauart (Pruefung am
//! Metadatum); fremde Bauarten sind ein benannter Fehler, kein Raten.
//! Jede Tensor-Laenge wird gegen die Datei geprueft, und jede grosse
//! Teilung geht durch `try_reserve` — ein aufgeblasener Kopf faellt
//! frueh und benannt aus, nie mitten im Allokator.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use crate::geraet::{Befehl, Rechner, RechnerFehler, SchienenPlan, Schlauchwerk};
use crate::gguf::{Kopf, TensorInfo, Typ, Wert};
use crate::math::{hoch_e, potenz, sin_cos, wurzel};
use crate::quanten::{elemente_pro_block, reihe_entpacken, reihen_byte};

/// Warum kein Modell aus dem Bild wird — jeder Fall benannt.
#[derive(PartialEq, Eq, Debug)]
pub enum ModellFehler {
    /// general.architecture ist nicht „llama" — M4-4 traegt diese eine
    /// Bauart; andere werden nicht geraten.
    ArchitekturFremd(String),
    /// Ein noetiges Mass fehlt, ist keine Zahl, oder nicht positiv.
    ZahlWert(&'static str),
    /// Die Massen widersprechen einander (z. B. Teilbarkeit der Koepfe).
    Masse(&'static str),
    /// Ein erwartetes Tensor fehlt im Bild.
    TensorFehlt(String),
    /// Das Tensor hat eine andere Form als die Massen verlangen.
    TensorForm {
        name: String,
        erwartet: [u64; 2],
        gefunden: Vec<u64>,
    },
    /// Die Tensor-Daten reichen im Bild nicht bis dahin, wohin sie
    /// sollen — oder die Elementzahl fuellt keinen ganzen Block.
    TensorDaten { name: String },
    /// Das Blockformat des Tensors ist gesperrt (M4-2) — benannter
    /// Grund, kein halbes Entpacken.
    TensorGesperrt { name: String, typ: Typ },
    /// Die Vokabel-Liste fehlt; ohne sie kennt das Bild keinen Umfang.
    VokabelBreite,
    /// Die Token-Kennung liegt ueber dem Wortschatz.
    TokenKappe { kennung: u32 },
    /// Der Redeschlauch ist voll — die Stellung uebersteigt die
    /// Kapazitaet.
    SchlauchVoll { stellung: usize, kapazitaet: usize },
    /// Der Allokator sagt Nein (versprochene Masse sprengen den Rahmen).
    Speicher(&'static str),
}

/// Die Massen eines Modells — aus den Metadaten abgelesen, geprueft.
#[derive(PartialEq, Eq, Debug, Clone)]
pub struct Mass {
    /// Breite der Einbettung (llama.embedding_length).
    pub einbettung: usize,
    /// Anzahl Decoder-Schichten (llama.block_count).
    pub schichten: usize,
    /// Koepfe der Frage-Matrix (llama.attention.head_count).
    pub koepfe: usize,
    /// Koepfe von Schluessel und Wert (llama.attention.head_count_kv).
    pub kv_koepfe: usize,
    /// Breite der vorgelagerten Schicht (llama.feed_forward_length).
    pub vorgelagert: usize,
    /// Groesse des Wortschatzes (Laenge von tokenizer.ggml.tokens).
    pub umfang: usize,
    /// Breite eines Kopfes: einbettung / koepfe.
    pub kopf_weite: usize,
}

impl Mass {
    /// Zeilen der Schluessel-/Wert-Matrix je Schicht.
    fn kv_weite(&self) -> usize {
        self.kv_koepfe * self.kopf_weite
    }
}

/// Ein geladenes Modell: samtliche Gewichte in F32-Weite, entpackt aus
/// dem Datenblock, dazu die RoPE-Stufen. Unveraenderlich nach dem Bau.
pub struct Modell {
    mass: Mass,
    /// RoPE-Stufen: potenz(drehgrund, -2j/kopf_weite) je halbe Kopfweite.
    stufen: Vec<f32>,
    /// Kehrwert der Wurzel der Kopfweite (Attention-Skalierung).
    kopf_sqrt_kehr: f32,
    /// Rand der Mittelung fuer die Normen.
    mittel_rand: f32,

    einbettung: Vec<f32>, // umfang Zeilen × einbettung
    ausgabe: Vec<f32>,    // umfang × einbettung (eigen oder kopiert)
    end_norm: Vec<f32>,   // einbettung
    norm_att: Vec<f32>,   // schichten × einbettung
    norm_ffn: Vec<f32>,   // schichten × einbettung
    frage: Vec<f32>,      // schichten × (einbettung Reihen × einbettung)
    schluessel: Vec<f32>, // schichten × (kv_weite × einbettung)
    wert: Vec<f32>,       // wie schluessel
    antwort: Vec<f32>,    // schichten × (einbettung × einbettung)
    tor: Vec<f32>,        // schichten × (vorgelagert × einbettung)
    heben: Vec<f32>,      // wie tor
    senken: Vec<f32>,     // schichten × (einbettung × vorgelagert)
}

/// Der Redeschlauch: Schluessel und Wert jeder bisherigen Stellung,
/// damit ein neues Token alle frueheren sieht. Er wachst nicht — die
/// bestellte Kapazitaet ist hart.
pub struct Schlauch {
    kapazitaet: usize,
    /// je Schicht: kapazitaet × kv_weite Schluessel, dann Werte
    schluessel: Vec<f32>,
    wert: Vec<f32>,
    fuellen: usize,
}

impl Schlauch {
    /// Leerer Schlauch fuer `kapazitaet` Stellungen.
    pub fn neu(mass: &Mass, kapazitaet: usize) -> Result<Schlauch, ModellFehler> {
        if kapazitaet == 0 {
            return Err(ModellFehler::Masse("Schlauch ohne Stellung"));
        }
        let fenster = kapazitaet
            .checked_mul(mass.kv_weite())
            .ok_or(ModellFehler::Speicher("Schlauch-Mass"))?;
        let gesamt = fenster
            .checked_mul(mass.schichten)
            .ok_or(ModellFehler::Speicher("Schlauch-Mass"))?;
        let mut schluessel = Vec::new();
        let mut wert = Vec::new();
        schluessel
            .try_reserve(gesamt)
            .map_err(|_| ModellFehler::Speicher("Schlauch"))?;
        wert.try_reserve(gesamt)
            .map_err(|_| ModellFehler::Speicher("Schlauch"))?;
        schluessel.resize(gesamt, 0.0);
        wert.resize(gesamt, 0.0);
        Ok(Schlauch {
            kapazitaet,
            schluessel,
            wert,
            fuellen: 0,
        })
    }

    /// Anzahl gespeicherter Stellungen.
    pub fn laenge(&self) -> usize {
        self.fuellen
    }

    /// Freie Plaetze bis zur Kapazitaet.
    pub fn frei(&self) -> usize {
        self.kapazitaet - self.fuellen
    }

    /// Auf Null zurueck — fuer die naechste Rede.
    pub fn leeren(&mut self) {
        self.fuellen = 0;
    }
}

impl Modell {
    /// Modell aus einem gelesenen Kopf und dem ganzen Bild bauen.
    /// Der Datenblock beginnt bei `kopf.daten_anfang`.
    pub fn aus_kopf(kopf: &Kopf, bild: &[u8]) -> Result<Modell, ModellFehler> {
        if kopf.text("general.architecture") != Some("llama") {
            return Err(ModellFehler::ArchitekturFremd(
                kopf.text("general.architecture")
                    .unwrap_or("<ohne>")
                    .to_string(),
            ));
        }
        let positiv = |schluessel: &'static str| -> Result<usize, ModellFehler> {
            let wert = kopf
                .zahl(schluessel)
                .filter(|z| *z > 0)
                .ok_or(ModellFehler::ZahlWert(schluessel))?;
            usize::try_from(wert).map_err(|_| ModellFehler::ZahlWert(schluessel))
        };
        let einbettung = positiv("llama.embedding_length")?;
        let schichten = positiv("llama.block_count")?;
        let koepfe = positiv("llama.attention.head_count")?;
        let kv_koepfe = positiv("llama.attention.head_count_kv")?;
        let vorgelagert = positiv("llama.feed_forward_length")?;
        if einbettung % koepfe != 0 {
            return Err(ModellFehler::Masse(
                "Einbettung teilt sich nicht gleich auf die Koepfe",
            ));
        }
        if koepfe % kv_koepfe != 0 {
            return Err(ModellFehler::Masse(
                "Koepfe teilen sich nicht gleich auf die Gruppen",
            ));
        }
        if (einbettung / koepfe) % 2 != 0 {
            // RoPE dreht Paare (i, i + halbe) — eine ungerade Kopfweite
            // liess ein Element ungedreht uebrig, still und falsch.
            return Err(ModellFehler::Masse("Kopfweite ohne gleiches Paar"));
        }
        let umfang = match kopf.finden("tokenizer.ggml.tokens") {
            Some(Wert::Liste(l)) => l.len(),
            _ => return Err(ModellFehler::VokabelBreite),
        };
        let drehgrund = nach_fluss(kopf, "llama.rope.freq_base", 500_000.0)?;
        if drehgrund.is_nan() || drehgrund.is_infinite() || drehgrund <= 0.0 {
            return Err(ModellFehler::ZahlWert("llama.rope.freq_base"));
        }
        let mittel_rand = nach_fluss(kopf, "llama.attention.layer_norm_rms_epsilon", 1e-5)?;
        if mittel_rand.is_nan() || mittel_rand <= 0.0 {
            return Err(ModellFehler::ZahlWert(
                "llama.attention.layer_norm_rms_epsilon",
            ));
        }

        let mass = Mass {
            einbettung,
            schichten,
            koepfe,
            kv_koepfe,
            vorgelagert,
            umfang,
            kopf_weite: einbettung / koepfe,
        };

        // Die Stufen der Drehung: hochstens ein Drittel der Einbettung,
        // denn die halbe Kopfweite je Schicht zaehlt.
        let halbe = mass.kopf_weite / 2;
        let mut stufen = Vec::new();
        stufen
            .try_reserve(halbe)
            .map_err(|_| ModellFehler::Speicher("Stufen"))?;
        for j in 0..halbe {
            let zeiger = -2.0 * j as f32 / mass.kopf_weite as f32;
            stufen.push(
                potenz(drehgrund, zeiger).ok_or(ModellFehler::ZahlWert("llama.rope.freq_base"))?,
            );
        }
        let kopf_sqrt_kehr = 1.0
            / wurzel(mass.kopf_weite as f32).ok_or(ModellFehler::Masse("Kopfweite ohne Wurzel"))?;

        // --- Gewichte laden -------------------------------------------
        let embd = einbettung as u64;
        let kv = mass.kv_weite() as u64;
        let ffn = vorgelagert as u64;
        let vocab = umfang as u64;

        let einbettung_gw = ladet_matrix(kopf, bild, "token_embd.weight", embd, vocab)?;
        let ausgabe_gw = match_tensor(kopf, "output.weight")
            .map(|_| ladet_matrix(kopf, bild, "output.weight", embd, vocab))
            .transpose()?
            .unwrap_or_else(|| einbettung_gw.clone());
        let end_norm = ladet_reihe(kopf, bild, "output_norm.weight", embd)?;

        let mut norm_att = Vec::new();
        let mut norm_ffn = Vec::new();
        let mut frage = Vec::new();
        let mut schluessel = Vec::new();
        let mut wert = Vec::new();
        let mut antwort = Vec::new();
        let mut tor = Vec::new();
        let mut heben = Vec::new();
        let mut senken = Vec::new();
        for i in 0..schichten {
            norm_att.extend_from_slice(&ladet_reihe(
                kopf,
                bild,
                &format!("blk.{i}.attn_norm.weight"),
                embd,
            )?);
            norm_ffn.extend_from_slice(&ladet_reihe(
                kopf,
                bild,
                &format!("blk.{i}.ffn_norm.weight"),
                embd,
            )?);
            frage.extend_from_slice(&ladet_matrix(
                kopf,
                bild,
                &format!("blk.{i}.attn_q.weight"),
                embd,
                embd,
            )?);
            schluessel.extend_from_slice(&ladet_matrix(
                kopf,
                bild,
                &format!("blk.{i}.attn_k.weight"),
                embd,
                kv,
            )?);
            wert.extend_from_slice(&ladet_matrix(
                kopf,
                bild,
                &format!("blk.{i}.attn_v.weight"),
                embd,
                kv,
            )?);
            antwort.extend_from_slice(&ladet_matrix(
                kopf,
                bild,
                &format!("blk.{i}.attn_output.weight"),
                embd,
                embd,
            )?);
            tor.extend_from_slice(&ladet_matrix(
                kopf,
                bild,
                &format!("blk.{i}.ffn_gate.weight"),
                embd,
                ffn,
            )?);
            heben.extend_from_slice(&ladet_matrix(
                kopf,
                bild,
                &format!("blk.{i}.ffn_up.weight"),
                embd,
                ffn,
            )?);
            senken.extend_from_slice(&ladet_matrix(
                kopf,
                bild,
                &format!("blk.{i}.ffn_down.weight"),
                ffn,
                embd,
            )?);
        }

        Ok(Modell {
            stufen,
            kopf_sqrt_kehr,
            mittel_rand,
            einbettung: einbettung_gw,
            ausgabe: ausgabe_gw,
            end_norm,
            norm_att,
            norm_ffn,
            frage,
            schluessel,
            wert,
            antwort,
            tor,
            heben,
            senken,
            mass,
        })
    }

    /// Die geprueften Massen.
    pub fn masse(&self) -> &Mass {
        &self.mass
    }

    /// Ein frischer, leerer Schlauch fuer dieses Modell.
    pub fn schlauch(&self, kapazitaet: usize) -> Result<Schlauch, ModellFehler> {
        Schlauch::neu(&self.mass, kapazitaet)
    }

    /// Ein Token durch den ganzen Pfad: fuegt dem Schlauch eine
    /// Stellung hinzu und liefert die Logits ueber den Wortschatz.
    pub fn vorwaerts(&self, schlauch: &mut Schlauch, token: u32) -> Result<Vec<f32>, ModellFehler> {
        let m = &self.mass;
        if token as usize >= m.umfang {
            return Err(ModellFehler::TokenKappe { kennung: token });
        }
        // Der Schlauch muss zu DIESEM Modell passen — ein fremder
        // (anderes Mass, andere Schichten) wuerde die Scheibe
        // `copy_from_slice` zur Panik machen. Ein Blick auf die Laenge
        // genuegt, weil Schlauch::neu sie hart ausmisst.
        let erwartet = schlauch
            .kapazitaet
            .checked_mul(m.kv_weite())
            .and_then(|g| g.checked_mul(m.schichten))
            .ok_or(ModellFehler::Speicher("Schlauch-Mass"))?;
        if schlauch.schluessel.len() != erwartet || schlauch.wert.len() != erwartet {
            return Err(ModellFehler::Masse("Schlauch passt nicht zum Modell"));
        }
        let stellung = schlauch.fuellen;
        if stellung >= schlauch.kapazitaet {
            return Err(ModellFehler::SchlauchVoll {
                stellung,
                kapazitaet: schlauch.kapazitaet,
            });
        }
        let embd = m.einbettung;
        // Drehwinkel dieser Stellung — je halber Kopfweite ein Sinus und
        // Cosinus, fuer alle Schichten und Koepfe gleich.
        let halbe = m.kopf_weite / 2;
        let drehung = self.drehung(stellung as f32, halbe);

        let mut x = self.einbett_reihe(token);
        let mut h = vec![0.0f32; embd];
        let mut q = vec![0.0f32; embd];
        let mut k = vec![0.0f32; m.kv_weite()];
        let mut v = vec![0.0f32; m.kv_weite()];
        let mut satz = vec![0.0f32; embd];
        let mut u = vec![0.0f32; m.vorgelagert];
        let mut g = vec![0.0f32; m.vorgelagert];
        let mut scores = vec![0.0f32; stellung + 1];

        let gruppen = m.koepfe / m.kv_koepfe;
        for s in 0..m.schichten {
            // 1. Norm → Fragen, Schluessel, Werte.
            mittel_rms(&x, self.schicht_norm_att(s), self.mittel_rand, &mut h);
            zeilen_prod(
                &self.frage[s * embd * embd..(s + 1) * embd * embd],
                embd,
                embd,
                &h,
                &mut q,
            );
            zeilen_prod(
                &self.schluessel[s * m.kv_weite() * embd..(s + 1) * m.kv_weite() * embd],
                m.kv_weite(),
                embd,
                &h,
                &mut k,
            );
            zeilen_prod(
                &self.wert[s * m.kv_weite() * embd..(s + 1) * m.kv_weite() * embd],
                m.kv_weite(),
                embd,
                &h,
                &mut v,
            );
            // 2. Drehung (RoPE) an Frage und Schluessel.
            drehe(&mut q, halbe, &drehung);
            drehe(&mut k, halbe, &drehung);
            // 3. In den Schlauch schreiben.
            let fenster = m.kv_weite();
            let grund = s * schlauch.kapazitaet * fenster + stellung * fenster;
            schlauch.schluessel[grund..grund + fenster].copy_from_slice(&k);
            schlauch.wert[grund..grund + fenster].copy_from_slice(&v);
            // 4. Attention ueber alle bisherigen Stellungen.
            for kopf in 0..m.koepfe {
                let frage_k = &q[kopf * m.kopf_weite..(kopf + 1) * m.kopf_weite];
                let kv_kopf = kopf / gruppen;
                for (t, wertung) in scores.iter_mut().enumerate() {
                    let grund_t =
                        s * schlauch.kapazitaet * fenster + t * fenster + kv_kopf * m.kopf_weite;
                    *wertung = malnahme(
                        frage_k,
                        &schlauch.schluessel[grund_t..grund_t + m.kopf_weite],
                    ) * self.kopf_sqrt_kehr;
                }
                weichmax(&mut scores);
                for (i, wertanteil) in scores.iter().enumerate() {
                    let grund_t =
                        s * schlauch.kapazitaet * fenster + i * fenster + kv_kopf * m.kopf_weite;
                    let anteil = *wertanteil;
                    let quelle = &schlauch.wert[grund_t..grund_t + m.kopf_weite];
                    let ziel = &mut satz[kopf * m.kopf_weite..(kopf + 1) * m.kopf_weite];
                    for (z, w) in ziel.iter_mut().zip(quelle) {
                        *z += anteil * *w;
                    }
                }
            }
            // 5. Antwort-Matrix, Restadder.
            let mut ausgang = vec![0.0f32; embd];
            zeilen_prod(
                &self.antwort[s * embd * embd..(s + 1) * embd * embd],
                embd,
                embd,
                &satz,
                &mut ausgang,
            );
            for (x, a) in x.iter_mut().zip(&ausgang) {
                *x += *a;
            }
            // 6. Vorgelagert: SwiGLU.
            mittel_rms(&x, self.schicht_norm_ffn(s), self.mittel_rand, &mut h);
            let f = m.vorgelagert;
            zeilen_prod(
                &self.tor[s * f * embd..(s + 1) * f * embd],
                f,
                embd,
                &h,
                &mut g,
            );
            zeilen_prod(
                &self.heben[s * f * embd..(s + 1) * f * embd],
                f,
                embd,
                &h,
                &mut u,
            );
            for (g, u) in g.iter_mut().zip(&u) {
                *g = silu(*g) * *u;
            }
            zeilen_prod(
                &self.senken[s * embd * f..(s + 1) * embd * f],
                embd,
                f,
                &g,
                &mut ausgang,
            );
            for (x, a) in x.iter_mut().zip(&ausgang) {
                *x += *a;
            }
            // Die Antwort-Saetze der Attention werden je Stellung
            // neu begonnen.
            for z in satz.iter_mut() {
                *z = 0.0;
            }
        }
        schlauch.fuellen += 1;

        // 7. Endnorm und Ausgabe-Kopf.
        mittel_rms(&x, &self.end_norm, self.mittel_rand, &mut h);
        let mut logits = Vec::new();
        logits
            .try_reserve(m.umfang)
            .map_err(|_| ModellFehler::Speicher("Logits"))?;
        logits.resize(m.umfang, 0.0);
        zeilen_prod(&self.ausgabe, m.umfang, embd, &h, &mut logits);
        Ok(logits)
    }

    /// Sinus und Cosinus je Stufe fuer diese Stellung.
    fn drehung(&self, stellung: f32, halbe: usize) -> Vec<(f32, f32)> {
        let mut drehung = vec![(0.0f32, 0.0f32); halbe];
        for ((sinus, kosinus), stufe) in drehung.iter_mut().zip(&self.stufen) {
            let (s, c) = sin_cos(stellung * *stufe);
            *sinus = s;
            *kosinus = c;
        }
        drehung
    }

    fn einbett_reihe(&self, token: u32) -> Vec<f32> {
        let embd = self.mass.einbettung;
        let anfang = token as usize * embd;
        self.einbettung[anfang..anfang + embd].to_vec()
    }

    fn schicht_norm_att(&self, s: usize) -> &[f32] {
        let e = self.mass.einbettung;
        &self.norm_att[s * e..(s + 1) * e]
    }

    fn schicht_norm_ffn(&self, s: usize) -> &[f32] {
        let e = self.mass.einbettung;
        &self.norm_ffn[s * e..(s + 1) * e]
    }

    // ---- Compute-Schiene (M5-2) ------------------------------------------

    /// Die Schiene auf der Maschine aufrichten: alle Puffer anlegen und
    /// die Gewichte, Einbettung, Ausgabe und Stufen uebergeben. Der
    /// Schlauch lebt dabei in den Maschine-Puffern, unabhaengig vom
    /// Rust-`Schlauch` — so ist die Schiene eine zweite Maschine, nicht
    /// der direkte Pfad im Kostuem.
    pub fn schiene(
        &self,
        rechner: &mut dyn Rechner,
        kapazitaet: usize,
    ) -> Result<Schlauchwerk, RechnerFehler> {
        let m = &self.mass;
        let e = m.einbettung;
        let s = m.schichten;
        let kvw = m.kv_weite();
        let f = m.vorgelagert;
        let halbe = m.kopf_weite / 2;
        if kapazitaet == 0 {
            return Err(RechnerFehler::Masse("Schlauch ohne Stellung"));
        }
        let masse =
            |a: usize, b: usize| a.checked_mul(b).ok_or(RechnerFehler::Masse("Puffer-Mass"));
        let masse3 = |a: usize, b: usize, c: usize| {
            a.checked_mul(b)
                .and_then(|g| g.checked_mul(c))
                .ok_or(RechnerFehler::Masse("Puffer-Mass"))
        };
        let fenster = masse3(kapazitaet, kvw, s)?;
        let plan = SchienenPlan {
            einbettung: rechner.puffer_anlegen(masse(m.umfang, e)?)?,
            end_norm: rechner.puffer_anlegen(e)?,
            ausgabe: rechner.puffer_anlegen(masse(m.umfang, e)?)?,
            stufen: rechner.puffer_anlegen(halbe)?,
            norm_att: rechner.puffer_anlegen(masse(s, e)?)?,
            norm_ffn: rechner.puffer_anlegen(masse(s, e)?)?,
            frage: rechner.puffer_anlegen(masse3(s, e, e)?)?,
            schluessel: rechner.puffer_anlegen(masse3(s, kvw, e)?)?,
            wert: rechner.puffer_anlegen(masse3(s, kvw, e)?)?,
            antwort: rechner.puffer_anlegen(masse3(s, e, e)?)?,
            tor: rechner.puffer_anlegen(masse3(s, f, e)?)?,
            heben: rechner.puffer_anlegen(masse3(s, f, e)?)?,
            senken: rechner.puffer_anlegen(masse3(s, e, f)?)?,
            schlauch_k: rechner.puffer_anlegen(fenster)?,
            schlauch_v: rechner.puffer_anlegen(fenster)?,
            x: rechner.puffer_anlegen(e)?,
            h: rechner.puffer_anlegen(e)?,
            q: rechner.puffer_anlegen(e)?,
            k: rechner.puffer_anlegen(kvw)?,
            v: rechner.puffer_anlegen(kvw)?,
            satz: rechner.puffer_anlegen(e)?,
            u: rechner.puffer_anlegen(f)?,
            g: rechner.puffer_anlegen(f)?,
            scores: rechner.puffer_anlegen(kapazitaet)?,
            drehung: rechner.puffer_anlegen(masse(halbe, 2)?)?,
            ausgang: rechner.puffer_anlegen(e)?,
            logits: rechner.puffer_anlegen(m.umfang)?,
        };
        rechner.uebergeben(plan.einbettung, 0, &self.einbettung)?;
        rechner.uebergeben(plan.end_norm, 0, &self.end_norm)?;
        rechner.uebergeben(plan.ausgabe, 0, &self.ausgabe)?;
        rechner.uebergeben(plan.stufen, 0, &self.stufen)?;
        rechner.uebergeben(plan.norm_att, 0, &self.norm_att)?;
        rechner.uebergeben(plan.norm_ffn, 0, &self.norm_ffn)?;
        rechner.uebergeben(plan.frage, 0, &self.frage)?;
        rechner.uebergeben(plan.schluessel, 0, &self.schluessel)?;
        rechner.uebergeben(plan.wert, 0, &self.wert)?;
        rechner.uebergeben(plan.antwort, 0, &self.antwort)?;
        rechner.uebergeben(plan.tor, 0, &self.tor)?;
        rechner.uebergeben(plan.heben, 0, &self.heben)?;
        rechner.uebergeben(plan.senken, 0, &self.senken)?;
        Ok(Schlauchwerk {
            plan,
            fuellen: 0,
            kapazitaet,
        })
    }

    /// Ein Token ueber die Schiene: einen Zug aus Befehlen bauen, von der
    /// Maschine ausfuehren und die Logits zuruecklesen. Jeder Befehl
    /// trifft genau denselben Rechen- und Ordnungsschritt wie der direkte
    /// Pfad, darum muss die Gleichheit am Bit halten. Der Fuellstand
    /// rueckt nur bei Erfolg vor.
    pub fn schiene_vorwaerts(
        &self,
        werk: &mut Schlauchwerk,
        rechner: &mut dyn Rechner,
        token: u32,
    ) -> Result<Vec<f32>, RechnerFehler> {
        let m = &self.mass;
        let e = m.einbettung;
        let kvw = m.kv_weite();
        let f = m.vorgelagert;
        let kw = m.kopf_weite;
        let halbe = kw / 2;
        let kap = werk.kapazitaet;
        if token as usize >= m.umfang {
            return Err(RechnerFehler::Masse("Token ueber dem Wortschatz"));
        }
        let stellung = werk.fuellen;
        if stellung >= kap {
            return Err(RechnerFehler::Masse("Schlauch voll"));
        }
        let p = &werk.plan;
        let gruppen = m.koepfe / m.kv_koepfe;
        // Obergrenze der Zug-Laenge: 2 Kopf-Befehle, je Schicht 17
        // feste plus koepfe * (stellung + 3), am Ende 3 — vorab
        // geprueft und reserviert, damit kein push die Maschine
        // ueberrumpelt.
        let zug_laenge = (stellung + 3)
            .checked_mul(m.koepfe)
            .and_then(|g| g.checked_add(17))
            .and_then(|g| g.checked_mul(m.schichten))
            .and_then(|g| g.checked_add(5))
            .ok_or(RechnerFehler::Masse("Zug-Laenge uebersteigt"))?;
        let mut zug: Vec<Befehl> = Vec::new();
        zug.try_reserve(zug_laenge)
            .map_err(|_| RechnerFehler::Speicher)?;
        zug.push(Befehl::Kopieren {
            quelle: p.einbettung,
            quelle_ab: token as usize * e,
            laenge: e,
            ziel: p.x,
            ziel_ab: 0,
        });
        zug.push(Befehl::Drehung {
            stellung: stellung as f32,
            stufen: p.stufen,
            anzahl: halbe,
            ziel: p.drehung,
        });
        for s in 0..m.schichten {
            zug.push(Befehl::MittelRms {
                x: p.x,
                gewicht: p.norm_att,
                gewicht_ab: s * e,
                laenge: e,
                rand: self.mittel_rand,
                ziel: p.h,
            });
            zug.push(Befehl::ZeilenProdukt {
                matte: p.frage,
                matte_ab: s * e * e,
                zeilen: e,
                spalten: e,
                x: p.h,
                x_ab: 0,
                ziel: p.q,
            });
            zug.push(Befehl::ZeilenProdukt {
                matte: p.schluessel,
                matte_ab: s * kvw * e,
                zeilen: kvw,
                spalten: e,
                x: p.h,
                x_ab: 0,
                ziel: p.k,
            });
            zug.push(Befehl::ZeilenProdukt {
                matte: p.wert,
                matte_ab: s * kvw * e,
                zeilen: kvw,
                spalten: e,
                x: p.h,
                x_ab: 0,
                ziel: p.v,
            });
            zug.push(Befehl::Drehe {
                werte: p.q,
                ab: 0,
                laenge: e,
                halbe,
                drehung: p.drehung,
                ziel: p.q,
            });
            zug.push(Befehl::Drehe {
                werte: p.k,
                ab: 0,
                laenge: kvw,
                halbe,
                drehung: p.drehung,
                ziel: p.k,
            });
            let grund = s * kap * kvw + stellung * kvw;
            zug.push(Befehl::Kopieren {
                quelle: p.k,
                quelle_ab: 0,
                laenge: kvw,
                ziel: p.schlauch_k,
                ziel_ab: grund,
            });
            zug.push(Befehl::Kopieren {
                quelle: p.v,
                quelle_ab: 0,
                laenge: kvw,
                ziel: p.schlauch_v,
                ziel_ab: grund,
            });
            for kopf in 0..m.koepfe {
                let kv_kopf = kopf / gruppen;
                let win_ab = s * kap * kvw + kv_kopf * kw;
                zug.push(Befehl::ZeigerFenster {
                    matte: p.schlauch_k,
                    matte_ab: win_ab,
                    schritt: kvw,
                    zeilen: stellung + 1,
                    spalten: kw,
                    x: p.q,
                    x_ab: kopf * kw,
                    kehr: self.kopf_sqrt_kehr,
                    ziel: p.scores,
                });
                zug.push(Befehl::Weichmax {
                    werte: p.scores,
                    ab: 0,
                    laenge: stellung + 1,
                });
                for t in 0..=stellung {
                    zug.push(Befehl::AnteilAdd {
                        quelle: p.schlauch_v,
                        quelle_ab: s * kap * kvw + t * kvw + kv_kopf * kw,
                        kehr_aus: p.scores,
                        kehr_ab: t,
                        laenge: kw,
                        ziel: p.satz,
                        ziel_ab: kopf * kw,
                    });
                }
            }
            zug.push(Befehl::ZeilenProdukt {
                matte: p.antwort,
                matte_ab: s * e * e,
                zeilen: e,
                spalten: e,
                x: p.satz,
                x_ab: 0,
                ziel: p.ausgang,
            });
            zug.push(Befehl::Addier {
                quelle: p.ausgang,
                ab: 0,
                laenge: e,
                ziel: p.x,
                ziel_ab: 0,
            });
            zug.push(Befehl::MittelRms {
                x: p.x,
                gewicht: p.norm_ffn,
                gewicht_ab: s * e,
                laenge: e,
                rand: self.mittel_rand,
                ziel: p.h,
            });
            zug.push(Befehl::ZeilenProdukt {
                matte: p.tor,
                matte_ab: s * f * e,
                zeilen: f,
                spalten: e,
                x: p.h,
                x_ab: 0,
                ziel: p.g,
            });
            zug.push(Befehl::ZeilenProdukt {
                matte: p.heben,
                matte_ab: s * f * e,
                zeilen: f,
                spalten: e,
                x: p.h,
                x_ab: 0,
                ziel: p.u,
            });
            zug.push(Befehl::SwiGlu {
                tor: p.g,
                heben: p.u,
                laenge: f,
                ziel: p.g,
            });
            zug.push(Befehl::ZeilenProdukt {
                matte: p.senken,
                matte_ab: s * e * f,
                zeilen: e,
                spalten: f,
                x: p.g,
                x_ab: 0,
                ziel: p.ausgang,
            });
            zug.push(Befehl::Addier {
                quelle: p.ausgang,
                ab: 0,
                laenge: e,
                ziel: p.x,
                ziel_ab: 0,
            });
            zug.push(Befehl::Leeren {
                puffer: p.satz,
                ab: 0,
                laenge: e,
            });
        }
        zug.push(Befehl::MittelRms {
            x: p.x,
            gewicht: p.end_norm,
            gewicht_ab: 0,
            laenge: e,
            rand: self.mittel_rand,
            ziel: p.h,
        });
        zug.push(Befehl::ZeilenProdukt {
            matte: p.ausgabe,
            matte_ab: 0,
            zeilen: m.umfang,
            spalten: e,
            x: p.h,
            x_ab: 0,
            ziel: p.logits,
        });
        zug.push(Befehl::Warten);
        rechner.ausfuehren(&zug)?;
        let logits = rechner.ruecklesen(p.logits, m.umfang)?;
        werk.fuellen += 1;
        Ok(logits)
    }
}

/// Fließ-Metadatum mit Sitte als Ersatz; falsche Art ist ein Fehler.
fn nach_fluss(kopf: &Kopf, schluessel: &'static str, sitte: f32) -> Result<f32, ModellFehler> {
    match kopf.finden(schluessel) {
        None => Ok(sitte),
        Some(Wert::F32(x)) => Ok(*x),
        Some(Wert::F64(x)) => Ok(*x as f32),
        Some(_) => Err(ModellFehler::ZahlWert(schluessel)),
    }
}

fn match_tensor<'k>(kopf: &'k Kopf, name: &str) -> Option<&'k TensorInfo> {
    kopf.tensoren.iter().find(|t| t.name == name)
}

fn tensor_erwartet<'k>(kopf: &'k Kopf, name: &str) -> Result<&'k TensorInfo, ModellFehler> {
    match_tensor(kopf, name).ok_or_else(|| ModellFehler::TensorFehlt(name.to_string()))
}

/// Pruefe Form und Datenlage, entpacke die ganze Matrix in F32.
fn ladet_matrix(
    kopf: &Kopf,
    bild: &[u8],
    name: &str,
    spalten: u64,
    zeilen: u64,
) -> Result<Vec<f32>, ModellFehler> {
    let info = tensor_erwartet(kopf, name)?;
    if info.form.len() != 2 || info.form[0] != spalten || info.form[1] != zeilen {
        return Err(ModellFehler::TensorForm {
            name: name.to_string(),
            erwartet: [spalten, zeilen],
            gefunden: info.form.clone(),
        });
    }
    ladet_daten(kopf, bild, info, spalten, zeilen)
}

/// Pruefe Form und Datenlage, entpacke eine einzelne Reihe.
fn ladet_reihe(
    kopf: &Kopf,
    bild: &[u8],
    name: &str,
    laenge: u64,
) -> Result<Vec<f32>, ModellFehler> {
    let info = tensor_erwartet(kopf, name)?;
    if info.form.len() != 1 || info.form[0] != laenge {
        return Err(ModellFehler::TensorForm {
            name: name.to_string(),
            erwartet: [laenge, 0],
            gefunden: info.form.clone(),
        });
    }
    ladet_daten(kopf, bild, info, laenge, 1)
}

/// Der eigentliche Weg: Elementzahl, Blockpassung, Dateigrenze, Entpacken.
fn ladet_daten(
    kopf: &Kopf,
    bild: &[u8],
    info: &TensorInfo,
    spalten: u64,
    zeilen: u64,
) -> Result<Vec<f32>, ModellFehler> {
    let name = info.name.clone();
    let elemente = spalten
        .checked_mul(zeilen)
        .ok_or_else(|| ModellFehler::TensorDaten { name: name.clone() })?;
    if elemente_pro_block(info.typ).is_none() {
        return Err(ModellFehler::TensorGesperrt {
            name,
            typ: info.typ,
        });
    }
    let byte = reihen_byte(info.typ, elemente)
        .ok_or_else(|| ModellFehler::TensorDaten { name: name.clone() })?;
    let anfang = kopf
        .daten_anfang
        .checked_add(
            usize::try_from(info.abweichung)
                .map_err(|_| ModellFehler::TensorDaten { name: name.clone() })?,
        )
        .ok_or_else(|| ModellFehler::TensorDaten { name: name.clone() })?;
    let ende = anfang
        .checked_add(
            usize::try_from(byte).map_err(|_| ModellFehler::TensorDaten { name: name.clone() })?,
        )
        .ok_or_else(|| ModellFehler::TensorDaten { name: name.clone() })?;
    if ende > bild.len() {
        return Err(ModellFehler::TensorDaten { name: name.clone() });
    }
    let elemente =
        usize::try_from(elemente).map_err(|_| ModellFehler::TensorDaten { name: name.clone() })?;
    // Die Elementzahl ist durch die Dateigrenze gedeckelt (siehe
    // reihen_byte-Pruefung oben) — die Teilung bleibt damit am Bild
    // selbst haengen, nie an einer erlogenen Zahl.
    reihe_entpacken(&bild[anfang..ende], info.typ, elemente).map_err(|grund| match grund {
        crate::quanten::QuantenFehler::BlockformatGesperrt(typ) => ModellFehler::TensorGesperrt {
            name: name.clone(),
            typ,
        },
        _ => ModellFehler::TensorDaten { name: name.clone() },
    })
}

/// Mittelung nach llama-Sitte: y = x · rsqrt(mean(x²) + rand) · gewicht.
/// Die Quadrate sumsieren links nach rechts — feste Ordnung, festes
/// Ergebnis.
pub(crate) fn mittel_rms(x: &[f32], gewicht: &[f32], rand: f32, ziel: &mut [f32]) {
    let mut summe = 0.0f32;
    for w in x {
        summe += *w * *w;
    }
    let mittel = summe / x.len() as f32;
    let kehr = match wurzel(mittel + rand) {
        Some(w) if w != 0.0 => 1.0 / w,
        _ => 0.0,
    };
    for ((z, w), g) in ziel.iter_mut().zip(x).zip(gewicht) {
        *z = *w * kehr * *g;
    }
}

/// Matrix (zeilen Reihen zu spalten Spalten, zeilenweise) mal Vektor.
pub(crate) fn zeilen_prod(mat: &[f32], zeilen: usize, spalten: usize, x: &[f32], ziel: &mut [f32]) {
    for (z, reihe) in ziel.iter_mut().zip(mat.chunks_exact(spalten).take(zeilen)) {
        *z = malnahme(reihe, x);
    }
}

/// Skalarprodukt in fester Ordnung.
pub(crate) fn malnahme(a: &[f32], b: &[f32]) -> f32 {
    let mut summe = 0.0f32;
    for (x, y) in a.iter().zip(b) {
        summe += *x * *y;
    }
    summe
}

/// Weichmax in place: groester Abzug, e-Reihe, Normierung — feste
/// Ordnung, kein Panic. Eine unendliche Spitze dreht die Unendlichen
/// zu NaN (inf minus inf) und den Rest zu Null; ein NaN ueberlebt als
/// NaN — die Sammelung bleibt in jedem Fall stehen.
pub(crate) fn weichmax(scores: &mut [f32]) {
    let mut spitze = scores[0];
    for s in &scores[1..] {
        if *s > spitze {
            spitze = *s;
        }
    }
    let mut summe = 0.0f32;
    for s in scores.iter_mut() {
        *s = hoch_e(*s - spitze);
        summe += *s;
    }
    let kehr = if summe > 0.0 && summe.is_finite() {
        1.0 / summe
    } else {
        0.0
    };
    for s in scores.iter_mut() {
        *s *= kehr;
    }
}

/// Stille Tuer: x / (1 + e^-x).
pub(crate) fn silu(x: f32) -> f32 {
    x / (1.0 + hoch_e(-x))
}

/// RoPE ueber `rotate_half`: je Kopfpaar (i, i + halbe) drehen.
pub(crate) fn drehe(werte: &mut [f32], halbe: usize, drehung: &[(f32, f32)]) {
    for kopf in werte.chunks_mut(halbe * 2) {
        for (j, (sinus, kosinus)) in drehung.iter().enumerate() {
            let vorne = kopf[j];
            let hinten = kopf[j + halbe];
            kopf[j] = vorne * *kosinus - hinten * *sinus;
            kopf[j + halbe] = vorne * *sinus + hinten * *kosinus;
        }
    }
}
