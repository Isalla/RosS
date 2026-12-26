//! Ed25519 (RFC 8032) — handimplementiert, `no_std`, kein `unsafe`, keine
//! Fremd-Crates (docs/31, M13-2).
//!
//! Ed25519 signiert auf der twisted Edwards-Kurve `-x² + y² = 1 + d·x²y²` über
//! dem Körper `F_p` mit `p = 2²⁵⁵ − 19`. Der Untergruppe der Ordnung
//! `L = 2²⁵² + …` gilt alles. Das interne Hashen `H` ist SHA-512 ([`crate::sha512`],
//! aus M13-1 geliefert).
//!
//! Die Arithmetik folgt wörtlich dem Referenz-Entwurf aus RFC 8032 (Anhang A),
//! in festen `[u64; 4]`-Limbs ohne `alloc`. Die Gold-Tests prüfen gegen die
//! kanonischen Vektoren §7.1 (TEST 1/2) und einen unabhängig mit OpenSSL
//! erzeugten Wert (TEST 3) — plus Bitflip-Negativproben (fail-closed).
//!
//! Bewusst keine Seitenkanal-Härtung (konstante Zeit): M13 liefert die
//! *Korrektheit* der Wurzel; Verstecktheitsfragen (Blinding) sind S-2 und
//! späteren harten Phasen vorbehalten (docs/31 Leitplanken).

use crate::sha::Sha512;

/// Ein geheimer Ed25519-Schlüssel ist kanonisch ein 32-Byte-Samen.
pub type SecretKey = [u8; 32];
/// Der Public-Key ist die 32-Byte-komprimierte Kurvenpunkte-Kodierung.
pub type PublicKey = [u8; 32];
/// Eine Signatur ist 64 Byte: `R ‖ S` (je 32 Byte little-endian).
pub type Signature = [u8; 64];

// --- Körper F_p -----------------------------------------------------------

/// Ein Körperelement: little-endian Limbs, stets voll reduziert (`0 ≤ v < p`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Fe([u64; 4]);

/// `p = 2²⁵⁵ − 19`.
const P_LIMBS: [u64; 4] = [
    0xffff_ffff_ffff_ffed,
    0xffff_ffff_ffff_ffff,
    0xffff_ffff_ffff_ffff,
    0x7fff_ffff_ffff_ffff,
];
/// `d = −121665/121666 mod p` (Kurvenkonstante).
const D: Fe = Fe([
    0x75eb_4dca_1359_78a3,
    0x0070_0a4d_4141_d8ab,
    0x8cc7_4079_7779_e898,
    0x5203_6cee_2b6f_fe73,
]);
/// `√−1 mod p` (= `2^((p−1)/4)`).
const SQRT_M1: Fe = Fe([
    0xc4ee_1b27_4a0e_a0b0,
    0x2f43_1806_ad2f_e478,
    0x2b4d_0099_3dfb_d7a7,
    0x2b83_2480_4fc1_df0b,
]);
/// Exponent `(p + 3) / 8` (Quadratwurzel bei `p ≡ 5 (mod 8)`).
const EXP_P3_8: [u64; 4] = [
    0xffff_ffff_ffff_fffe,
    0xffff_ffff_ffff_ffff,
    0xffff_ffff_ffff_ffff,
    0x0fff_ffff_ffff_ffff,
];
/// Exponent `p − 2` (Inversion nach Fermat).
const EXP_P2: [u64; 4] = [
    0xffff_ffff_ffff_ffeb,
    0xffff_ffff_ffff_ffff,
    0xffff_ffff_ffff_ffff,
    0x7fff_ffff_ffff_ffff,
];

const ZERO: Fe = Fe([0, 0, 0, 0]);
const ONE: Fe = Fe([1, 0, 0, 0]);

impl Fe {
    /// Reduziert ein 512-Bit-Zahlenfeld modulo `p`.
    ///
    /// Nutzen `2²⁵⁶ ≡ 38 (mod p)`: die oberen vier Limbs werden mit 38
    /// multipliziert in die unteren gefaltet; ein allfälliger Überlauf wird
    /// erneut gefaltet, dann höchstens zweimal `p` abgezogen.
    fn from_wide(x: &[u64; 8]) -> Fe {
        let mut t = [0u64; 4];
        let mut carry: u128 = 0;
        for i in 0..4 {
            let v = x[i] as u128 + 38u128 * (x[i + 4] as u128) + carry;
            t[i] = v as u64;
            carry = v >> 64;
        }
        // Verbleibender Überlauf (≪ 2⁶⁴) ein weiteres Mal als 38·carry falten.
        let mut c = carry as u64;
        if c != 0 {
            let v = t[0] as u128 + 38u128 * (c as u128);
            t[0] = v as u64;
            c = (v >> 64) as u64;
            for slot in t[1..].iter_mut() {
                let vv = *slot as u128 + c as u128;
                *slot = vv as u64;
                c = (vv >> 64) as u64;
            }
        }
        // Jetzt `t < 2²⁵⁶`; auf `< p` einengen (bis zu zwei Subtraktionen).
        for _ in 0..2 {
            if ge_p(&t) {
                sub_p_inplace(&mut t);
            }
        }
        Fe(t)
    }

    /// Addiert zwei Körperelemente.
    fn add(&self, b: &Fe) -> Fe {
        let mut x = [0u64; 8];
        let mut carry = 0u64;
        let mut ab = self.0.iter().zip(b.0.iter());
        for slot in x[..4].iter_mut() {
            let (&a, &bb) = ab.next().unwrap();
            let v = a as u128 + bb as u128 + carry as u128;
            *slot = v as u64;
            carry = (v >> 64) as u64;
        }
        x[4] = carry;
        Fe::from_wide(&x)
    }

    /// Subtrahiert (`a − b mod p`), nicht-negativ durch Auffüllen mit `p`.
    fn sub(&self, b: &Fe) -> Fe {
        let mut t = [0u64; 4];
        let mut borrow = 0u64;
        let mut ab = self.0.iter().zip(b.0.iter());
        for slot in t.iter_mut() {
            let (&a, &bb) = ab.next().unwrap();
            let (d1, b1) = a.overflowing_sub(bb);
            let (d2, b2) = d1.overflowing_sub(borrow);
            *slot = d2;
            borrow = (b1 as u64) | (b2 as u64);
        }
        if borrow != 0 {
            let mut carry = 0u64;
            for (slot, &pv) in t.iter_mut().zip(P_LIMBS.iter()) {
                let v = *slot as u128 + pv as u128 + carry as u128;
                *slot = v as u64;
                carry = (v >> 64) as u64;
            }
        }
        Fe(t)
    }

    /// Multipliziert via Schulbuch 4×4 (u128-Akkumulation), dann `mod p`.
    fn mul(&self, b: &Fe) -> Fe {
        let mut x = [0u64; 8];
        for i in 0..4 {
            let mut carry = 0u128;
            for j in 0..4 {
                let v = x[i + j] as u128 + (self.0[i] as u128) * (b.0[j] as u128) + carry;
                x[i + j] = v as u64;
                carry = v >> 64;
            }
            x[i + 4] = carry as u64;
        }
        Fe::from_wide(&x)
    }

    /// Additiv-Inverses `−a mod p`.
    fn neg(&self) -> Fe {
        ZERO.sub(self)
    }

    /// `base^exp` (linksläufige Bit-Methode) für die Inversion und die Wurzel.
    fn pow(&self, exp: &[u64; 4]) -> Fe {
        let mut result = ONE;
        let mut started = false;
        for idx in (0..4).rev() {
            for bit in (0..64).rev() {
                if started {
                    result = result.mul(&result);
                }
                if (exp[idx] >> bit) & 1 == 1 {
                    result = if started { result.mul(self) } else { *self };
                    started = true;
                }
            }
        }
        result
    }

    /// Inversion `a⁻¹ = a^(p−2)` (a ≠ 0).
    fn invert(&self) -> Fe {
        self.pow(&EXP_P2)
    }

    /// Parität des reduzierten Werts (unterstes Bit).
    fn is_odd(&self) -> bool {
        self.0[0] & 1 == 1
    }

    /// Liest 32 Little-Endian-Bytes (oberstes Bit ignoriert); Wert `< 2²⁵⁵`.
    fn from_bytes_255(b: &[u8; 32]) -> Fe {
        let mut t = [0u64; 4];
        for i in 0..4 {
            let mut limb = 0u64;
            for k in 0..8 {
                limb |= (b[i * 8 + k] as u64) << (8 * k);
            }
            t[i] = limb;
        }
        // oberstes Bit (Vorzeichen) wurde außen abgetrennt; trotzdem auf < p
        // einengen für den Fall, dass das Ergebnis genau p überschreitet.
        for _ in 0..2 {
            if ge_p(&t) {
                sub_p_inplace(&mut t);
            }
        }
        Fe(t)
    }

    /// 32 Little-Endian-Bytes des reduzierten Werts.
    fn to_bytes(self) -> [u8; 32] {
        let mut out = [0u8; 32];
        for i in 0..4 {
            for k in 0..8 {
                out[i * 8 + k] = (self.0[i] >> (8 * k)) as u8;
            }
        }
        out
    }
}

/// Vergleicht ein Limb-Feld (256 Bit) mit `p`: true wenn `t ≥ p`.
fn ge_p(t: &[u64; 4]) -> bool {
    for i in (0..4).rev() {
        if t[i] > P_LIMBS[i] {
            return true;
        }
        if t[i] < P_LIMBS[i] {
            return false;
        }
    }
    true
}

/// Zieht `p` ab (nur aufrufen wenn `t ≥ p`).
fn sub_p_inplace(t: &mut [u64; 4]) {
    let mut borrow = 0u64;
    for (slot, &pv) in t.iter_mut().zip(P_LIMBS.iter()) {
        let (a, b1) = (*slot).overflowing_sub(pv);
        let (c, b2) = a.overflowing_sub(borrow);
        *slot = c;
        borrow = (b1 as u64) | (b2 as u64);
    }
}

// --- Edwards-Punkte (Projective Extended: X, Y, Z, T mit x=X/Z, y=Y/Z, xy=T/Z) --

#[derive(Clone, Copy)]
struct Pt {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

impl Pt {
    /// Neutraler Punkt (Identität) in extended-Koordinaten.
    const fn identity() -> Pt {
        Pt {
            x: ZERO,
            y: ONE,
            z: ONE,
            t: ZERO,
        }
    }

    /// Vereinheitlichte twisted-Edwards-Addition (a = −1, extended).
    fn add(&self, q: &Pt) -> Pt {
        let a = self.y.sub(&self.x).mul(&q.y.sub(&q.x));
        let b = self.y.add(&self.x).mul(&q.y.add(&q.x));
        let two_d = D.add(&D); // 2d mod p
        let c = self.t.mul(&q.t).mul(&two_d); // T1·2d·T2
        let two_z = self.z.mul(&q.z);
        let dval = two_z.add(&two_z); // 2·z1·z2
        let e = b.sub(&a);
        let f = dval.sub(&c);
        let g = dval.add(&c);
        let h = b.add(&a);
        Pt {
            x: e.mul(&f),
            y: g.mul(&h),
            z: f.mul(&g),
            t: e.mul(&h),
        }
    }

    /// Skalarmultiplikation `scalar · self` (right-to-left, Binär).
    fn scalar_mult(&self, scalar: &[u64; 4]) -> Pt {
        let mut acc = Pt::identity();
        let mut addend = *self;
        for &limb in scalar.iter() {
            for bit in 0..64 {
                if (limb >> bit) & 1 == 1 {
                    acc = acc.add(&addend);
                }
                addend = addend.add(&addend);
            }
        }
        acc
    }

    /// Komprimierte Kodierung: `y` little-endian, oberstes Bit = Parität von `x`.
    fn encode(&self) -> PublicKey {
        let zi = self.z.invert();
        let xn = self.x.mul(&zi);
        let yn = self.y.mul(&zi);
        let mut out = yn.to_bytes();
        if xn.is_odd() {
            out[31] |= 0x80;
        }
        out
    }

    /// Dekodiert einen komprimierten Punkt; `None`, wenn er nicht auf der Kurve
    /// liegt oder nicht kanonisch ist (fail-closed).
    fn decode(enc: &PublicKey) -> Option<Pt> {
        let mut bytes = *enc;
        let xsign = (bytes[31] >> 7) & 1;
        bytes[31] &= 0x7f;
        // Kanonizität: der y-Wert muss < p sein (vor Maskierung des Topbits).
        if !canon_255(&bytes) {
            return None;
        }
        let y = Fe::from_bytes_255(&bytes);
        let y2 = y.mul(&y);
        let u = y2.sub(&ONE);
        let v = D.mul(&y2).add(&ONE);
        // v muss invertierbar sein; v == 0 ⇒ kein Punkt.
        if v == ZERO {
            return None;
        }
        let xx = u.mul(&v.invert());
        let mut x = xx.pow(&EXP_P3_8);
        let mut x2 = x.mul(&x);
        if x2 != xx {
            // zweiter Ast: x² = −xx  ⇒  x ← x·√−1
            x = x.mul(&SQRT_M1);
            x2 = x.mul(&x);
        }
        if x2 != xx {
            return None; // kein Quadrat ⇒ kein Kurvenpunkt
        }
        if x.is_odd() as u8 != xsign {
            x = x.neg();
        }
        Some(Pt {
            x,
            y,
            z: ONE,
            t: x.mul(&y),
        })
    }
}

/// true wenn das Limb-Feld (oberstes Bit null) < p, sonst false.
fn canon_255(bytes: &[u8; 32]) -> bool {
    let mut t = [0u64; 4];
    for i in 0..4 {
        let mut limb = 0u64;
        for k in 0..8 {
            limb |= (bytes[i * 8 + k] as u64) << (8 * k);
        }
        t[i] = limb;
    }
    !ge_p(&t)
}

/// Basispunkt: `y = 4/5`, `x` positiv, Vorzeichenbit 0.
fn basepoint() -> Pt {
    // kanonische komprimierte Kodierung des Basispunkts (RFC 8032 §5.1).
    let mut enc = [0x66u8; 32];
    enc[0] = 0x58;
    // bytes[31] = 0x66 ⇒ Vorzeichenbit bereits 0.
    Pt::decode(&enc).expect("Basispunkt ist gültig")
}

// --- Skalar-Arithmetik modulo L -------------------------------------------

/// Gruppenordnung `L = 2²⁵² + 27742317777372353535851937790883648493`.
const L_LIMBS: [u64; 4] = [
    0x5812_631a_5cf5_d3ed,
    0x14de_f9de_a2f7_9cd6,
    0x0000_0000_0000_0000,
    0x1000_0000_0000_0000,
];

/// `a ≥ b` für 256-Bit-Limb-Felder.
fn ge_u256(a: &[u64; 4], b: &[u64; 4]) -> bool {
    for i in (0..4).rev() {
        if a[i] > b[i] {
            return true;
        }
        if a[i] < b[i] {
            return false;
        }
    }
    true
}

/// Zieht `b` von `a` ab (a ≥ b vorausgesetzt).
fn sub_u256(a: &mut [u64; 4], b: &[u64; 4]) {
    let mut borrow = 0u64;
    for (slot, &bv) in a.iter_mut().zip(b.iter()) {
        let (x, b1) = (*slot).overflowing_sub(bv);
        let (y, b2) = x.overflowing_sub(borrow);
        *slot = y;
        borrow = (b1 as u64) | (b2 as u64);
    }
}

/// Reduziert ein 512-Bit-Feld modulo `L` (Bit-für-Bit-langdivision).
fn mod_l(x: &[u64; 8]) -> [u64; 4] {
    let mut r = [0u64; 4];
    for i in (0..512).rev() {
        // r ← (r << 1) | bit_i(x)
        let bit = (x[i / 64] >> (i % 64)) & 1;
        let mut carry = bit;
        for slot in r.iter_mut() {
            let nv = (*slot << 1) | (carry & 1);
            carry = *slot >> 63;
            *slot = nv;
        }
        if ge_u256(&r, &L_LIMBS) {
            sub_u256(&mut r, &L_LIMBS);
        }
    }
    r
}

/// Liest bis zu 32 Little-Endian-Bytes als `[u64; 4]`.
fn le_to_u256(b: &[u8]) -> [u64; 4] {
    let mut t = [0u64; 4];
    let mut bytes = [0u8; 32];
    let n = b.len().min(32);
    bytes[..n].copy_from_slice(&b[..n]);
    for i in 0..4 {
        let mut limb = 0u64;
        for k in 0..8 {
            limb |= (bytes[i * 8 + k] as u64) << (8 * k);
        }
        t[i] = limb;
    }
    t
}

/// Liest 64 Little-Endian-Bytes als 512-Bit-Feld (für `H`-Reduktion mod L).
fn le_to_u512(b: &[u8; 64]) -> [u64; 8] {
    let mut t = [0u64; 8];
    for i in 0..8 {
        let mut limb = 0u64;
        for k in 0..8 {
            limb |= (b[i * 8 + k] as u64) << (8 * k);
        }
        t[i] = limb;
    }
    t
}

/// `a · b mod L` für Skalare `< L` (Produkt < 2⁵⁰⁶ ⇒ 8 Limbs, dann `mod_l`).
fn mul_mod_l(a: &[u64; 4], b: &[u64; 4]) -> [u64; 4] {
    let mut x = [0u64; 8];
    for i in 0..4 {
        let mut carry = 0u128;
        for j in 0..4 {
            let v = x[i + j] as u128 + (a[i] as u128) * (b[j] as u128) + carry;
            x[i + j] = v as u64;
            carry = v >> 64;
        }
        x[i + 4] = carry as u64;
    }
    mod_l(&x)
}

/// `a + b mod L` für Skalare `< L` (Summe < 2L ⇒ eine bedingte Subtraktion).
fn add_mod_l(a: &[u64; 4], b: &[u64; 4]) -> [u64; 4] {
    let mut r = [0u64; 4];
    let mut carry = 0u64;
    for i in 0..4 {
        let v = a[i] as u128 + b[i] as u128 + carry as u128;
        r[i] = v as u64;
        carry = (v >> 64) as u64;
    }
    if carry != 0 || ge_u256(&r, &L_LIMBS) {
        sub_u256(&mut r, &L_LIMBS);
    }
    r
}

/// Klammert einen 32-Byte-Hash-Auszug zu einem Skalar (RFC 8032 §5.1).
fn clamp(b: &[u8]) -> [u64; 4] {
    let mut a = le_to_u256(b);
    a[0] &= !7; // unterste drei Bits null
    a[3] &= (1u64 << 63) - 1; // Bit 255 löschen
    a[3] |= 1u64 << 62; // Bit 254 setzen
    a
}

/// Ein 32-Limb-Skalar in little-endian Bytes.
fn scalar_to_bytes(a: &[u64; 4]) -> [u8; 32] {
    let mut out = [0u8; 32];
    for i in 0..4 {
        for k in 0..8 {
            out[i * 8 + k] = (a[i] >> (8 * k)) as u8;
        }
    }
    out
}

// --- Öffentliche API -------------------------------------------------------

/// Leitet den Public-Key vom geheimen Samen ab.
pub fn public_key(secret: &SecretKey) -> PublicKey {
    let h = crate::sha::sha512(secret);
    let a = clamp(&h[..32]);
    basepoint().scalar_mult(&a).encode()
}

/// Signiert eine Nachricht (`msg`) mit dem geheimen Samen (RFC 8032 §5.1).
///
/// RosS nutzt „hash-then-sign": Der Aufrufer übergibt als `msg` den 32-Byte-
/// SHA-256-Digest der signierten Region; Ed25519 behandelt ihn als Nachricht.
pub fn sign(secret: &SecretKey, msg: &[u8]) -> Signature {
    let h = crate::sha::sha512(secret);
    let a = clamp(&h[..32]);
    let pk = basepoint().scalar_mult(&a).encode();

    // r = H(prefix ‖ msg) mod L
    let mut hc = Sha512::new();
    hc.update(&h[32..]);
    hc.update(msg);
    let rh = hc.finalize();
    let r = mod_l(&le_to_u512(&rh));

    // R = r·B
    let cap = basepoint().scalar_mult(&r);
    let r_enc = cap.encode();

    // k = H(R ‖ A ‖ msg) mod L
    let mut hk = Sha512::new();
    hk.update(&r_enc);
    hk.update(&pk);
    hk.update(msg);
    let kh = hk.finalize();
    let k = mod_l(&le_to_u512(&kh));

    // S = (r + k·a) mod L
    let s = add_mod_l(&r, &mul_mod_l(&k, &a));

    let mut sig = [0u8; 64];
    sig[..32].copy_from_slice(&r_enc);
    sig[32..].copy_from_slice(&scalar_to_bytes(&s));
    sig
}

/// Prüft eine Signatur (`fail-closed`: ungültige Punkte/Signaturen ⇒ false).
pub fn verify(public: &PublicKey, msg: &[u8], sig: &Signature) -> bool {
    // S muss < L sein (sonst malleable/ungültig).
    let s_bytes: [u8; 32] = match sig[32..].try_into() {
        Ok(v) => v,
        Err(_) => return false,
    };
    let s = le_to_u256(&s_bytes);
    if ge_u256(&s, &L_LIMBS) {
        return false;
    }
    // R und A dekodieren (nicht kanonisch / nicht auf Kurve ⇒ false).
    let r_enc: [u8; 32] = match sig[..32].try_into() {
        Ok(v) => v,
        Err(_) => return false,
    };
    let big_r = match Pt::decode(&r_enc) {
        Some(p) => p,
        None => return false,
    };
    let a = match Pt::decode(public) {
        Some(p) => p,
        None => return false,
    };
    // k = H(R ‖ A ‖ msg) mod L
    let mut hk = Sha512::new();
    hk.update(&r_enc);
    hk.update(public);
    hk.update(msg);
    let kh = hk.finalize();
    let k = mod_l(&le_to_u512(&kh));

    // Gleichung [S]·B = R + [k]·A in komprimierter Form vergleichen.
    let lhs = basepoint().scalar_mult(&s);
    let rhs = big_r.add(&a.scalar_mult(&k));
    lhs.encode() == rhs.encode()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }
    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    struct Vektor {
        sk: &'static str,
        msg: &'static str,
        pk: &'static str,
        sig: &'static str,
    }

    // RFC 8032 §7.1 TEST 1/2; TEST 3 gegen OpenSSL 3.5.10 validiert.
    const VEKTOREN: [Vektor; 3] = [
        Vektor {
            sk: "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
            msg: "",
            pk: "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
            sig: "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
        },
        Vektor {
            sk: "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
            msg: "72",
            pk: "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
            sig: "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
        },
        Vektor {
            sk: "c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7",
            msg: "af82",
            pk: "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
            sig: "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
        },
    ];

    #[test]
    fn ed25519_goldvektoren() {
        for (i, v) in VEKTOREN.iter().enumerate() {
            let sk: SecretKey = unhex(v.sk).try_into().unwrap();
            let msg = unhex(v.msg);
            let pk = public_key(&sk);
            assert_eq!(hex(&pk), v.pk, "PK bei Vektor {i}");
            let sig = sign(&sk, &msg);
            assert_eq!(hex(&sig), v.sig, "SIG bei Vektor {i}");
            assert!(verify(&pk, &msg, &sig), "Verify bei Vektor {i}");
        }
    }

    #[test]
    fn bitflip_und_fremdsignatur_werden_verworfen() {
        let sk: SecretKey = unhex(VEKTOREN[0].sk).try_into().unwrap();
        let pk = public_key(&sk);
        let msg = b"nachricht";
        let sig = sign(&sk, msg);
        assert!(verify(&pk, msg, &sig));
        // Bitflip in R und in S jeweils ⇒ Verwerfung.
        let mut bad_r = sig;
        bad_r[0] ^= 1;
        assert!(!verify(&pk, msg, &bad_r), "R-Bitflip muss verwerfen");
        let mut bad_s = sig;
        bad_s[40] ^= 1;
        assert!(!verify(&pk, msg, &bad_s), "S-Bitflip muss verwerfen");
        // verfälschte Nachricht ⇒ Verwerfung.
        assert!(
            !verify(&pk, b"ANDERE", &sig),
            "andere Nachricht muss verwerfen"
        );
        // fremder Public-Key ⇒ Verwerfung.
        let sk2: SecretKey = unhex(VEKTOREN[1].sk).try_into().unwrap();
        assert!(
            !verify(&public_key(&sk2), msg, &sig),
            "fremder PK muss verwerfen"
        );
    }

    #[test]
    fn nicht_kanonischer_oeffentlicher_schluessel_ist_ungueltig() {
        // y ≡ 0, Vorzeichenbit 0: p selbst (nicht kanonisch) ⇒ decode schlägt fehl.
        let mut bogus = [0u8; 32];
        bogus[0] = 0x13; // 2²⁵⁵ − 19 in unterem Limb: …ffed; hier absichtlich >= p
        bogus[1..31].fill(0xff);
        bogus[31] = 0x7f;
        // Dieser Wert ist ≡ 0 mod p (p−p? nein: 2²⁵⁵−19 = p ⇒ ≡ 0). Punkt ungueltig.
        let msg = b"x";
        let sig = [0u8; 64];
        assert!(
            !verify(&bogus, msg, &sig),
            "nicht-kanonischer Schluessel muss fail-closed verworfen werden"
        );
    }

    #[test]
    fn skalarmult_basis_mit_ordnung_l_ist_identitaet() {
        // [L]·B = Identität ⇒ Kodierung 01 00 … 00.
        let l = L_LIMBS;
        let enc = basepoint().scalar_mult(&l).encode();
        let mut erwartet = [0u8; 32];
        erwartet[0] = 1;
        assert_eq!(enc, erwartet);
    }
}
