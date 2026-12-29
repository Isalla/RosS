//! Muster-Report (M16-3/V8): die Zusammenschau der Fund-Gruppen.
//!
//! Ein einzelner Fund ist ein Ereignis — der Report wird erst zur
//! **Anomalie**, wenn derselbe Journal-Stand mehrere unabhängige
//! Fund-Gruppen trägt (docs/34: „Kombination S-2 + S-6 + M15-Funde").
//! Die Schwelle ist eine Konstante, kein versteckter Wert:
//! [`GRUPPEN_MIN`] Gruppen im betrachteten Fenster ⇒ ein [`Muster`].
//!
//! Die Gruppen (Namen sind die selben an Konsole, Karte und Journal —
//! §18-Parität):
//!
//! - [`GRUPPE_AUSFUEHRUNG`] — die Ausführungspforte (M15): fremde Quelle,
//!   abgewiesene Signatur, EPT-Verletzung.
//! - [`GRUPPE_STURM`] — der Änderungswächter (S-2): das Lösch-/Schreibmuster.
//! - [`GRUPPE_KOEDER`] — das Köderfeld (S-6): ein angetroffener Lockvogel.
//!
//! Leitplanken:
//! * **Kein Eigenfeuer.** Sätze der Art [`Art::Musterbericht`] zählen nie
//!   mit — der Report darf sich nicht selbst zur Anomalie hochziehen.
//! * **Kein Rat.** Arten außerhalb dieser drei Gruppen (Systemstart,
//!   Tafelwechsel, Journal-Not, Sonstiges, Unbekanntes) werden nicht
//!   gedeutet; sie berühren die Zählung nicht (§17).
//! * **Ein Befund, keine Strafe.** Das Muster beschreibt nur, was im
//!   Fenster steht; Handeln und Melden bleiben beim Aufrufer (S-5).

use crate::satz::{Art, Satz};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Gruppe Ausführungspforte (M15): [`Art::FremdeQuelle`],
/// [`Art::SignaturAbgewiesen`], [`Art::EptVerletzung`].
pub const GRUPPE_AUSFUEHRUNG: u8 = 1 << 0;
/// Gruppe Änderungswächter (S-2): [`Art::LoeschMuster`].
pub const GRUPPE_STURM: u8 = 1 << 1;
/// Gruppe Köderfeld (S-6): [`Art::KoederTreffer`].
pub const GRUPPE_KOEDER: u8 = 1 << 2;

/// Schwelle (dokumentiert, nicht versteckt): erst ab so vielen
/// vertretenen Gruppen meldet [`betrachte`] ein Muster. Eine einzelne
/// Gruppe bleibt ein Ereignis — ein einsamer Treffer ist keine Anomalie.
pub const GRUPPEN_MIN: u32 = 2;

/// Der Kurzname einer Gruppe — dasselbe Wort an Konsole, Karte und Journal.
pub fn gruppen_name(gruppe: u8) -> &'static str {
    match gruppe {
        GRUPPE_AUSFUEHRUNG => "Ausfuehrung",
        GRUPPE_STURM => "Schreibsturm",
        GRUPPE_KOEDER => "Koederfeld",
        _ => "unbekannte Gruppe",
    }
}

/// Die in einer Satzfolge erkannte Anomalie: welche Gruppen vertreten
/// sind und wie viele Sätze je Gruppe standen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Muster {
    /// Bitmenge der vertretenen Gruppen.
    pub gruppen: u8,
    /// Sätze je Gruppe: [Ausführung, Sturm, Köder] — Reihenfolge wie die
    /// Bitwerte 1, 2, 4.
    pub funde: [usize; 3],
    /// Folge-Nummer des neuesten mitgezählten Satzes (`None`-Sätze zählen
    /// nicht mit).
    pub letzter_seq: u64,
}

impl Muster {
    /// Ist diese Gruppe vertreten?
    pub fn traegt(&self, gruppe: u8) -> bool {
        self.gruppen & gruppe != 0
    }

    /// Zahl der vertretenen Gruppen.
    pub fn gruppen_anzahl(&self) -> u32 {
        self.gruppen.count_ones()
    }

    /// Zahl der mitgezählten Sätze über alle Gruppen.
    pub fn funde_gesamt(&self) -> usize {
        self.funde[0] + self.funde[1] + self.funde[2]
    }

    /// Funde je Gruppe (benannt); unbekannte Gruppe meldet 0.
    pub fn funde_der(&self, gruppe: u8) -> usize {
        match gruppe {
            GRUPPE_AUSFUEHRUNG => self.funde[0],
            GRUPPE_STURM => self.funde[1],
            GRUPPE_KOEDER => self.funde[2],
            _ => 0,
        }
    }

    /// Die vertretenen Gruppen, je einmal, in fester Reihenfolge
    /// (Ausführung, Sturm, Köder) — die Namenzeile der Karte und der
    /// Konsole wird aus genau diesen Worten gebaut.
    pub fn namen(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        for g in [GRUPPE_AUSFUEHRUNG, GRUPPE_STURM, GRUPPE_KOEDER] {
            if self.traegt(g) {
                out.push(gruppen_name(g));
            }
        }
        out
    }
}

/// Zu welcher Angriffs-Gruppe gehört ein Satz? Nur die drei bekannten
/// Gruppen zählen; alles Übrige — auch [`Art::Musterbericht`] — ist hier
/// `None` und berührt die Zählung nicht (§17, kein Eigenfeuer).
pub fn gruppe_eines(satz: &Satz) -> Option<u8> {
    match satz.art {
        Art::FremdeQuelle | Art::SignaturAbgewiesen | Art::EptVerletzung => {
            Some(GRUPPE_AUSFUEHRUNG)
        }
        Art::LoeschMuster => Some(GRUPPE_STURM),
        Art::KoederTreffer => Some(GRUPPE_KOEDER),
        _ => None,
    }
}

/// Betrachtet eine Satzfolge (ältester → neuester, wie
/// [`crate::Journal::fenster`]) und meldet das Muster, wenn die Schwelle
/// erreicht ist: mindestens [`GRUPPEN_MIN`] verschiedene Gruppen.
/// Darunter: `None` — keine Karte, kein Report, kein Wort der Täuschung.
pub fn betrachte(saetze: &[Satz]) -> Option<Muster> {
    let mut gruppen = 0u8;
    let mut funde = [0usize; 3];
    let mut letzter_seq = 0u64;
    for s in saetze {
        let Some(g) = gruppe_eines(s) else { continue };
        let idx = match g {
            GRUPPE_AUSFUEHRUNG => 0,
            GRUPPE_STURM => 1,
            _ => 2,
        };
        funde[idx] = funde[idx].saturating_add(1);
        gruppen |= g;
        letzter_seq = letzter_seq.max(s.seq);
    }
    if gruppen.count_ones() < GRUPPEN_MIN {
        return None;
    }
    Some(Muster {
        gruppen,
        funde,
        letzter_seq,
    })
}

/// Ein Gruppenteil der Report-Zeile: „Name (n Fund[e])" — 1 Fund
/// einseitig, sonst mehrseitig.
fn teil(name: &'static str, funde: usize) -> String {
    if funde == 1 {
        format!("{name} (1 Fund)")
    } else {
        format!("{name} ({funde} Funde)")
    }
}

/// Die eine Report-Zeile: dieselben Worte auf Konsole, Karte und im
/// Journal (§18-Parität). Sie beginnt immer mit „Anomalie: " und nennt
/// jede vertretene Gruppe mit ihrer Fundzahl.
pub fn bericht_zeile(m: &Muster) -> String {
    let mut s = String::from("Anomalie: ");
    s.push_str(&zeile(m));
    s
}

/// Die Gruppenliste ohne das Präfix „Anomalie: " — für Kartenzeilen, die
/// das Wort schon in der Überschrift tragen.
pub fn zeile(m: &Muster) -> String {
    let mut teile = Vec::new();
    if m.traegt(GRUPPE_AUSFUEHRUNG) {
        teile.push(teil(gruppen_name(GRUPPE_AUSFUEHRUNG), m.funde[0]));
    }
    if m.traegt(GRUPPE_STURM) {
        teile.push(teil(gruppen_name(GRUPPE_STURM), m.funde[1]));
    }
    if m.traegt(GRUPPE_KOEDER) {
        teile.push(teil(gruppen_name(GRUPPE_KOEDER), m.funde[2]));
    }
    teile.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Journal;
    use alloc::vec;

    fn satz(j: &mut Journal, art: Art, text: &str) {
        j.schreibe(art, crate::Quelle::RossBlk, text.as_bytes(), None);
    }

    fn fenster_stück(saetze: &[(Art, &'static str)]) -> vec::Vec<Satz> {
        let mut j = Journal::neu(64);
        for (art, t) in saetze {
            satz(&mut j, *art, t);
        }
        j.fenster().to_vec()
    }

    #[test]
    fn eine_gruppe_bleibt_ein_ereignis_ohne_muster() {
        // Ein einsamer Köder-Treffer ist kein Muster — keine Karte (§13).
        let f = fenster_stück(&[(Art::KoederTreffer, "angetroffen: a")]);
        assert!(
            betrachte(&f).is_none(),
            "eine Gruppe löst keinen Report aus"
        );
        let f = fenster_stück(&[
            (Art::KoederTreffer, "a"),
            (Art::KoederTreffer, "b"),
            (Art::KoederTreffer, "c"),
        ]);
        assert!(
            betrachte(&f).is_none(),
            "viele Sätze einer Gruppe sind eine Gruppe"
        );
    }

    #[test]
    fn zwei_gruppen_melden_die_anomalie() {
        // Abnahme docs/34 M16-3: Sturm + Köder ⇒ ein Muster mit beiden Namen.
        let f = fenster_stück(&[
            (Art::LoeschMuster, "sturm"),
            (Art::KoederTreffer, "treffer"),
        ]);
        let m = betrachte(&f).expect("zwei Gruppen sind die Schwelle");
        assert_eq!(m.gruppen_anzahl(), 2);
        assert_eq!(m.namen(), vec!["Schreibsturm", "Koederfeld"]);
        assert_eq!(m.funde_der(GRUPPE_STURM), 1);
        assert_eq!(m.funde_der(GRUPPE_KOEDER), 1);
        assert_eq!(m.funde_gesamt(), 2);
        assert_eq!(m.letzter_seq, 1);
    }

    #[test]
    fn inszenierter_angriff_drei_gruppen_ein_muster() {
        // Die Beweis-Kombination: fremde Quelle + Schreibsturm + Lockvogel.
        let f = fenster_stück(&[
            (Art::Systemstart, "start"),
            (Art::FremdeQuelle, "pforte"),
            (Art::LoeschMuster, "sturm"),
            (Art::KoederTreffer, "vogel"),
            (Art::TafelWechsel, "tafel"),
        ]);
        let m = betrachte(&f).expect("drei Gruppen");
        assert_eq!(m.gruppen_anzahl(), 3);
        assert_eq!(m.gruppen, GRUPPE_AUSFUEHRUNG | GRUPPE_STURM | GRUPPE_KOEDER);
        assert_eq!(m.namen(), vec!["Ausfuehrung", "Schreibsturm", "Koederfeld"]);
        // Systemstart und Tafelwechsel wurden nicht gedeutet (§17).
        assert_eq!(m.funde_gesamt(), 3);
    }

    #[test]
    fn musterberichte_zahlen_nie_mit_kein_eigenfeuer() {
        // lauter eigene Reports — und dazu nur eine echte Gruppe: kein Muster.
        let f = fenster_stück(&[
            (Art::Musterbericht, "report 1"),
            (Art::Musterbericht, "report 2"),
            (Art::KoederTreffer, "treffer"),
        ]);
        assert!(
            betrachte(&f).is_none(),
            "der Report darf sich nicht selbst tragen"
        );
    }

    #[test]
    fn ausfuehrungsarten_gehoeren_alle_zur_einen_gruppe() {
        // Signatur + EPT + fremde Quelle sind EINE Gruppe (Ausführung),
        // nicht drei — die Schwelle misst Unabhängigkeit, nicht Artzahl.
        let f = fenster_stück(&[
            (Art::SignaturAbgewiesen, "a"),
            (Art::EptVerletzung, "b"),
            (Art::FremdeQuelle, "c"),
        ]);
        assert!(
            betrachte(&f).is_none(),
            "drei Arten, eine Gruppe — kein Muster"
        );
        let f = fenster_stück(&[(Art::EptVerletzung, "b"), (Art::LoeschMuster, "sturm")]);
        let m = betrachte(&f).expect("Ausfuehrung + Sturm");
        assert_eq!(m.namen(), vec!["Ausfuehrung", "Schreibsturm"]);
    }

    #[test]
    fn unbekannte_arten_beruehren_die_zaehlung_nicht() {
        let f = fenster_stück(&[
            (Art::Sonstiges, "x"),
            (Art::JournalNot, "not"),
            (Art::Unbekannt(77), "fremd"),
            (Art::LoeschMuster, "sturm"),
            (Art::KoederTreffer, "vogel"),
        ]);
        let m = betrachte(&f).expect("die zwei echten Gruppen bleiben");
        assert_eq!(m.funde_gesamt(), 2);
        assert_eq!(gruppen_name(GRUPPE_AUSFUEHRUNG), "Ausfuehrung");
        assert_eq!(gruppen_name(1 << 7), "unbekannte Gruppe");
    }

    #[test]
    fn art_musterbericht_haengt_als_neun_an() {
        // Angehängt, nie umnummeriert (Scheibenwärts stabil).
        assert_eq!(Art::Musterbericht.zahl(), 9);
        assert_eq!(Art::von_zahl(9), Art::Musterbericht);
        assert_eq!(Art::von_zahl(10), Art::Unbekannt(10));
    }
}
