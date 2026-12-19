//! Stueckler und Zaehler (M4-3) — Text hin, Token zurueck.
//!
//! Ross liest die Vokabel aus den GGUF-Metadaten (`tokenizer.ggml.*`)
//! und zerlegt Text ohne Regex-Engine: ein handgeschriebener endlicher
//! Automat nach llama-Sitte — Woerter aneinandergeschrieben, Ziffern in
//! Dreiergruppen, Hanzeichen und Satzzeichen einzeln, vorangesetzter
//! Raum als `▁`-Rasterschiene. Gezahlt wird mit **laengstem Treffer** in
//! einem Byte-Trie; passt kein Wort, sprechen die Byte-Fallback-Kuerzel
//! `<0xNN>` fuer jedes einzelne Byte — damit bleibt der Weg hin und
//! zurueck verlustfrei, wo die Vokabel das hergibt.
//!
//! Ross fuehrt kein Merge-BPE mit Vorranglisten: derselbe Wortschatz,
//! andere Taktik. Der Vertrag ist nicht die Byte-genau-gleiche Tokenfolge
//! wie bei llama, sondern **Verlustfreiheit, Determinismus und
//! Panikfreiheit** — jede Fehlstelle ein benannter Fehler.
//!
//! Die Bau-regel der `token_type`-Ziffern nach GGUF-Sitte:
//! 1 normal, 2 unbekannt, 3 Steuer, 4 nutzergemacht, 5 ungenutzt,
//! 6 Byte. Steuer-, Nutzer- und eingefuegte Stuecke (`added_tokens`)
//! gewinnen immer — sie werden an jeder Zeichengrenze zuerst gesucht.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::gguf::{Kopf, Wert};

/// Halbblock-Unterstrich: Rasterschiene vor einem Wort (llama-Sitte).
pub const RASTER: &str = "▁";

const SCHLUESSEL_TOKENS: &str = "tokenizer.ggml.tokens";
const SCHLUESSEL_PUNKTE: &str = "tokenizer.ggml.scores";
const SCHLUESSEL_TYPEN: &str = "tokenizer.ggml.token_type";
const SCHLUESSEL_EINGEFUEGT: &str = "tokenizer.ggml.added_tokens";
const SCHLUESSEL_EOS: &str = "tokenizer.ggml.eos_token_id";

// GGUF-typische Ziffern fuer die Token-Art. Die 5 (ungenutzt) faellt
// mit der normalen Behandlung mit — ungenutzte Tokens koennen gelesen,
// werden aber nie gezielt erzeugt.
const T_NORMAL: u8 = 1;
const T_UNBEKANNT: u8 = 2;
const T_STEUER: u8 = 3;
const T_NUTZER: u8 = 4;
const T_BYTE: u8 = 6;

/// Ersetzungszeichen fuer unlesbare Token-Stellen (U+FFFD).
const ERSATZ: &str = "\u{FFFD}";

/// Warum sich aus den Metadaten keine Vokabel bauen laesst.
#[derive(PartialEq, Eq, Debug)]
pub enum Vokabelfehler {
    /// Die Token-Liste fehlt, ist leer oder keine Liste.
    VokabelFehlt,
    /// Ein Token-Eintrag ist keine Zeichenkette.
    VokabelElement,
    /// Die Punktzahlen (`scores`) fehlen — llama-polierte Bilder haben sie.
    PunktzahlFehlt,
    /// Eine Punktzahl ist keine Fließzahl.
    PunktElement,
    /// Ein Typwert ist keine Zahl.
    TypElement,
    /// Ein Typwert liegt außerhalb der GGUF-Skala 1..=6.
    TypWert(i64),
    /// Ein wertvolles Stueck (`added_tokens`) steht nicht in der Vokabel.
    EingefuegtFehlt,
    /// Ein Schluessel ist da, aber nicht als Liste.
    FalscheArt { schlussel: &'static str },
    /// Die Abschiedskennung (`eos_token_id`) ist keine tragfaehige Zahl
    /// (negativ oder jenseits des u32-Kennungsraums).
    EosWert(i64),
    /// Zwei Listen, die gleich lang sein mussten, sind es nicht.
    Breite {
        schlussel: &'static str,
        erwartet: usize,
        gefunden: usize,
    },
}

/// Warum ein Text nicht gezählt werden kann.
#[derive(PartialEq, Eq, Debug)]
pub enum KodeFehler {
    /// Kein Wort und kein Byte-Fallback deckt dieses Byte — der Text
    /// waere auf halber Wegstrecke verloren. Ross sagt es lieber, als
    /// still ein `unk` einzulegen.
    Unerreichbar(u8),
}

/// Was ein Token beim Zurueckwandeln in Text einbringt.
enum Entziffer {
    /// Wortbytes; die Rasterschiene ist schon in Leerlauf umgeschrieben.
    Wort(Vec<u8>),
    /// Byte-Fallback-Kuerzel: genau dieses Byte.
    Byte(u8),
    /// Trägt nichts bei (unbekanntes oder unvollstaendiges Token).
    Nichts,
}

/// Ein Trie-Knoten ueber Bytes; der Index im Vec ist die Stelle.
struct Aste {
    kinder: Vec<(u8, usize)>,
    /// Token-Kennung, wenn hier ein Wort endet.
    wort: Option<u32>,
}

/// Byte-Trie aller gewoehnlichen Woerter — laengster Treffer von einer
/// Stelle aus, in Wortlaenge-Zeit.
struct Trie {
    knoten: Vec<Aste>,
}

impl Trie {
    fn neu() -> Trie {
        Trie {
            knoten: vec![Aste {
                kinder: Vec::new(),
                wort: None,
            }],
        }
    }

    /// Leere Woerter werden nicht eingefuegt — ein Treffer der Laenge
    /// 0 waere eine Endlosschleife im Zahlwerks.
    fn fuegen(&mut self, wort: &[u8], kennung: u32) {
        if wort.is_empty() {
            return;
        }
        let mut stelle = 0usize;
        for &b in wort {
            let bekannt = self.knoten[stelle]
                .kinder
                .iter()
                .find(|(k, _)| *k == b)
                .map(|(_, z)| *z);
            stelle = match bekannt {
                Some(z) => z,
                None => {
                    self.knoten.push(Aste {
                        kinder: Vec::new(),
                        wort: None,
                    });
                    let neu = self.knoten.len() - 1;
                    self.knoten[stelle].kinder.push((b, neu));
                    neu
                }
            };
        }
        if self.knoten[stelle].wort.is_none() {
            self.knoten[stelle].wort = Some(kennung);
        }
    }

    /// Laengster Worttreffer ab `von`; liefert (Laenge in Bytes, Kennung).
    fn langster(&self, text: &[u8], von: usize) -> Option<(usize, u32)> {
        let mut stelle = 0usize;
        let mut treff = None;
        let mut i = von;
        while i < text.len() {
            let b = text[i];
            let weiter = self.knoten[stelle].kinder.iter().find(|(k, _)| *k == b);
            match weiter {
                Some((_, z)) => {
                    stelle = *z;
                    if let Some(id) = self.knoten[stelle].wort {
                        treff = Some((i + 1 - von, id));
                    }
                    i += 1;
                }
                None => break,
            }
        }
        treff
    }
}

/// Die Vokabel eines Modells: Woerter, Arten, Trie, Vorzugsstuecke und
/// Byte-Fallback. Gebaut aus einem gelesenen Kopf, danach unveraenderlich.
pub struct Vokabel {
    worter: Vec<String>,
    punkte: Vec<f32>,
    entziffer: Vec<Entziffer>,
    /// Saemtliche Tokens, deren Wort mit der Rasterschiene beginnt —
    /// ihr fuehrendes Leerzeichen faellt beim Entgeben einmal weg.
    vom_raster: Vec<bool>,
    trie: Trie,
    /// Steuer-, Nutzer- und eingefuegte Stuecke, laengste zuerst, bei
    /// gleicher Laenge nach Kennung — damit die Wahl festgelegt ist.
    vorzug: Vec<(Vec<u8>, u32)>,
    byte_fallback: [Option<u32>; 256],
    /// Die Abschiedskennung (`tokenizer.ggml.eos_token_id`), wenn das
    /// Bild sie nennt — die Schleife (M4-5) endet an diesem Token.
    eos: Option<u32>,
}

/// Klasse eines Zeichens fuer den Stueckel-Automaten.
#[derive(PartialEq, Eq)]
enum Art {
    Leeraum,
    Absatz,
    Buchstabe,
    Ziffer,
    Han,
    Satz,
}

fn ist_han(c: char) -> bool {
    let k = c as u32;
    (0x2E80..=0x9FFF).contains(&k)
        || (0xAC00..=0xD7AF).contains(&k)
        || (0xF900..=0xFAFF).contains(&k)
}

fn art(c: char) -> Art {
    if c == ' ' {
        Art::Leeraum
    } else if ist_han(c) {
        Art::Han
    } else if c.is_whitespace() {
        Art::Absatz
    } else if c.is_alphabetic() {
        Art::Buchstabe
    } else if c.is_numeric() {
        Art::Ziffer
    } else {
        Art::Satz
    }
}

impl Vokabel {
    /// Vokabel aus den GGUF-Metadaten bauen. Streng wie der Leser:
    /// jeder Widerspruch in den Listen ist ein benannter Fehler.
    pub fn aus_kopf(kopf: &Kopf) -> Result<Vokabel, Vokabelfehler> {
        // 1. Die Woerter — Pflicht, gleichartig, nicht leer.
        let elemente = match kopf.finden(SCHLUESSEL_TOKENS) {
            None => return Err(Vokabelfehler::VokabelFehlt),
            Some(Wert::Liste(l)) if !l.is_empty() => l,
            Some(_) => return Err(Vokabelfehler::VokabelFehlt),
        };
        let mut worter: Vec<String> = Vec::new();
        for e in elemente {
            match e {
                Wert::Text(t) => worter.push(t.clone()),
                _ => return Err(Vokabelfehler::VokabelElement),
            }
        }
        let umfang = worter.len();

        // 2. Die Punktzahlen — Pflicht und gleich lang (llama schreibt
        //    sie zu jedem Token; ein Bild ohne sie ist unvollstaendig).
        let punkte = match kopf.finden(SCHLUESSEL_PUNKTE) {
            None => return Err(Vokabelfehler::PunktzahlFehlt),
            Some(Wert::Liste(l)) => l,
            Some(_) => {
                return Err(Vokabelfehler::FalscheArt {
                    schlussel: SCHLUESSEL_PUNKTE,
                })
            }
        };
        if punkte.len() != umfang {
            return Err(Vokabelfehler::Breite {
                schlussel: SCHLUESSEL_PUNKTE,
                erwartet: umfang,
                gefunden: punkte.len(),
            });
        }
        let mut punkte_v: Vec<f32> = Vec::new();
        for p in punkte {
            punkte_v.push(match p {
                Wert::F32(x) => *x,
                Wert::F64(x) => *x as f32,
                _ => return Err(Vokabelfehler::PunktElement),
            });
        }

        // 3. Die Arten — optional; ohne sie gilt jedes Token als normal.
        let mut typen: Vec<u8> = vec![T_NORMAL; umfang];
        if let Some(arten) = kopf.finden(SCHLUESSEL_TYPEN) {
            let arten = match arten {
                Wert::Liste(l) => l,
                _ => {
                    return Err(Vokabelfehler::FalscheArt {
                        schlussel: SCHLUESSEL_TYPEN,
                    })
                }
            };
            if arten.len() != umfang {
                return Err(Vokabelfehler::Breite {
                    schlussel: SCHLUESSEL_TYPEN,
                    erwartet: umfang,
                    gefunden: arten.len(),
                });
            }
            for (z, a) in arten.iter().enumerate() {
                let wert = match a {
                    Wert::U8(v) => i64::from(*v),
                    Wert::I8(v) => i64::from(*v),
                    Wert::U16(v) => i64::from(*v),
                    Wert::I16(v) => i64::from(*v),
                    Wert::U32(v) => i64::from(*v),
                    Wert::I32(v) => i64::from(*v),
                    Wert::U64(v) => i64::try_from(*v).unwrap_or(i64::MAX),
                    Wert::I64(v) => *v,
                    _ => return Err(Vokabelfehler::TypElement),
                };
                if !(1..=6).contains(&wert) {
                    return Err(Vokabelfehler::TypWert(wert));
                }
                typen[z] = wert as u8;
            }
        }

        // 4. Die wertvollen Stuecke — Pflicht zur Mitgliedschaft.
        let eine_eigene: Vec<String> = match kopf.finden(SCHLUESSEL_EINGEFUEGT) {
            None => Vec::new(),
            Some(Wert::Liste(l)) => {
                let mut v = Vec::new();
                for e in l {
                    match e {
                        Wert::Text(t) => v.push(t.clone()),
                        _ => return Err(Vokabelfehler::VokabelElement),
                    }
                }
                v
            }
            Some(_) => {
                return Err(Vokabelfehler::FalscheArt {
                    schlussel: SCHLUESSEL_EINGEFUEGT,
                })
            }
        };

        // 5. Trie, Vorzug und Byte-Fallback — je einmal, festgezurrt.
        let raster_bytes = RASTER.as_bytes();
        let mut trie = Trie::neu();
        let mut vorzug: Vec<(Vec<u8>, u32)> = Vec::new();
        let mut byte_fallback: [Option<u32>; 256] = core::array::from_fn(|_| None);
        let mut entziffer: Vec<Entziffer> = Vec::new();
        let mut vom_raster: Vec<bool> = Vec::new();

        let wertvoll = |t: u8| t == T_STEUER || t == T_NUTZER;
        for (kennung, wort) in worter.iter().enumerate() {
            let b = wort.as_bytes();
            vom_raster.push(wort.starts_with(RASTER));
            match typen[kennung] {
                T_UNBEKANNT => entziffer.push(Entziffer::Nichts),
                T_BYTE => match byte_kuerzel(b) {
                    Some(byte) => {
                        if byte_fallback[usize::from(byte)].is_none() {
                            byte_fallback[usize::from(byte)] = Some(kennung as u32);
                        }
                        entziffer.push(Entziffer::Byte(byte));
                    }
                    None => entziffer.push(Entziffer::Nichts),
                },
                t if wertvoll(t) || eine_eigene.iter().any(|w| w == wort) => {
                    if !b.is_empty() && !vorzug.iter().any(|(w, _)| w == b) {
                        vorzug.push((b.to_vec(), kennung as u32));
                    }
                    entziffer.push(Entziffer::Wort(ersetze(b, raster_bytes, b' ')));
                }
                _ => {
                    trie.fuegen(b, kennung as u32);
                    entziffer.push(Entziffer::Wort(ersetze(b, raster_bytes, b' ')));
                }
            }
        }
        // Eigene Stuecke, die den Weg über die Typen nicht fanden (sie
        // sind normal), zaehlen trotzdem zum Vorzug — Mitgliedschaft
        // wurde oben bereits geprueft.
        for w in &eine_eigene {
            match worter.iter().position(|t| t == w) {
                Some(kennung) => {
                    let b = w.as_bytes();
                    if !b.is_empty() && !vorzug.iter().any(|(x, _)| x == b) {
                        vorzug.push((b.to_vec(), kennung as u32));
                    }
                }
                None => return Err(Vokabelfehler::EingefuegtFehlt),
            }
        }
        // Lange zuerst, dann Kennung — eine festgelegte Reihenfolge.
        vorzug.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.1.cmp(&b.1)));

        // 6. Die Abschiedskennung — optional; falsche Art ist ein Fehler,
        //    denn ein Bild, das eos nennt und Unsinn meint, taugt nicht.
        let eos = if kopf.finden(SCHLUESSEL_EOS).is_none() {
            None
        } else {
            let zahl = kopf.zahl(SCHLUESSEL_EOS).ok_or(Vokabelfehler::FalscheArt {
                schlussel: SCHLUESSEL_EOS,
            })?;
            Some(u32::try_from(zahl).map_err(|_| Vokabelfehler::EosWert(zahl))?)
        };

        Ok(Vokabel {
            worter,
            punkte: punkte_v,
            entziffer,
            vom_raster,
            trie,
            vorzug,
            byte_fallback,
            eos,
        })
    }

    /// Anzahl der Tokens im Wortschatz.
    pub fn umfang(&self) -> usize {
        self.worter.len()
    }

    /// Das Wort zu einer Kennung, in seiner Schreibweise aus der Datei.
    pub fn wort(&self, kennung: u32) -> Option<&str> {
        self.worter
            .get(usize::try_from(kennung).ok()?)
            .map(String::as_str)
    }

    /// Die Punktzahl zu einer Kennung (Hoehe sagt Ross nichts — sie
    /// gehoert dem Bild und wird nur mitgefuehrt).
    pub fn punkt(&self, kennung: u32) -> Option<f32> {
        self.punkte.get(usize::try_from(kennung).ok()?).copied()
    }

    /// Der Abschieds-Token (`tokenizer.ggml.eos_token_id`), wenn das
    /// Bild ihn nennt; die Schleife endet, wo sie ihm begegnet.
    pub fn eos(&self) -> Option<u32> {
        self.eos
    }

    /// Text in Token zaehlen. Immer deterministisch; Fehlschlag nur,
    /// wenn ein Wort und der Byte-Fallback zusammen schweigen.
    pub fn kode(&self, text: &str) -> Result<Vec<u32>, KodeFehler> {
        let brocken = text.as_bytes();
        let stellen: Vec<(usize, char)> = text.char_indices().collect();
        let mut tokens: Vec<u32> = Vec::new();
        let mut pos = 0usize;
        while pos < stellen.len() {
            // Vorzug an jeder Zeichengrenze: Steuer-, Nutzer- und
            // eigene Stuecke gewinnen vor allem.
            if let Some((belegt, kennung)) = self.vorzug_treff(brocken, stellen[pos].0) {
                tokens.push(kennung);
                let ziel = stellen[pos].0 + belegt;
                while pos < stellen.len() && stellen[pos].0 < ziel {
                    pos += 1;
                }
                continue;
            }
            // Stueck: Raum-Rutsche foerdert die Rasterschiene vor.
            let (raster, anfang) = if art(stellen[pos].1) == Art::Leeraum {
                let mut j = pos;
                while j < stellen.len() && art(stellen[j].1) == Art::Leeraum {
                    j += 1;
                }
                (j - pos, j)
            } else {
                (0usize, pos)
            };
            // Wortende nach Art des ersten Zeichens.
            let ende = if anfang >= stellen.len() {
                anfang // nur Raum bis zum Textende
            } else {
                match art(stellen[anfang].1) {
                    Art::Absatz => anfang + 1,
                    Art::Buchstabe => {
                        let mut k = anfang;
                        while k < stellen.len()
                            && art(stellen[k].1) == Art::Buchstabe
                            && self.vorzug_treff(brocken, stellen[k].0).is_none()
                        {
                            k += 1;
                        }
                        k
                    }
                    Art::Ziffer => {
                        let mut k = anfang;
                        let mut n = 0;
                        while k < stellen.len()
                            && art(stellen[k].1) == Art::Ziffer
                            && n < 3
                            && self.vorzug_treff(brocken, stellen[k].0).is_none()
                        {
                            k += 1;
                            n += 1;
                        }
                        k
                    }
                    Art::Han | Art::Satz => anfang + 1,
                    Art::Leeraum => anfang + 1, // von oben abgehandelt
                }
            };
            // Bei Raum bis zum Textende zeigt `anfang` ueber die
            // Zeichenliste hinaus — dann liegt das Stueckende am Ende.
            let byte_anfang = if anfang < stellen.len() {
                stellen[anfang].0
            } else {
                brocken.len()
            };
            let byte_ende = if ende < stellen.len() {
                stellen[ende].0
            } else {
                brocken.len()
            };
            // Stueckbytes: Rasterschiene je Raum, dann das Wortstick.
            let stueck_v;
            let stueck: &[u8] = if raster == 0 {
                &brocken[byte_anfang..byte_ende]
            } else {
                stueck_v = {
                    let mut v =
                        Vec::with_capacity(raster * RASTER.len() + (byte_ende - byte_anfang));
                    for _ in 0..raster {
                        v.extend_from_slice(RASTER.as_bytes());
                    }
                    v.extend_from_slice(&brocken[byte_anfang..byte_ende]);
                    v
                };
                &stueck_v
            };
            // Zahlwerk: laengster Worttreffer, sonst Byte-Fallback.
            let mut s = 0usize;
            while s < stueck.len() {
                match self.trie.langster(stueck, s) {
                    Some((laenge, kennung)) => {
                        tokens.push(kennung);
                        s += laenge;
                    }
                    None => {
                        let b = stueck[s];
                        match self.byte_fallback[usize::from(b)] {
                            Some(kennung) => {
                                tokens.push(kennung);
                                s += 1;
                            }
                            None => return Err(KodeFehler::Unerreichbar(b)),
                        }
                    }
                }
            }
            pos = ende;
        }
        Ok(tokens)
    }

    /// Token wieder zu Text fuegen — der Weg darf nie fehlschlagen:
    /// Unbekanntes wird zum Ersetzungszeichen, halbe Zeichenfolgen
    /// werden verlustreich gemacht, nie bösartig.
    pub fn text_aus(&self, tokens: &[u32]) -> String {
        let mut puffer: Vec<u8> = Vec::new();
        for &t in tokens {
            match self.entziffer.get(usize::try_from(t).unwrap_or(usize::MAX)) {
                Some(Entziffer::Wort(b)) => puffer.extend_from_slice(b),
                Some(Entziffer::Byte(b)) => puffer.push(*b),
                _ => puffer.extend_from_slice(ERSATZ.as_bytes()),
            }
        }
        let mut text = String::from_utf8_lossy(&puffer).into_owned();
        // llama-Sitte: beginnt der erste Token mit der Rasterschiene,
        // faellt ihr Leerlauf am Anfang einmal weg.
        if let Some(&erster) = tokens.first() {
            if self
                .vom_raster
                .get(usize::try_from(erster).unwrap_or(usize::MAX))
                == Some(&true)
                && text.starts_with(' ')
            {
                text.remove(0);
            }
        }
        text
    }

    /// Laengstes Vorzugsstueck an dieser Byte-Stelle.
    fn vorzug_treff(&self, brocken: &[u8], stelle: usize) -> Option<(usize, u32)> {
        for (wort, kennung) in &self.vorzug {
            if brocken.len() >= stelle + wort.len() && brocken[stelle..].starts_with(wort) {
                return Some((wort.len(), *kennung));
            }
        }
        None
    }
}

/// `<0xNN>` (klein oder gross geschrieben) als Byte-Wert.
fn byte_kuerzel(wort: &[u8]) -> Option<u8> {
    if wort.len() != 6 || &wort[..3] != b"<0x" || wort[5] != b'>' {
        return None;
    }
    let hoch = hexziffer(wort[3])?;
    let niedrig = hexziffer(wort[4])?;
    Some(hoch << 4 | niedrig)
}

fn hexziffer(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Alle Vorkommen von `muster` in `daten` durch `ersatz` ersetzen —
/// fuer die Rasterschiene, ohne Fremd-Crate und ohne Regex.
fn ersetze(daten: &[u8], muster: &[u8], ersatz: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(daten.len());
    let mut i = 0usize;
    while i < daten.len() {
        if daten.len() - i >= muster.len() && &daten[i..i + muster.len()] == muster {
            out.push(ersatz);
            i += muster.len();
        } else {
            out.push(daten[i]);
            i += 1;
        }
    }
    out
}
