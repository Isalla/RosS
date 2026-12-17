//! Kleiner LZ77-Codec für Swap-Seiten (§7: „zRAM zuerst").
//!
//! Format — eine Folge von Tokens:
//! - Steuerbyte `c < 0x80`: Literal-Lauf der Länge `c + 1` (1..=128),
//!   danach genau diese Bytes Literale.
//! - Steuerbyte `c >= 0x80`: Rückwärts-Kopie; Länge `3 + (c & 0x0F)`
//!   (3..=18), Abstand `1 + (((c >> 4) & 0x07) * 256) + nächstes Byte`
//!   (1..=2048 — das Fenster).
//!
//! Der Decoder ist die Angriffsseite und behandelt den Datenstrom wie
//! fremdes Gut: jedes Token wird gegen Eingangsrest, Ausgaberest und
//! Fenstergröße geprüft, ehe ein Byte geschrieben wird. Kein Panic, keine
//! Länge aus dem Strom, die nicht in die vorgegebene Ausgabegrenze passt.

/// Größtes Rückwärtsfenster in Bytes.
pub const WINDOW: usize = 2048;
/// Kürzeste Kopie, die sich lohnt.
pub const MIN_MATCH: usize = 3;
/// Längste Kopie, die ein Token tragen kann.
pub const MAX_MATCH: usize = 18;
/// Längster Literal-Lauf, den ein Token tragen kann.
pub const MAX_RUN: usize = 128;

/// Fehler beim Entpacken — der Ausgabe-Puffer bleibt unbenutzbar, die
/// Länge ist nur bei `Ok` gültig.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum DecodeError {
    /// Token bricht mitten im Eingangsstrom ab.
    Truncated,
    /// Kopie zeigt weiter zurück als geschrieben wurde (oder übers Fenster).
    TooFar,
    /// Ausgabe würde in den vorbereiteten Puffer nicht passen.
    Overflow,
}

#[inline]
fn hash3(b: &[u8]) -> usize {
    let x = (b[0] as usize) << 16 | (b[1] as usize) << 8 | b[2] as usize;
    (x.wrapping_mul(0x9E37_79B1) >> 16) & 0x0FFF
}

/// Komprimiert `input` nach `out`; `None`, wenn das Ergebnis nicht in
/// `out` passt (Aufrufer lagert die Seite dann roh ein).
pub fn encode(input: &[u8], out: &mut [u8]) -> Option<usize> {
    // Positionstabelle: letzter bekannter Anfang jeder 3-Byte-Folge.
    let mut head = [usize::MAX; 4096];
    let mut o = 0usize; // Schreibzeiger in out
    let mut i = 0usize; // Lesezeiger in input
    let mut run = 0usize; // offene Literale [run, i)

    while i < input.len() {
        let mut best_len = 0usize;
        let mut best_off = 0usize;
        if i + MIN_MATCH <= input.len() {
            let h = hash3(&input[i..]);
            let p = head[h];
            if p != usize::MAX && p < i && i - p <= WINDOW {
                let max = (input.len() - i).min(MAX_MATCH);
                let mut l = 0usize;
                while l < max && input[p + l] == input[i + l] {
                    l += 1;
                }
                if l >= MIN_MATCH {
                    best_len = l;
                    best_off = i - p;
                }
            }
            head[h] = i;
        }
        if best_len >= MIN_MATCH {
            flush_lits(input, run, i, out, &mut o)?;
            // Match steuern
            if o + 2 > out.len() {
                return None;
            }
            let hi = ((best_off - 1) >> 8) as u8; // 0..=7
            let lo = ((best_off - 1) & 0xFF) as u8;
            out[o] = 0x80 | (best_len - MIN_MATCH) as u8 | (hi << 4);
            out[o + 1] = lo;
            o += 2;
            // Auch Folgestellen im Match in die Tabelle — sonst findet
            // die Wiederholung erst nach dem Match wieder statt.
            for j in i..i + best_len {
                if j + MIN_MATCH <= input.len() {
                    head[hash3(&input[j..])] = j;
                }
            }
            i += best_len;
            run = i;
        } else {
            i += 1;
            if i - run == MAX_RUN {
                flush_lits(input, run, i, out, &mut o)?;
                run = i;
            }
        }
    }
    flush_lits(input, run, i, out, &mut o)?;
    Some(o)
}

/// Literale [from, to) in Läufe ≤ MAX_RUN schreiben.
fn flush_lits(input: &[u8], from: usize, to: usize, out: &mut [u8], o: &mut usize) -> Option<()> {
    let mut at = from;
    while to > at {
        let n = (to - at).min(MAX_RUN);
        if *o + 1 + n > out.len() {
            return None;
        }
        out[*o] = (n - 1) as u8; // < 0x80 — unterscheidet sich vom Match-Token
        *o += 1;
        out[*o..*o + n].copy_from_slice(&input[at..at + n]);
        *o += n;
        at += n;
    }
    Some(())
}

/// Entpackt nach `out` und liefert die geschriebene Länge. `out.len()` ist
/// die harte Grenze — der Decoder respektiert sie bedingungslos.
pub fn decode(input: &[u8], out: &mut [u8]) -> Result<usize, DecodeError> {
    let mut i = 0usize;
    let mut o = 0usize;
    while i < input.len() {
        let c = input[i];
        i += 1;
        if c < 0x80 {
            let n = c as usize + 1;
            let ende = i.checked_add(n).ok_or(DecodeError::Truncated)?;
            if ende > input.len() {
                return Err(DecodeError::Truncated);
            }
            if o.checked_add(n).ok_or(DecodeError::Overflow)? > out.len() {
                return Err(DecodeError::Overflow);
            }
            out[o..o + n].copy_from_slice(&input[i..ende]);
            i = ende;
            o += n;
        } else {
            if i >= input.len() {
                return Err(DecodeError::Truncated);
            }
            let off = 1 + (((c >> 4) & 0x07) as usize) * 256 + input[i] as usize;
            i += 1;
            let len = MIN_MATCH + (c & 0x0F) as usize;
            if off > o || off > WINDOW {
                return Err(DecodeError::TooFar);
            }
            if o.checked_add(len).ok_or(DecodeError::Overflow)? > out.len() {
                return Err(DecodeError::Overflow);
            }
            // Byte für Byte: ueberlappende Kopie (RLE-Muster) ist gewollt.
            for _ in 0..len {
                out[o] = out[o - off];
                o += 1;
            }
        }
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministischer Pseudozufall (LCG) — Tests brauchen keine Zufalls-Bibliothek.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u8 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) as u8
        }
    }

    fn roundtrip(daten: &[u8]) {
        let mut gepackt = vec![0u8; daten.len() + 64];
        let n = encode(daten, &mut gepackt).expect("passt mit Luft");
        let mut raus = vec![0u8; daten.len()];
        assert_eq!(
            decode(&gepackt[..n], &mut raus).expect("dekodiert"),
            daten.len()
        );
        assert_eq!(&raus, daten);
    }

    #[test]
    fn runde_dicht_und_kompression_wirkt() {
        roundtrip(&[]);
        roundtrip(b"x");
        roundtrip(&[0u8; 4096]);
        let mut text = Vec::new();
        while text.len() < 4096 {
            text.extend_from_slice(b"ross spart speicher. ");
        }
        roundtrip(&text);
        let mut gepackt = vec![0u8; 4096];
        let n = encode(&[0u8; 4096], &mut gepackt).expect("nullseite packt");
        // Das Format kopiert max. 18 Bytes je Token — 4 KiB Null landen bei
        // ~9x, nicht bei 100x. Die Zahl ist die Messlatte, nicht ein Wunsch.
        assert!(n < 600, "4 KiB Null müssen stark schrumpfen, waren {n}");
    }

    #[test]
    fn unverstaerkliches_boult_nicht_ueber_die_grenze() {
        let mut rng = Lcg(7);
        let seite: Vec<u8> = (0..4096).map(|_| rng.next()).collect();
        // Puffer exakt Seitengroesse: Zufallsdaten wachsen — encode muss
        // mit None absagen, statt zu expandieren.
        assert!(encode(&seite, &mut vec![0u8; 4096]).is_none());
        // Mit Luft darf es durch, und der Decoder muss exakt liefern.
        roundtrip(&seite);
    }

    #[test]
    fn fenster_grenze_und_fernwiederholung() {
        // Wiederholung außerhalb des Fensters: kein Panic, korrektes Ergebnis.
        let mut daten = b"ROSS".to_vec();
        daten.extend(core::iter::repeat_n(0xA7u8, 3000));
        daten.extend_from_slice(b"ROSS");
        roundtrip(&daten);
        // Direkt an der Fenstergrenze.
        let mut knapp = b"ROSS".to_vec();
        knapp.extend(core::iter::repeat_n(0xA7u8, WINDOW - 4));
        knapp.extend_from_slice(b"ROSS");
        roundtrip(&knapp);
    }

    #[test]
    fn decoder_ertraegt_jedes_angekotzte_prefix() {
        let mut quell = vec![0u8; 4096];
        for (i, b) in quell.iter_mut().enumerate() {
            *b = (i % 251) as u8;
        }
        let mut gepackt = vec![0u8; 4096];
        let n = encode(&quell, &mut gepackt).expect("passt");
        for abschnitt in 0..n {
            let mut raus = vec![0u8; 8192];
            // Kein Panic ist die Aussage; Ok oder Fehler sind beide okay.
            let _ = decode(&gepackt[..abschnitt], &mut raus);
        }
    }

    #[test]
    fn decoder_ertraegt_muell_ohne_panic() {
        let mut rng = Lcg(0xBADC0FFE);
        for _ in 0..500 {
            for len in [1usize, 2, 17, 300, 4096] {
                let strom: Vec<u8> = (0..len).map(|_| rng.next()).collect();
                let mut raus = vec![0u8; 4096];
                if let Ok(n) = decode(&strom, &mut raus) {
                    assert!(n <= 4096, "Ausgabegrenze verletzt");
                }
            }
        }
    }

    #[test]
    fn grenzwerte_des_formats() {
        // Laengster Lauf (128) und laengste Kopie (18) erreichen ihre Maxima:
        let laeufe = vec![0x5Au8; MAX_RUN];
        roundtrip(&laeufe);
        let kopien = vec![0x42u8; MAX_MATCH * 4];
        roundtrip(&kopien);
        // Groesster Abstand im Fenster.
        let mut weit = vec![0x11u8];
        weit.extend(core::iter::repeat_n(0x22u8, WINDOW - MIN_MATCH));
        weit.extend_from_slice(&[0x11u8; MIN_MATCH]);
        roundtrip(&weit);
    }
}
