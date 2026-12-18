//! Passwort-Haertung (M3-7): salted, iterierte SHA-256-Kette.
//!
//! Bewusst ein benannter Platzhalter mit klarer Ansage: dies ist **kein**
//! speicherverhartender KDF (Argon2/Bcrypt). Fuer das Kontentop auf der
//! Testplatte genuegt die Kette — Salz und Rundenzahl stehen im Datensatz,
//! damit eine spaetere echte KDF die Konten migrieren kann, ohne die
//! Plattenform unlesbar zu machen. Wer die KDF erharten will, tauscht nur
//! dieses Modul; `nutzer.rs` bleibt, wie es ist.

use crate::sha256::Sha256 as Hasher;

/// Untergrenze der Runden — ein Datensatz mit weniger ist verdaechtig
/// (Downgrade) und wird abgelehnt.
pub const RUNDEN_MIN: u32 = 1_000;

/// Obergrenze der Runden — ein geschmiedeter Datensatz darf den Login
/// nicht in einen Dauerhash versenken (DoS an der Anschlagtafel).
pub const RUNDEN_MAX: u32 = 1_000_000;

/// Hausnummer fuer neu angelegte Konten.
pub const RUNDEN_DEFAULT: u32 = 10_000;

/// `h0 = SHA256(salt || passwort)`, dann `h_{n+1} = SHA256(h_n || passwort)`
/// ueber `runden` Schritte, zuletzt `SHA256(h || salt)`. Die Salz-Zugaben
/// am Anfang und am Ende verhindern, dass identische Passwoerter mit
/// identischem Salt dasselbe Bild abgeben wie eine rohe Kette.
pub fn haerten(passwort: &[u8], salt: &[u8; 16], runden: u32) -> [u8; 32] {
    let mut h = {
        let mut s = Hasher::neu();
        s.schiebe(salt);
        s.schiebe(passwort);
        s.daumen()
    };
    for _ in 0..runden {
        let mut s = Hasher::neu();
        s.schiebe(&h);
        s.schiebe(passwort);
        h = s.daumen();
    }
    let mut s = Hasher::neu();
    s.schiebe(&h);
    s.schiebe(salt);
    s.daumen()
}

/// Vergleich ohne zeitliche Abhaengigkeit vom ersten falschen Byte — ein
/// Angreifer am Login liest daran nichts ueber das Passwort.
pub fn gleich_kz(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut unterschied = 0u8;
    for i in 0..32 {
        unterschied |= a[i] ^ b[i];
    }
    unterschied == 0
}
