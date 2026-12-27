//! Rahmen für Tafel-Dateien auf Medien und im Standgebiet (M21-2-B).
//!
//! Die Tafel selbst ist [`tafel`](super::tafel)-formatiert (ROSTAF); dieser
//! Modul legt nur den **Rahmen** darum: 20 Byte Kopf —
//!
//! ```text
//! [0..8)   Magie         8 B   (unterscheidet Kandidat vom Stand)
//! [8..16)  seq            u64  (Kandidat: 0 — Stand: seq der gespeicherten Tafel)
//! [16..20) Leib-Länge    u32  (Bytezahl der ROSTAF-Datei direkt nach dem Kopf)
//! [20..)   Leib                         (genau die Leib-Länge Bytes)
//! ```
//!
//! Der Rahmen ist bewusst trivial: er **entscheidet nichts** — er trägt nur
//! Bytes und ihren Kopf. Gültigkeit prüft ausschließlich
//! [`lese_tafel`](super::tafel::lese_tafel) samt Quorum-Regel; was hier durch
//! kommt, ist noch lange keine neue Wurzel (§17: Rahmen ≠ Recht).
//!
//! Zwei Magien, zwei Rollen (docs/39: „Tafel und Urkunden sind **Dateien auf
//! Medien**"):
//!
//! * [`KANDIDAT_MAGIE`] — Tafel-Kandidat auf einem Wechselmedium (gefragt,
//!   nie automatisch angenommen — S-5).
//! * [`STAND_MAGIE`] — der gespeicherte Stand auf der State-Partition
//!   (dasselbe Rückgrat wie das Journal: seq gegen Kopf geprüft).
//!
//! `no_std`, kein I/O — lesen und schreiben tut der Kernel.

use alloc::vec::Vec;

/// Magie eines Kandidaten-Rahmens auf dem Wechselmedium.
pub const KANDIDAT_MAGIE: &[u8; 8] = b"ROSSAFK1";

/// Magie des gespeicherten Tafelstands (State-Partition).
pub const STAND_MAGIE: &[u8; 8] = b"ROSSAFV1";

/// Magie des **Bodens** — des gemerkten höchsten je geltenden `seq` (M21-2-B:
/// derselbe Anti-Rollback-Gedanke wie `boden_nonce` in `rossblk::zustand`).
pub const BODEN_MAGIE: &[u8; 8] = b"ROSSAFB1";

/// Bytezahl des Rahmenskopfs (Magie + seq + Leib-Länge).
pub const KOPF_BYTES: usize = 20;

/// Jeder denkbare Rahmenfehler — benannt, nie geraten (§17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rahmenfehler {
    /// Die Magie passt nicht — dieser Rahmen gehört dieser Rolle nicht.
    MagieFremd,
    /// Der Kopf ist kürzer als 20 Byte — nichts zu deuten.
    KopfZuKurz,
    /// Der Kopf nennt mehr Leib, als der Rahmen trägt (abgeschnitten).
    LeibFehlt {
        /// berufene Leib-Länge
        berufen: usize,
        /// tatsächlich vorhandene Leib-Bytes
        vorhanden: usize,
    },
    /// Der Kopf nennt null Leib — eine leere Tafel ist nie gemeint.
    LeibNull,
}

/// Baut den vollen Rahmen (Kopf ‖ Leib) als zusammenhängende Bytes.
pub fn rahmen_bauen(magie: &[u8; 8], seq: u64, leib: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(KOPF_BYTES + leib.len());
    out.extend_from_slice(magie);
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&(leib.len() as u32).to_le_bytes());
    out.extend_from_slice(leib);
    out
}

/// Liest nur den Kopf (erste [`KOPF_BYTES`] Byte eines Rahmens) und liefert
/// `(seq, Leib-Länge)` — für Leser, die den Leib erst noch heranschaffen
/// müssen (der Kernel liest Kopf- und Leib-Sektoren getrennt).
pub fn kopf_lesen(kopf: &[u8], magie: &[u8; 8]) -> Result<(u64, usize), Rahmenfehler> {
    if kopf.len() < KOPF_BYTES {
        return Err(Rahmenfehler::KopfZuKurz);
    }
    if &kopf[0..8] != magie {
        return Err(Rahmenfehler::MagieFremd);
    }
    let seq = u64::from_le_bytes(kopf[8..16].try_into().expect("16-8 = 8"));
    let len = u32::from_le_bytes(kopf[16..20].try_into().expect("20-16 = 4")) as usize;
    if len == 0 {
        return Err(Rahmenfehler::LeibNull);
    }
    Ok((seq, len))
}

/// Liest einen **vollständigen** Rahmen und liefert `(seq, Leib)` — der
/// Leib-Schnitt endet exakt mit `rahmen` (Restbytes über der berufenen Länge
/// sind erlaubt, z. B. Sektor-Auffüllung; ein fehlender Leib ist einer nie).
pub fn rahmen_lesen<'a>(
    rahmen: &'a [u8],
    magie: &[u8; 8],
) -> Result<(u64, &'a [u8]), Rahmenfehler> {
    let (seq, len) = kopf_lesen(rahmen, magie)?;
    if rahmen.len() - KOPF_BYTES < len {
        return Err(Rahmenfehler::LeibFehlt {
            berufen: len,
            vorhanden: rahmen.len() - KOPF_BYTES,
        });
    }
    Ok((seq, &rahmen[KOPF_BYTES..KOPF_BYTES + len]))
}

/// Baut den **Boden**-Rahmen: der gemerkte höchste `seq`, der hier je galt
/// (Anti-Rollback, derselbe Gedanke wie `boden_nonce` in `rossblk::zustand`).
/// Der Leib ist ein Byte `0xA1` — ein Wert, den kein Tafel-Leib haben kann,
/// damit ein vertauschter Rahmen sofort als fremd auffällt.
pub fn boden_bauen(seq: u64) -> Vec<u8> {
    rahmen_bauen(BODEN_MAGIE, seq, &[0xA1])
}

/// Liest einen Boden-Rahmen und liefert den gemerkten `seq`. Ein fremder,
/// abgeschnittener oder anders gefüllter Rahmen ist ein benannter Fehler —
/// nie schweigend Null (§17).
pub fn boden_lesen(boden: &[u8]) -> Result<u64, Rahmenfehler> {
    let (seq, leib) = rahmen_lesen(boden, BODEN_MAGIE)?;
    if leib[0] != 0xA1 {
        return Err(Rahmenfehler::MagieFremd);
    }
    Ok(seq)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEIB: &[u8] = b"ROSTAF-attrappe-mit-bytes";

    #[test]
    fn rahmen_hin_und_zurueck() {
        let v = rahmen_bauen(KANDIDAT_MAGIE, 7, LEIB);
        assert_eq!(v.len(), KOPF_BYTES + LEIB.len());
        let (seq, leib) = rahmen_lesen(&v, KANDIDAT_MAGIE).expect("liest sich");
        assert_eq!(seq, 7);
        assert_eq!(leib, LEIB);
        // Der Kopf allein reicht für die Leservorbereitung.
        assert_eq!(kopf_lesen(&v, KANDIDAT_MAGIE).unwrap(), (7, LEIB.len()));
    }

    #[test]
    fn fremde_magie_ist_fremd() {
        let v = rahmen_bauen(KANDIDAT_MAGIE, 1, LEIB);
        assert_eq!(rahmen_lesen(&v, STAND_MAGIE), Err(Rahmenfehler::MagieFremd));
        assert_eq!(kopf_lesen(&v, STAND_MAGIE), Err(Rahmenfehler::MagieFremd));
    }

    #[test]
    fn kurzung_und_leere_sind_benannt() {
        assert_eq!(
            kopf_lesen(b"kurz", KANDIDAT_MAGIE),
            Err(Rahmenfehler::KopfZuKurz)
        );
        let leer = rahmen_bauen(STAND_MAGIE, 3, &[]);
        assert_eq!(kopf_lesen(&leer, STAND_MAGIE), Err(Rahmenfehler::LeibNull));
        let v = rahmen_bauen(KANDIDAT_MAGIE, 2, LEIB);
        let abgeschnitten = &v[..v.len() - 3];
        assert_eq!(
            rahmen_lesen(abgeschnitten, KANDIDAT_MAGIE),
            Err(Rahmenfehler::LeibFehlt {
                berufen: LEIB.len(),
                vorhanden: LEIB.len() - 3,
            })
        );
    }

    #[test]
    fn fuellung_hinter_dem_leib_stoert_nicht() {
        let mut v = rahmen_bauen(KANDIDAT_MAGIE, 9, LEIB);
        v.extend_from_slice(&[0u8; 470]); // Sektor-Auffüllung, wie der Kernel sie schreibt
        let (seq, leib) = rahmen_lesen(&v, KANDIDAT_MAGIE).expect("liest sich");
        assert_eq!(seq, 9);
        assert_eq!(leib, LEIB);
    }
}
