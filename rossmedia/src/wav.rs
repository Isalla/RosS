//! WAV-Decoder: RIFF → `fmt ` → `data`, 16-Bit-PCM, ein/zwei Kanaele.
//!
//! Ross-Regeln: jede Zahl sitzt einmal richtig, jede Ablehnung ist ein
//! benannter [`WavFehler`]. Laengen werden **gegeneinander** geprueft
//! (RIFF-Feld gegen Pufferende, Chunk gegen Pufferende, Daten-Laenge
//! gegen das Sample-Raster): ein Widerspruch ist ein Grund, kein Raten.
//! Die Samples landen als eigene little-endian-Woerter im Vec — der
//! Leser raet nie eine i16-Scheibe aus unguenstig gelegten Bytes.

extern crate alloc;
use alloc::vec::Vec;

/// Grund der WAV-Ablehnung — jeder nennt die Stelle, die widerspricht.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WavFehler {
    /// Zu kurz fuer den RIFF-Kopf (12 Byte).
    ZuKurz,
    /// Kein "RIFF" am Anfang.
    KeinRiff,
    /// Kein "WAVE" nach der RIFF-Laenge.
    KeinWave,
    /// RIFF-Laenge will ueber das Pufferende hinaus.
    RiffZuLang,
    /// Ein Chunk reicht ueber das Pufferende.
    ChunkZuLang,
    /// `fmt ` fehlt, ist kuerzer als 16 Byte oder kommt nach `data`.
    FormatFehlt,
    /// Tonformat ist kein PCM (1).
    KeinPcm(u16),
    /// Null oder mehr als zwei Kanaele.
    Kanaele(u16),
    /// Abtastrate ist null.
    RateNull,
    /// Kein 16-Bit-Wort.
    BreiteNicht16(u16),
    /// `data`-Chunk fehlt.
    DatenFehlt,
    /// Daten-Laenge ist kein volles Sample-Raster (2 je Kanal mal Kanaele).
    SampleRiss,
}

/// Ein dekodiertes WAV: Rate, Kanaele, Samples als eigene Woerter.
#[derive(Debug, Clone, PartialEq)]
pub struct Wav {
    /// Abtastrate in Hz.
    pub rate: u32,
    /// 1 (mono) oder 2 (stereo).
    pub kanale: u8,
    /// Alle Samples interleaved (L, R, L, R, ...).
    pub samples: Vec<i16>,
}

impl Wav {
    /// Anzahl der Rahmen (bei Stereo: Samples / 2).
    pub fn rahmen_zahl(&self) -> usize {
        self.samples.len() / usize::from(self.kanale)
    }

    /// Rahmen `i` als Stereo-Paar — mono dupliziert den einen Kanal.
    /// None ausserhalb des Stuecks.
    pub fn rahmen(&self, i: usize) -> Option<[i16; 2]> {
        let k = usize::from(self.kanale);
        let ab = i.checked_mul(k)?;
        match k {
            1 => {
                let m = *self.samples.get(ab)?;
                Some([m, m])
            }
            2 => Some([*self.samples.get(ab)?, *self.samples.get(ab + 1)?]),
            _ => None,
        }
    }

    /// Groesster Betrag aller Samples (Spitze fuer die Anzeige).
    pub fn spitze(&self) -> u16 {
        self.samples
            .iter()
            .map(|s| (*s as i32).unsigned_abs() as u16)
            .max()
            .unwrap_or(0)
    }
}

fn u16le(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn u32le(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// WAV aus einer Byte-Scheibe dekodieren.
pub fn dekodieren(b: &[u8]) -> Result<Wav, WavFehler> {
    if b.len() < 12 {
        return Err(WavFehler::ZuKurz);
    }
    if &b[0..4] != b"RIFF" {
        return Err(WavFehler::KeinRiff);
    }
    if &b[8..12] != b"WAVE" {
        return Err(WavFehler::KeinWave);
    }
    // Das RIFF-Feld zaehlt alles nach dem Doppelwort "RIFF"+Groesse.
    // Es darf nicht ueber den Puffer hinausreichen; kuerzer als der
    // Puffer ist erlaubt (angehaengter Datentrums ignoriert der Leser).
    let riff = u32le(b, 4) as usize;
    if riff.saturating_add(8) > b.len() {
        return Err(WavFehler::RiffZuLang);
    }
    let ende = (riff + 8).min(b.len());
    let mut i = 12usize;
    let mut rate = 0u32;
    let mut kanale = 0u16;
    let mut fmt_da = false;
    let mut daten: Option<(usize, usize)> = None;
    while i + 8 <= ende {
        let id = &b[i..i + 4];
        let clen = u32le(b, i + 4) as usize;
        let body = i + 8;
        if body + clen > ende {
            return Err(WavFehler::ChunkZuLang);
        }
        match id {
            b"fmt " => {
                if clen < 16 || fmt_da {
                    return Err(WavFehler::FormatFehlt);
                }
                let form = u16le(b, body);
                if form != 1 {
                    return Err(WavFehler::KeinPcm(form));
                }
                let kan = u16le(b, body + 2);
                if kan == 0 || kan > 2 {
                    return Err(WavFehler::Kanaele(kan));
                }
                let r = u32le(b, body + 4);
                if r == 0 {
                    return Err(WavFehler::RateNull);
                }
                let breite = u16le(b, body + 14);
                if breite != 16 {
                    return Err(WavFehler::BreiteNicht16(breite));
                }
                rate = r;
                kanale = kan;
                fmt_da = true;
            }
            b"data" => {
                if !fmt_da {
                    // Daten vor dem Kopf: Kanaele unbekannt — Grund, kein Rat.
                    return Err(WavFehler::FormatFehlt);
                }
                daten = Some((body, clen));
                break; // Daten sind das Ziel; spaetere Chunks sind Truemer.
            }
            _ => {}
        }
        // RIFF-Chunks sind auf gerade Byte-Laengen gepolstert.
        i = body + clen + (clen & 1);
    }
    if !fmt_da {
        return Err(WavFehler::FormatFehlt);
    }
    let (ab, la) = daten.ok_or(WavFehler::DatenFehlt)?;
    let raster = 2usize * usize::from(kanale);
    if la % raster != 0 {
        return Err(WavFehler::SampleRiss);
    }
    let mut samples = Vec::with_capacity(la / 2);
    for paar in b[ab..ab + la].as_chunks::<2>().0 {
        samples.push(i16::from_le_bytes([paar[0], paar[1]]));
    }
    Ok(Wav {
        rate,
        kanale: kanale as u8,
        samples,
    })
}
