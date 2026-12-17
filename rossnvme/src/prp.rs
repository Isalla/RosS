//! PRP-Aufbau (Physical Region Pages): die einzige Art, dem Controller
//! Puffer zu zeigen. Regel des Protokolls: Puffer muessen doppelt
//! (4-Byte-)ausgerichtet sein; die erste Seite darf einen Versatz haben,
//! alle weiteren muessen am Seitenanfang beginnen.
//!
//! Ross rechnet den Bedarf selbst aus — der Treiber baut den Plan, bevor ein
//! Kommando die Hand verlaesst, und lehnt Unmoegliches benannt ab
//! ([`PrpFehler`]). Der Plan kennt nur Ganzzahl-Adressen; welche davon die
//! Naht wirklich bedienen kann, entscheidet der Aufrufer (Mock: sein
//! Speicherfenster, Kernel: der Identitaetsspeicher).

use alloc::vec::Vec;

/// Grund der Ablehnung.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrpFehler {
    /// Laenge null — ueber nichts soll der Controller nicht staunen.
    Leer,
    /// Start nicht 4-byte-ausgerichtet.
    FalschAusgerichtet,
    /// Zu viele Seiten fuer eine PRP-Liste in einer Seite (Obergrenze:
    /// Seiten/8 Eintraege) oder ueberhaupt.
    ListeZuGross,
    /// Adress-/Laengenrechnung ueberlief.
    Ueberlauf,
}

/// Der fertige Plan: was in SQE-Feld PRP1, was in PRP2 gehoert, und — wenn
/// noetig — die Seitenanfangs-Adressen der Liste (in Reihenfolge).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub prp1: u64,
    /// Direktadresse (2 Seiten) oder Listenadresse — der Aufrufer setzt die
    /// Listenadresse erst ein, wenn `liste` beguertigt wurde.
    pub prp2: Option<u64>,
    /// Seitenanfaenge ab Seite 2; leer, wenn keine Liste noetig ist.
    /// Der Treiber schiebt diesen Rumpf in eine geleaste Seite und zeigt
    /// PRP2 darauf.
    pub liste: Vec<u64>,
}

/// Seitenanzahl, die [start, start+len) beruehrt. `seite` ist eine Zweier-
/// potenz ab 4096.
fn seiten(start: u64, lenge: usize, seite: u64) -> Result<u64, PrpFehler> {
    let off = start % seite;
    let gesamt = lenge
        .checked_add(off as usize)
        .ok_or(PrpFehler::Ueberlauf)?;
    Ok(gesamt.div_ceil(seite as usize) as u64)
}

/// Maximale Seitenzahl, die noch durch eine PRP-Liste in einer Seite passt
/// (PRP1 deckt die erste Seite selbst ab).
pub fn max_seiten(seite: usize) -> usize {
    1 + seite / 8
}

/// Baut den Plan fuer `lenge` Bytes ab `start` (physisch). `seite` =
/// Daten-Seitengroesse (2^(12+MPS)).
pub fn bauen(start: u64, lenge: usize, seite: usize) -> Result<Plan, PrpFehler> {
    if lenge == 0 {
        return Err(PrpFehler::Leer);
    }
    if !start.is_multiple_of(4) {
        return Err(PrpFehler::FalschAusgerichtet);
    }
    let seite_u64 = u64::try_from(seite).map_err(|_| PrpFehler::Ueberlauf)?;
    let n = seiten(start, lenge, seite_u64)?;
    if n as usize > max_seiten(seite) {
        return Err(PrpFehler::ListeZuGross);
    }
    let off = start % seite_u64;
    let zweites = start
        .checked_sub(off)
        .and_then(|b| b.checked_add(seite_u64))
        .ok_or(PrpFehler::Ueberlauf)?;
    match n {
        1 => Ok(Plan {
            prp1: start,
            prp2: None,
            liste: Vec::new(),
        }),
        2 => Ok(Plan {
            prp1: start,
            prp2: Some(zweites),
            liste: Vec::new(),
        }),
        _ => {
            // Seitenanfaenge ab Seite 2; PRP2 wird spater die Listenadresse.
            let mut liste = Vec::with_capacity(n as usize - 1);
            let mut a = zweites;
            for _ in 1..n {
                liste.push(a);
                a = a.checked_add(seite_u64).ok_or(PrpFehler::Ueberlauf)?;
            }
            Ok(Plan {
                prp1: start,
                prp2: None, // der Treiber fuellt sie mit der Seitenselektion
                liste,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: usize = 4096;

    #[test]
    fn ablehnungen_sind_benannt() {
        assert_eq!(bauen(0x1000, 0, S), Err(PrpFehler::Leer));
        assert_eq!(bauen(0x1002, 4, S), Err(PrpFehler::FalschAusgerichtet));
        // 513 Seiten gehen (1 + 4096/8), 514 nicht.
        assert!(bauen(0x10000, 513 * S, S).is_ok());
        assert_eq!(bauen(0x10000, 514 * S, S), Err(PrpFehler::ListeZuGross));
    }

    #[test]
    fn eine_seite_ohne_prp2() {
        let p = bauen(0x1000, 100, S).unwrap();
        assert_eq!(p.prp1, 0x1000);
        assert_eq!(p.prp2, None);
        assert!(p.liste.is_empty());
        // Exakt eine volle Seite bei Versatz 0 traegt noch.
        let p = bauen(0x1000, S, S).unwrap();
        assert_eq!(p.prp2, None);
    }

    #[test]
    fn zwei_seiten_adressieren_den_seitenanfang() {
        // Versatz 4000, 2048 Bytes: beruehrt zwei Seiten.
        let p = bauen(0x1000 + 4000, 2048, S).unwrap();
        assert_eq!(p.prp1, 0x1000 + 4000);
        assert_eq!(p.prp2, Some(0x2000)); // Seitenanfang der zweiten
        assert!(p.liste.is_empty());
        // Sauber zwei volle Seiten ohne Versatz: zweite Seite direkt.
        let p = bauen(0x10000, 2 * S, S).unwrap();
        assert_eq!(p.prp2, Some(0x11000));
    }

    #[test]
    fn liste_traegt_ab_der_dritten_seite() {
        // 4 Seiten Bedarf: PRP2 wird Liste, Eintraege = Seitenanfaenge 2..4.
        let p = bauen(0x8000, 4 * S, S).unwrap();
        assert_eq!(p.prp1, 0x8000);
        assert_eq!(p.prp2, None); // Adresse vergibt der Treiber
        assert_eq!(p.liste, vec![0x9000, 0xA000, 0xB000]);
        assert_eq!(p.liste.len(), 3);
    }
}
