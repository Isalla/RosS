//! SHA-256 nach FIPS 180-4 — eigene Umsetzung, kein Fremd-Crate.
//!
//! Ross braucht einen ehrlichen Hash für das Nutzer-Kontentop (M3-7) und
//! bald für Signaturen (§15). Bis der vollständige Krypto-Baukasten
//! (BLAKE3 + ed25519) steht, ist SHA-256 das erste eigene Glied: eine
//! direkte, aus der Norm abgeschriebene Implementierung mit
//! Known-Answer-Tests (see `tests/goldinstall.rs`).

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Läuft über beliebig viele Bytes; `daumen` holt das Ergebnis.
pub struct Sha256 {
    h: [u32; 8],
    puffer: [u8; 64],
    gepuffert: usize,
    gesamt_bits: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::neu()
    }
}

impl Sha256 {
    pub fn neu() -> Sha256 {
        Sha256 {
            // Anfangswerte: gebrochene Teile der Quadratwurzeln der ersten
            // acht Primzahlen (FIPS 180-4 §5.3.3).
            h: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            puffer: [0u8; 64],
            gepuffert: 0,
            gesamt_bits: 0,
        }
    }

    pub fn schiebe(&mut self, mut daten: &[u8]) {
        self.gesamt_bits = self
            .gesamt_bits
            .wrapping_add((daten.len() as u64).wrapping_mul(8));
        while !daten.is_empty() {
            let n = (64 - self.gepuffert).min(daten.len());
            self.puffer[self.gepuffert..self.gepuffert + n].copy_from_slice(&daten[..n]);
            self.gepuffert += n;
            daten = &daten[n..];
            if self.gepuffert == 64 {
                let brocken = self.puffer;
                komprimiere(&mut self.h, &brocken);
                self.gepuffert = 0;
            }
        }
    }

    /// Padding (0x80, Nullen, Bitlänge big-endian) und letzte Kompression.
    /// Der Rechner ist danach verbraucht — für einen neuen: `Sha256::neu`.
    pub fn daumen(mut self) -> [u8; 32] {
        let gesamt_bytes = self.gesamt_bits / 8;
        self.puffer[self.gepuffert] = 0x80;
        self.gepuffert += 1;
        if self.gepuffert > 56 {
            for b in &mut self.puffer[self.gepuffert..] {
                *b = 0;
            }
            let brocken = self.puffer;
            komprimiere(&mut self.h, &brocken);
            self.gepuffert = 0;
        }
        for b in &mut self.puffer[self.gepuffert..56] {
            *b = 0;
        }
        self.puffer[56..].copy_from_slice(&(gesamt_bytes * 8).to_be_bytes());
        let brocken = self.puffer;
        komprimiere(&mut self.h, &brocken);
        let mut aus = [0u8; 32];
        for (i, w) in self.h.iter().enumerate() {
            aus[i * 4..i * 4 + 4].copy_from_slice(&w.to_be_bytes());
        }
        aus
    }
}

/// Ein Weg, viele Bytes: `sha256(daten) -> [u8; 32]`.
pub fn sha256(daten: &[u8]) -> [u8; 32] {
    let mut s = Sha256::neu();
    s.schiebe(daten);
    s.daumen()
}

/// Zwei Weg, dieselbe Antwort (die Goldprobe vergleicht gegen die Norm).
pub fn sha256_zwei_weg(brocken: &[&[u8]]) -> [u8; 32] {
    let mut s = Sha256::neu();
    for b in brocken {
        s.schiebe(b);
    }
    s.daumen()
}

#[allow(clippy::many_single_char_names)]
fn komprimiere(h: &mut [u32; 8], brocken: &[u8; 64]) {
    let mut w = [0u32; 64];
    for (i, chunk) in brocken.as_chunks::<4>().0.iter().enumerate() {
        w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = hh
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);
        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }
    for (slot, wert) in [a, b, c, d, e, f, g, hh].into_iter().enumerate() {
        h[slot] = h[slot].wrapping_add(wert);
    }
}
