//! Quant-Blockformate (M4-2) — die GGML-Klassiker, entpackt.
//!
//! GGML legt Tensorreihen in Bloecken ab: F32 und F16 ein Element je
//! Block, die klassischen Quanten (Q4_0, Q4_1, Q5_0, Q5_1, Q8_0) je 32
//! Elemente mit einem common Skalierungs-Halb. Entpackt wird NUR, was
//! sicher bekannt ist: die K-Quanten (Q2_K..Q6_K) und die IQ-Typen haben
//! Blockgroessen, die hier niemand aus dem Kopf erraten darf — ein
//! erratener Blockabstand verschiebt still die ganze Matrix. Sie sind
//! deshalb mit benanntem Grund gesperrt, nicht halb implementiert.
//!
//! Panikfreiheit wie im Container-Leser: jeder Block wird nur
//! angeschnitten, wenn er vollstaendig da ist; Reihenlaengen rechnen
//! geprueft (kein Umlauf), und die Elementzahl muss ein Vielfaches der
//! Blockbreite sein — llama-polierte Modelle halten das, weil ihre
//! Achsen auf 32 gepolstert sind.

use alloc::vec;
use alloc::vec::Vec;

use crate::gguf::Typ;

/// Warum eine Reihe nicht entpackt werden kann — jeder Fall benannt.
#[derive(PartialEq, Eq, Debug)]
pub enum QuantenFehler {
    /// Bekannt, aber freigegeben erst mit spaeteren Paketen — bewusst
    /// nicht geraten (siehe Modulkopf).
    BlockformatGesperrt(Typ),
    /// Die Elementzahl ist kein Vielfaches der Blockbreite — die Reihe
    /// waere ohne Polsterung unsauber abgeschnitten.
    BreiteUngerade,
    /// Die Bytes hoeeren vor dem letzten versprochenen Block.
    Abgeschnitten,
}

/// Elemente je Block: 1 bei F32/F16, 32 bei den klassischen Quanten.
/// Gesperrte Typen haben keine gueltige Antwort.
pub fn elemente_pro_block(typ: Typ) -> Option<usize> {
    Some(match typ {
        Typ::F32 | Typ::F16 => 1,
        Typ::Q4_0 | Typ::Q4_1 | Typ::Q5_0 | Typ::Q5_1 | Typ::Q8_0 => 32,
        _ => return None,
    })
}

/// Groesse eines Blocks in Bytes.
pub fn block_byte(typ: Typ) -> Option<usize> {
    Some(match typ {
        Typ::F32 => 4,
        Typ::F16 => 2,
        Typ::Q4_0 => 18, // d + 16 Nibble-Paare
        Typ::Q4_1 => 20, // d + min + 16 Nibble-Paare
        Typ::Q5_0 => 22, // d + 16 Nibble + 4 Hochbits
        Typ::Q5_1 => 24, // d + min + 16 Nibble + 4 Hochbits
        Typ::Q8_0 => 34, // d + 32 vorzeichenbehaftete Bytes
        _ => return None,
    })
}

/// Groesse einer Reihe aus `elemente` Elementen — geprueft gerechnet,
/// `None` bei uebergrossen Zahlen oder gesperrtem Format. Der Modell-
/// Store (M4-6) nennt mit ihr ehrliche Bytegroessen.
pub fn reihen_byte(typ: Typ, elemente: u64) -> Option<u64> {
    let breite = elemente_pro_block(typ)? as u64;
    let byte = block_byte(typ)? as u64;
    if !elemente.is_multiple_of(breite) {
        return None;
    }
    (elemente / breite).checked_mul(byte)
}

/// IEEE-Halb (1-5-10) in die F32-Weite — inklusive Subnormalen, Inf und
/// NaN. Der Rechenweg ist der Standardweg: Exponent umschulen, Mantisse
/// linksbuendig einschieben, subnormale vor dem Normalisieren zehlen.
pub fn half_zu_f32(h: u16) -> f32 {
    let vorz = u32::from(h >> 15) << 31;
    let exp = u32::from((h >> 10) & 0x1F);
    let man = u32::from(h & 0x3FF);
    let wort = match exp {
        0 => {
            if man == 0 {
                vorz // vorzeichenbehaftete Null
            } else {
                // Subnormal: Mantisse bis zur fuehrenden Eins schieben.
                // Sonde: 0x0001 ist 2^-24, 0x0200 (b=9) ist 2^-15 — die
                // Schrittzahl s (10 - b) in 113 - s gespiegelt.
                let mut m = man;
                let mut s = 0u32;
                while m & 0x400 == 0 {
                    m <<= 1;
                    s += 1;
                }
                let exp32 = 113u32.saturating_sub(s);
                vorz | (exp32 << 23) | ((m & 0x3FF) << 13)
            }
        }
        31 => vorz | (0xFF << 23) | (man << 13), // Inf oder NaN
        e => vorz | ((e + 112) << 23) | (man << 13),
    };
    f32::from_bits(wort)
}

fn halb(bytes: &[u8], stelle: usize) -> f32 {
    half_zu_f32(u16::from_le_bytes([bytes[stelle], bytes[stelle + 1]]))
}

/// Einen vollen, vollstaendig da liegenden Block entpacken.
fn block_entpacken(block: &[u8], typ: Typ, ziel: &mut [f32]) {
    match typ {
        Typ::F32 => {
            // Die Aufruferflicht: `block` traegt stets volle Blocklaenge.
            ziel[0] = f32::from_le_bytes([block[0], block[1], block[2], block[3]]);
        }
        Typ::F16 => {
            ziel[0] = half_zu_f32(u16::from_le_bytes([block[0], block[1]]));
        }
        Typ::Q4_0 => {
            let d = halb(block, 0);
            for (paar, &q) in block[2..18].iter().enumerate() {
                ziel[paar * 2] = d * (f32::from(q & 0x0F) - 8.0);
                ziel[paar * 2 + 1] = d * (f32::from(q >> 4) - 8.0);
            }
        }
        Typ::Q4_1 => {
            let d = halb(block, 0);
            let min = halb(block, 2);
            for (paar, &q) in block[4..20].iter().enumerate() {
                ziel[paar * 2] = d * f32::from(q & 0x0F) + min;
                ziel[paar * 2 + 1] = d * f32::from(q >> 4) + min;
            }
        }
        Typ::Q5_0 => {
            let d = halb(block, 0);
            for i in 0..32 {
                let low = u32::from(block[2 + i / 2] >> if i % 2 == 0 { 0 } else { 4 }) & 0x0F;
                let hoch = (u32::from(block[18 + i / 8]) >> (i % 8)) & 1;
                ziel[i] = d * ((low | (hoch << 4)) as f32 - 16.0);
            }
        }
        Typ::Q5_1 => {
            let d = halb(block, 0);
            let min = halb(block, 2);
            for i in 0..32 {
                let low = u32::from(block[4 + i / 2] >> if i % 2 == 0 { 0 } else { 4 }) & 0x0F;
                let hoch = (u32::from(block[20 + i / 8]) >> (i % 8)) & 1;
                ziel[i] = d * (low | (hoch << 4)) as f32 + min;
            }
        }
        Typ::Q8_0 => {
            let d = halb(block, 0);
            for (i, &q) in block[2..34].iter().enumerate() {
                ziel[i] = d * f32::from(q as i8);
            }
        }
        // Erreichbar nur, wenn elemente_pro_block/block_byte einen Typ
        // freigeben, der hier nicht entpackt ist — die Listen halten
        // zusammen. Als doppelten Boden laesst dieser Zweig die Nullen
        // stehen; kein Panic verlasst das Modul nie.
        _ => {}
    }
}

/// Eine Tensorreihe entpacken: `elemente` Werte aus den Bytes eines
/// Blockspeichers, als garantierter Vektor in F32-Weite.
pub fn reihe_entpacken(bytes: &[u8], typ: Typ, elemente: usize) -> Result<Vec<f32>, QuantenFehler> {
    let breite = elemente_pro_block(typ).ok_or(QuantenFehler::BlockformatGesperrt(typ))?;
    let byte = block_byte(typ).ok_or(QuantenFehler::BlockformatGesperrt(typ))?;
    if !elemente.is_multiple_of(breite) {
        return Err(QuantenFehler::BreiteUngerade);
    }
    let blockzahl = elemente / breite;
    let gebraucht = blockzahl
        .checked_mul(byte)
        .ok_or(QuantenFehler::Abgeschnitten)?;
    if bytes.len() < gebraucht {
        return Err(QuantenFehler::Abgeschnitten);
    }
    let mut ziel = vec![0.0f32; elemente];
    for (block, scheibe) in bytes[..gebraucht].chunks_exact(byte).enumerate() {
        let ende = (block + 1) * breite;
        block_entpacken(scheibe, typ, &mut ziel[block * breite..ende]);
    }
    Ok(ziel)
}

/// Skalarprodukt zweier F32-Reihen — die Rechengrundlage des
/// Vorwaertspfads (M4-4). Gleiche Laengen sind Vorbedingung; die Ordnung
/// ist Links-nach-rechts, damit die Summe auf jeder Maschine gleich
/// faellt (Determinismus vor Tempo).
pub fn punktprodukt(a: &[f32], b: &[f32]) -> Option<f32> {
    if a.len() != b.len() {
        return None;
    }
    let mut summe = 0.0f32;
    for (x, y) in a.iter().zip(b.iter()) {
        summe += x * y;
    }
    Some(summe)
}
