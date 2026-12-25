//! SHA-2-Familie (M13-1, S-1 Krypto-Wurzel) — handimplementiert, `no_std`,
//! kein `unsafe`, keine Fremd-Crates (docs/31).
//!
//! Zwei Breiten aus einem Verfahren (FIPS 180-4): [`sha256`] (Digest `[u8; 32]`,
//! der `Digester`-Digest des Containers) und [`sha512`] (Digest `[u8; 64]`, das
//! interne `H` von Ed25519 in M13-2). Die Konstanten sind **aus erster Prinzip**
//! erzeugt — fraktionale Teile der Quadrat- und Kubikwurzeln der Primzahlen
//! (FIPS 180-4 §4.2.2/§4.2.3) — und gegen die NIST-Referenzwerte gold-getestet.
//!
//! Die Implementierung ist ein streamender Kompressor mit festem Puffer: sie
//! allokiert nichts, damit `rosslib` ohne `alloc` auskommt. Die Konstanten und
//! die Rundengleichungen sind bewusst wörtlich aus dem Standard übertragen.

/// SHA-256 Rundungskonstanten: `⌊frac(∛p)·2³²⌋` für die ersten 64 Primzahlen.
const K256: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// SHA-256 Anfangszustand: `⌊frac(√p)·2³²⌋` für die ersten 8 Primzahlen.
const H256: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

/// SHA-512 Rundungskonstanten: `⌊frac(∛p)·2⁶⁴⌋` für die ersten 80 Primzahlen.
const K512: [u64; 80] = [
    0x428a2f98d728ae22,
    0x7137449123ef65cd,
    0xb5c0fbcfec4d3b2f,
    0xe9b5dba58189dbbc,
    0x3956c25bf348b538,
    0x59f111f1b605d019,
    0x923f82a4af194f9b,
    0xab1c5ed5da6d8118,
    0xd807aa98a3030242,
    0x12835b0145706fbe,
    0x243185be4ee4b28c,
    0x550c7dc3d5ffb4e2,
    0x72be5d74f27b896f,
    0x80deb1fe3b1696b1,
    0x9bdc06a725c71235,
    0xc19bf174cf692694,
    0xe49b69c19ef14ad2,
    0xefbe4786384f25e3,
    0x0fc19dc68b8cd5b5,
    0x240ca1cc77ac9c65,
    0x2de92c6f592b0275,
    0x4a7484aa6ea6e483,
    0x5cb0a9dcbd41fbd4,
    0x76f988da831153b5,
    0x983e5152ee66dfab,
    0xa831c66d2db43210,
    0xb00327c898fb213f,
    0xbf597fc7beef0ee4,
    0xc6e00bf33da88fc2,
    0xd5a79147930aa725,
    0x06ca6351e003826f,
    0x142929670a0e6e70,
    0x27b70a8546d22ffc,
    0x2e1b21385c26c926,
    0x4d2c6dfc5ac42aed,
    0x53380d139d95b3df,
    0x650a73548baf63de,
    0x766a0abb3c77b2a8,
    0x81c2c92e47edaee6,
    0x92722c851482353b,
    0xa2bfe8a14cf10364,
    0xa81a664bbc423001,
    0xc24b8b70d0f89791,
    0xc76c51a30654be30,
    0xd192e819d6ef5218,
    0xd69906245565a910,
    0xf40e35855771202a,
    0x106aa07032bbd1b8,
    0x19a4c116b8d2d0c8,
    0x1e376c085141ab53,
    0x2748774cdf8eeb99,
    0x34b0bcb5e19b48a8,
    0x391c0cb3c5c95a63,
    0x4ed8aa4ae3418acb,
    0x5b9cca4f7763e373,
    0x682e6ff3d6b2b8a3,
    0x748f82ee5defb2fc,
    0x78a5636f43172f60,
    0x84c87814a1f0ab72,
    0x8cc702081a6439ec,
    0x90befffa23631e28,
    0xa4506cebde82bde9,
    0xbef9a3f7b2c67915,
    0xc67178f2e372532b,
    0xca273eceea26619c,
    0xd186b8c721c0c207,
    0xeada7dd6cde0eb1e,
    0xf57d4f7fee6ed178,
    0x06f067aa72176fba,
    0x0a637dc5a2c898a6,
    0x113f9804bef90dae,
    0x1b710b35131c471b,
    0x28db77f523047d84,
    0x32caab7b40c72493,
    0x3c9ebe0a15c9bebc,
    0x431d67c49c100d4c,
    0x4cc5d4becb3e42b6,
    0x597f299cfc657e2a,
    0x5fcb6fab3ad6faec,
    0x6c44198c4a475817,
];

/// SHA-512 Anfangszustand: `⌊frac(√p)·2⁶⁴⌋` für die ersten 8 Primzahlen.
const H512: [u64; 8] = [
    0x6a09e667f3bcc908,
    0xbb67ae8584caa73b,
    0x3c6ef372fe94f82b,
    0xa54ff53a5f1d36f1,
    0x510e527fade682d1,
    0x9b05688c2b3e6c1f,
    0x1f83d9abfb41bd6b,
    0x5be0cd19137e2179,
];

/// Ein laufender SHA-256-Kompressor. [`Sha256::update`] beliebig oft,
/// [`Sha256::finalize`] einmal (verbraucht den Rechner).
pub struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    fill: usize,
    total: u128,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub fn new() -> Sha256 {
        Sha256 {
            state: H256,
            buf: [0u8; 64],
            fill: 0,
            total: 0,
        }
    }

    /// Speist Bytes nach; puffert einen unvollständigen Block, komprimiert volle
    /// Blöcke direkt aus dem Eingabepuffer.
    pub fn update(&mut self, mut data: &[u8]) {
        self.total += data.len() as u128;
        // Erst einen angefangenen Block auffüllen.
        if self.fill > 0 {
            let n = core::cmp::min(64 - self.fill, data.len());
            self.buf[self.fill..self.fill + n].copy_from_slice(&data[..n]);
            self.fill += n;
            data = &data[n..];
            if self.fill == 64 {
                let block = self.buf;
                compress256(&mut self.state, &block);
                self.fill = 0;
            }
        }
        // Dann volle Blöcke direkt aus dem Eingabestrom.
        while data.len() >= 64 {
            compress256(&mut self.state, &data[..64]);
            data = &data[64..];
        }
        // Rest puffern.
        if !data.is_empty() {
            self.buf[self.fill..self.fill + data.len()].copy_from_slice(data);
            self.fill += data.len();
        }
    }

    fn push(&mut self, b: u8) {
        self.buf[self.fill] = b;
        self.fill += 1;
        if self.fill == 64 {
            let block = self.buf;
            compress256(&mut self.state, &block);
            self.fill = 0;
        }
    }

    /// Hängt die FIPS-180-4-Füllung an (0x80, Nullen, 64-Bit-Bitlänge big-endian)
    /// und liefert den finalen Digest.
    pub fn finalize(mut self) -> [u8; 32] {
        let bits = (self.total * 8) as u64;
        self.push(0x80);
        while self.fill != 56 {
            self.push(0);
        }
        for b in bits.to_be_bytes() {
            self.push(b);
        }
        let mut out = [0u8; 32];
        for i in 0..8 {
            out[i * 4..i * 4 + 4].copy_from_slice(&self.state[i].to_be_bytes());
        }
        out
    }
}

fn compress256(h: &mut [u32; 8], block: &[u8]) {
    let mut w = [0u32; 64];
    for i in 0..16 {
        w[i] = u32::from_be_bytes([
            block[i * 4],
            block[i * 4 + 1],
            block[i * 4 + 2],
            block[i * 4 + 3],
        ]);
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
        let ch = (e & f) ^ (!e & g);
        let t1 = hh
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(K256[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(maj);
        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    h[0] = h[0].wrapping_add(a);
    h[1] = h[1].wrapping_add(b);
    h[2] = h[2].wrapping_add(c);
    h[3] = h[3].wrapping_add(d);
    h[4] = h[4].wrapping_add(e);
    h[5] = h[5].wrapping_add(f);
    h[6] = h[6].wrapping_add(g);
    h[7] = h[7].wrapping_add(hh);
}

/// Ein laufender SHA-512-Kompressor (128-Byte-Blöcke, 80 Runden, `u64`-Worte).
pub struct Sha512 {
    state: [u64; 8],
    buf: [u8; 128],
    fill: usize,
    total: u128,
}

impl Default for Sha512 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha512 {
    pub fn new() -> Sha512 {
        Sha512 {
            state: H512,
            buf: [0u8; 128],
            fill: 0,
            total: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total += data.len() as u128;
        if self.fill > 0 {
            let n = core::cmp::min(128 - self.fill, data.len());
            self.buf[self.fill..self.fill + n].copy_from_slice(&data[..n]);
            self.fill += n;
            data = &data[n..];
            if self.fill == 128 {
                let block = self.buf;
                compress512(&mut self.state, &block);
                self.fill = 0;
            }
        }
        while data.len() >= 128 {
            compress512(&mut self.state, &data[..128]);
            data = &data[128..];
        }
        if !data.is_empty() {
            self.buf[self.fill..self.fill + data.len()].copy_from_slice(data);
            self.fill += data.len();
        }
    }

    fn push(&mut self, b: u8) {
        self.buf[self.fill] = b;
        self.fill += 1;
        if self.fill == 128 {
            let block = self.buf;
            compress512(&mut self.state, &block);
            self.fill = 0;
        }
    }

    /// FIPS-180-4-Füllung: 0x80, Nullen, dann **128-Bit**-Bitlänge big-endian.
    pub fn finalize(mut self) -> [u8; 64] {
        let bits = self.total * 8;
        self.push(0x80);
        while self.fill != 112 {
            self.push(0);
        }
        for b in bits.to_be_bytes() {
            self.push(b);
        }
        let mut out = [0u8; 64];
        for i in 0..8 {
            out[i * 8..i * 8 + 8].copy_from_slice(&self.state[i].to_be_bytes());
        }
        out
    }
}

fn compress512(h: &mut [u64; 8], block: &[u8]) {
    let mut w = [0u64; 80];
    for i in 0..16 {
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(&block[i * 8..i * 8 + 8]);
        w[i] = u64::from_be_bytes(bytes);
    }
    for i in 16..80 {
        let s0 = w[i - 15].rotate_right(1) ^ w[i - 15].rotate_right(8) ^ (w[i - 15] >> 7);
        let s1 = w[i - 2].rotate_right(19) ^ w[i - 2].rotate_right(61) ^ (w[i - 2] >> 6);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
    for i in 0..80 {
        let s1 = e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41);
        let ch = (e & f) ^ (!e & g);
        let t1 = hh
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(K512[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(maj);
        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    h[0] = h[0].wrapping_add(a);
    h[1] = h[1].wrapping_add(b);
    h[2] = h[2].wrapping_add(c);
    h[3] = h[3].wrapping_add(d);
    h[4] = h[4].wrapping_add(e);
    h[5] = h[5].wrapping_add(f);
    h[6] = h[6].wrapping_add(g);
    h[7] = h[7].wrapping_add(hh);
}

/// SHA-256 über eine Bytefolge → 32 Byte.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut s = Sha256::new();
    s.update(data);
    s.finalize()
}

/// SHA-512 über eine Bytefolge → 64 Byte.
pub fn sha512(data: &[u8]) -> [u8; 64] {
    let mut s = Sha512::new();
    s.update(data);
    s.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> alloc::string::String {
        use core::fmt::Write;
        let mut s = alloc::string::String::new();
        for b in bytes {
            write!(s, "{b:02x}").unwrap();
        }
        s
    }

    // Gold-Werte gegen Python `hashlib` (FIPS 180-4 / NIST-Muster).
    const GOLD256: &[(&[u8], &str)] = &[
        (
            b"",
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        ),
        (
            b"abc",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        (
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
        ),
        (
            b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb",
        ),
        (
            b"The quick brown fox jumps over the lazy dog",
            "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592",
        ),
    ];

    const GOLD512: &[(&[u8], &str)] = &[
        (b"", "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e"),
        (b"abc", "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"),
        (
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
            "204a8fc6dda82f0a0ced7beb8e08a41657c16ef468b228a8279be331a703c33596fd15c13b1b07f9aa1d3bea57789ca031ad85c7a71dd70354ec631238ca3445",
        ),
        (b"The quick brown fox jumps over the lazy dog", "07e547d9586f6a73f73fbac0435ed76951218fb7d0c8d788a309d785436bbb642e93a252a954f23912547d1e8a3b5ed6e1bfd7097821233fa0538f3db854fee6"),
    ];

    #[test]
    fn sha256_gold() {
        for (msg, want) in GOLD256 {
            assert_eq!(&hex(&sha256(msg)), want, "sha256({msg:?})");
        }
    }

    #[test]
    fn sha512_gold() {
        for (msg, want) in GOLD512 {
            assert_eq!(&hex(&sha512(msg)), want, "sha512({msg:?})");
        }
    }

    #[test]
    fn block_und_padding_grenzen() {
        // 64 Byte fuellen genau einen Block; die Fuellung macht einen zweiten.
        // 65 Byte taktet die Zwei-Block-Grenze (ein voller Block + Rest).
        let a = hex(&sha256(&[b'a'; 64]));
        let b = hex(&sha256(&[b'a'; 65]));
        assert_ne!(a, b, "64 vs 65 Byte duerfen nicht kollidieren");
        assert_eq!(
            a,
            "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb"
        );
        assert_eq!(
            b,
            "635361c48bb9eab14198e76ea8ab7f1a41685d6ad62aa9146d301d4f17eb0ae0"
        );
        // SHA-512 hat 128-Byte-Bloecke: 128 fuellen genau einen, 129 taktet die
        // Zwei-Block-Grenze.
        assert_eq!(
            hex(&sha512(&[b'a'; 128])),
            "b73d1929aa615934e61a871596b3f3b33359f42b8175602e89f7e06e5f658a243667807ed300314b95cacdd579f3e33abdfbe351909519a846d465c59582f321"
        );
        assert_eq!(
            hex(&sha512(&[b'a'; 129])),
            "4f681e0bd53cda4b5a2041cc8a06f2eabde44fb16c951fbd5b87702f07aeab611565b19c47fde30587177ebb852e3971bbd8d3fd30da18d71037dfbd98420429"
        );
    }

    #[test]
    fn gestreamt_gleich_einmalig() {
        // Der Kompressor muss identisch sein, egal in welchen Stuecken die
        // Bytes nachgereicht werden (Aufnahme liest den Container in Bloecken).
        let data: alloc::vec::Vec<u8> = (0..300u32).map(|i| (i % 251) as u8).collect();
        let einmal = sha256(&data);
        let mut s = Sha256::new();
        let mut i = 0usize;
        let mut chunk = 1usize;
        while i < data.len() {
            let end = core::cmp::min(i + chunk, data.len());
            s.update(&data[i..end]);
            i = end;
            chunk = chunk % 7 + 1; // unregelmaessige Stueckgroessen
        }
        assert_eq!(s.finalize(), einmal);

        let einmal512 = sha512(&data);
        let mut s2 = Sha512::new();
        for part in data.chunks(13) {
            s2.update(part);
        }
        assert_eq!(s2.finalize(), einmal512);
    }

    #[test]
    fn laengere_eingabe_korrekt() {
        // 1.000.000 x 'a' — klassischer NIST-Langtest (15625 Blöcke).
        let mut t = Sha256::new();
        for _ in 0..10000 {
            t.update(&[b'a'; 100]);
        } // 1_000_000 Byte
        assert_eq!(
            hex(&t.finalize()),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
        // Dasselbe 1_000_000 x 'a' fuer SHA-512 (7813 Blöcke).
        let mut u = Sha512::new();
        for _ in 0..10000 {
            u.update(&[b'a'; 100]);
        }
        assert_eq!(
            hex(&u.finalize()),
            "e718483d0ce769644e2e42c7bc15b4638e1f98b13b2044285632a803afa973ebde0ff244877ea60a4cb0432ce577c31beb009c5c2c49aa2e4eadb217ad8cc09b"
        );
    }

    extern crate alloc;
}
