//! Einspeiser (M14-2): die reine Übersetzung eines Domain-Funds in einen
//! Journal-Satz.
//!
//! Bewusst **frei von `rosshyp`/`rosspaket`**: der Kernel — der jene Crates
//! kennt — bringt seinen Fund hier herüber, ohne dass jene Crates `rossjournal`
//! kennen müssen. Kein I/O, kein Druck, keine Console: nur die Zuordnung
//! `Fund → (Art, Quelle, Text)` und das Anhängen über [`Journal::schreibe`].
//!
//! Die Leitplanken (docs/32):
//! * Ein Grund, den wir nicht als Fund kennen, ist **kein** Fund — nichts wird
//!   geraten (§17). [`art_aus_vm_exit`] liefert dafür `None`.
//! * Nimmt das Journal nichts an (Kappe 0 / voll), liefern die Melde-Funktionen
//!   `None`; der Aufrufer meldet den Fehlweg dann flüchtig weiter (fail-closed —
//!   ein Fund geht nie stumm verloren).

use crate::{Art, Journal, Quelle};
use alloc::vec::Vec;

/// Übersetzt einen Intel-VMX-`exit_reason` (Basis-Code) in eine Journal-[`Art`].
///
/// Nur die sicherheitsrelevanten Gründe werden gemeldet; jeder andere Grund ist
/// `None` — ein gewöhnlicher Halt-/Ruf-Ausstieg ist kein Fund, und ein Grund,
/// den wir nicht kennen, wird nicht gedeutet (§17).
pub fn art_aus_vm_exit(grund: u32) -> Option<Art> {
    match grund {
        // Intel SDM: Exit reason 48 = EPT Violation.
        48 => Some(Art::EptVerletzung),
        _ => None,
    }
}

/// Schreibt `wert` als kurze Hex-Zeichenkette (`0x…`, ohne führende Nullen).
fn hex_u64(wert: u64) -> Vec<u8> {
    const ZIFFERN: &[u8; 16] = b"0123456789abcdef";
    let mut aus = Vec::with_capacity(18);
    if wert == 0 {
        aus.extend_from_slice(b"0x0");
        return aus;
    }
    let mut ziffern = [0u8; 16];
    let mut n = 0usize;
    let mut v = wert;
    while v != 0 {
        ziffern[n] = ZIFFERN[(v & 0xf) as usize];
        v >>= 4;
        n += 1;
    }
    aus.extend_from_slice(b"0x");
    for i in (0..n).rev() {
        aus.push(ziffern[i]);
    }
    aus
}

impl Journal {
    /// **V7-Einspeiser.** Meldet einen Gast-Ausstieg, falls sein `exit_grund`
    /// ein zu meldender Fund ist (EPT-Verletzung). `gast_gpe` ist die vom
    /// Prozessor gemeldete Gast-Physik-Adresse (`GUEST_PHYSICAL_ADDRESS`).
    ///
    /// Gibt die neue Folge-Nummer zurück, sonst `None`: wenn der Grund kein
    /// Fund ist (gewöhnlicher Ausstieg) **oder** das Journal nichts annimmt.
    pub fn melde_gastausstieg(
        &mut self,
        exit_grund: u32,
        gast_gpe: u64,
        zeit: Option<u64>,
    ) -> Option<u64> {
        let art = art_aus_vm_exit(exit_grund)?;
        let mut text = Vec::with_capacity(40);
        text.extend_from_slice(b"EPT-Verletzung Gast-GPE ");
        text.extend_from_slice(&hex_u64(gast_gpe));
        self.schreibe(art, Quelle::Rosshyp, &text, zeit)
    }

    /// **V1-Einspeiser.** Meldet eine abgewiesene Paket-Signatur. `grund` ist
    /// ein kurzer, fertig formulierter Grundtext des Aufrufers (z. B.
    /// `b"ungueltig"` oder `b"kein Verlag"`); `quelle` sagt, wer den Fund tat
    /// ([`Quelle::RossPaket`] oder [`Quelle::RossModul`]).
    pub fn melde_signatur_abgewiesen(
        &mut self,
        quelle: Quelle,
        grund: &[u8],
        zeit: Option<u64>,
    ) -> Option<u64> {
        let mut text = Vec::with_capacity(26 + grund.len());
        text.extend_from_slice(b"Paket-Signatur abgewiesen: ");
        text.extend_from_slice(grund);
        self.schreibe(Art::SignaturAbgewiesen, quelle, &text, zeit)
    }

    /// **V3-Schnittstelle.** Meldet einen Start aus fremder Quelle. Diese
    /// Funktion ist die Stelle, die M15 (Ausführungspforte) speist, sobald sie
    /// über einen Start aus verbotener Quelle entscheidet. Hier ist sie bereit.
    pub fn melde_fremde_quelle(
        &mut self,
        quelle: Quelle,
        grund: &[u8],
        zeit: Option<u64>,
    ) -> Option<u64> {
        let mut text = Vec::with_capacity(26 + grund.len());
        text.extend_from_slice(b"Start aus fremder Quelle: ");
        text.extend_from_slice(grund);
        self.schreibe(Art::FremdeQuelle, quelle, &text, zeit)
    }

    /// **M21-2-Einspeiser.** Meldet ein Tafel-Ereignis: einen vollzogenen
    /// Wechsel **oder** eine benannte Absage (unlesbarer Kandidat, fehlendes
    /// Quorum, Rücklauf, defekter Stand). S-3: jede Vertrauensänderung und
    /// jeder Fehlweg bleibt spürbar (docs/39).
    pub fn melde_tafel_wechsel(
        &mut self,
        quelle: Quelle,
        grund: &[u8],
        zeit: Option<u64>,
    ) -> Option<u64> {
        let mut text = Vec::with_capacity(14 + grund.len());
        text.extend_from_slice(b"Anker-Tafel: ");
        text.extend_from_slice(grund);
        self.schreibe(Art::TafelWechsel, quelle, &text, zeit)
    }

    /// **M16-Einspeiser.** Meldet ein Lösch-/Verschlüsselungsmuster: der
    /// Änderungswächter der Mappe hat einen Sturm erkannt (S-2) und der Kernel
    /// handelt. `grund` ist die fertig formulierte Meldung des Aufrufers
    /// (Verursacher, Zähler, Tat). S-3: auch jede benannte Absage des
    /// Wächters selbst bleibt so im Journal spürbar (docs/34 §13-Tor 4).
    pub fn melde_loeschmuster(
        &mut self,
        quelle: Quelle,
        grund: &[u8],
        zeit: Option<u64>,
    ) -> Option<u64> {
        let mut text = Vec::with_capacity(14 + grund.len());
        text.extend_from_slice(b"Loeschmuster: ");
        text.extend_from_slice(grund);
        self.schreibe(Art::LoeschMuster, quelle, &text, zeit)
    }

    /// M16-2/S-6 — das Wort des Köderfelds: Legen, Antreffen, Hemmung. Eine
    /// Meldung je Köder-Aktion, immer benannt (S-3, §13-Tor 5); `meldung` ist
    /// das fertig formulierte Wort des Aufrufers.
    pub fn melde_koederfeld(
        &mut self,
        quelle: Quelle,
        meldung: &[u8],
        zeit: Option<u64>,
    ) -> Option<u64> {
        let mut text = Vec::with_capacity(11 + meldung.len());
        text.extend_from_slice(b"Koederfeld: ");
        text.extend_from_slice(meldung);
        self.schreibe(Art::KoederTreffer, quelle, &text, zeit)
    }

    /// M16-3/V8 — der Satz des Muster-Reports: genau einer pro erdachter
    /// Anomalie (docs/34-Abnahme: „eine Karte, mehrere Journaleinträge").
    /// Der Report schreibt nur, was die Zusammenschau trägt: die benannten
    /// Gruppen mit ihren Fundzahlen ([`crate::muster::bericht_zeile`]).
    pub fn muster_satz(
        &mut self,
        quelle: Quelle,
        muster: &crate::muster::Muster,
        zeit: Option<u64>,
    ) -> Option<u64> {
        let mut text = Vec::with_capacity(15 + 5 * 40);
        text.extend_from_slice(b"Musterbericht: ");
        text.extend_from_slice(crate::muster::bericht_zeile(muster).as_bytes());
        self.schreibe(Art::Musterbericht, quelle, &text, zeit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Pruefung;

    #[test]
    fn vm_exit_grund_nur_ept_wird_gemeldet() {
        assert_eq!(art_aus_vm_exit(48), Some(Art::EptVerletzung));
        // Gewöhnliche Ausstiege und unbekannte Gründe sind keine Funde.
        assert_eq!(art_aus_vm_exit(0), None);
        assert_eq!(art_aus_vm_exit(12), None);
        assert_eq!(art_aus_vm_exit(18), None);
        assert_eq!(art_aus_vm_exit(u32::MAX), None);
    }

    #[test]
    fn gastausstieg_wird_ein_journal_satz() {
        // Abnahme M14-2 (Host): ein rosshyp-Ereignis (EPT) ⇒ genau ein Satz.
        let mut j = Journal::neu(16);
        let seq = j.melde_gastausstieg(48, 0x1234_ABCD, None);
        assert_eq!(seq, Some(0), "erster Satz bekommt Folge 0");
        assert_eq!(j.len(), 1, "genau ein Datensatz");
        let s = &j.fenster()[0];
        assert_eq!(s.art, Art::EptVerletzung);
        assert_eq!(s.quelle, Quelle::Rosshyp);
        assert_eq!(s.text(), b"EPT-Verletzung Gast-GPE 0x1234abcd");
        assert!(matches!(j.pruefen(), Pruefung::Ok { eintraege: 1, .. }));
    }

    #[test]
    fn gewoehnlicher_ausstieg_schreibt_nichts() {
        let mut j = Journal::neu(16);
        // HLT (12) ist kein Fund — das Journal bleibt leer.
        assert_eq!(j.melde_gastausstieg(12, 0x1000, None), None);
        assert!(j.is_empty());
    }

    #[test]
    fn gast_gpe_null_wird_explizit() {
        let mut j = Journal::neu(4);
        j.melde_gastausstieg(48, 0, None);
        assert_eq!(j.fenster()[0].text(), b"EPT-Verletzung Gast-GPE 0x0");
    }

    #[test]
    fn signatur_abgewiesen_meldet_mit_quelle_und_grund() {
        let mut j = Journal::neu(8);
        j.melde_signatur_abgewiesen(Quelle::RossPaket, b"kein Verlag", None);
        let s = &j.fenster()[0];
        assert_eq!(s.art, Art::SignaturAbgewiesen);
        assert_eq!(s.quelle, Quelle::RossPaket);
        assert_eq!(s.text(), b"Paket-Signatur abgewiesen: kein Verlag");
    }

    #[test]
    fn fremde_quelle_schnittstelle() {
        let mut j = Journal::neu(8);
        j.melde_fremde_quelle(Quelle::RossPaket, b"pfad /fremd", None);
        let s = &j.fenster()[0];
        assert_eq!(s.art, Art::FremdeQuelle);
        assert_eq!(s.text(), b"Start aus fremder Quelle: pfad /fremd");
    }

    #[test]
    fn loeschmuster_meldet_als_art_vier() {
        // M16 (docs/34 §13-Tor 4): der Sturm des Wächters erreicht das Journal
        // als eigene Art — benannt, mit Verursacher im Grundtext.
        let mut j = Journal::neu(8);
        j.melde_loeschmuster(Quelle::RossBlk, b"Akteur skript.sturm: 65 Taten", None);
        let s = &j.fenster()[0];
        assert_eq!(s.art, Art::LoeschMuster);
        assert_eq!(s.quelle, Quelle::RossBlk);
        assert_eq!(s.text(), b"Loeschmuster: Akteur skript.sturm: 65 Taten");
    }

    #[test]
    fn koederfeld_meldet_als_art_acht() {
        // M16-2 (S-6): Legen, Antreffen und Hemmung erreichen das Journal als
        // eigene Art — Code 8, angehängt, nie umnummeriert (§17: was auf der
        // Scheibe steht, bleibt lesbar).
        let mut j = Journal::neu(8);
        assert!(j
            .melde_koederfeld(Quelle::RossBlk, b"gelegt: .lockvogel", None)
            .is_some());
        let s = &j.fenster()[0];
        assert_eq!(s.art, Art::KoederTreffer);
        assert_eq!(s.art.zahl(), 8);
        assert_eq!(Art::von_zahl(8), Art::KoederTreffer);
        assert_eq!(s.text(), b"Koederfeld: gelegt: .lockvogel");
    }

    #[test]
    fn muster_satz_traegt_gruppen_und_fundzahlen() {
        // M16-3/V8: der Report schreibt genau einen Satz — die
        // Zusammenschau mit benannten Gruppen und ihren Fundzahlen.
        use crate::muster;
        let mut j = Journal::neu(8);
        j.melde_fremde_quelle(Quelle::RossPaket, b"pfad /fremd", None);
        j.melde_loeschmuster(Quelle::RossBlk, b"Akteur skript.sturm: 65 Taten", None);
        let m = muster::betrachte(j.fenster()).expect("zwei Gruppen sind die Schwelle");
        assert_eq!(j.muster_satz(Quelle::RossAnker, &m, None), Some(2));
        let s = &j.fenster()[2];
        assert_eq!(s.art, Art::Musterbericht);
        assert_eq!(s.art.zahl(), 9);
        assert_eq!(s.quelle, Quelle::RossAnker);
        assert_eq!(
            s.text(),
            b"Musterbericht: Anomalie: Ausfuehrung (1 Fund), Schreibsturm (1 Fund)"
        );
        // Der eigene Report zählt nie mit — kein Eigenfeuer.
        assert!(matches!(j.pruefen(), Pruefung::Ok { eintraege: 3, .. }));
        let m2 = muster::betrachte(j.fenster()).expect("dieselben zwei Gruppen");
        assert_eq!(
            m2.funde_gesamt(),
            2,
            "der Report selbst wurde nicht gezählt"
        );
    }

    #[test]
    fn langer_grund_wird_gekuerzt_mit_flag() {
        let mut j = Journal::neu(8);
        let grund = [b'x'; 300];
        j.melde_signatur_abgewiesen(Quelle::RossModul, &grund, None);
        let s = &j.fenster()[0];
        assert!(s.gekuerzt, "Text über der Kappe muss als gekürzt flaggen");
    }

    #[test]
    fn meldungen_verketten_sich_zur_kette() {
        let mut j = Journal::neu(16);
        j.melde_signatur_abgewiesen(Quelle::RossPaket, b"ungueltig", None);
        j.melde_gastausstieg(48, 0xdead_beef, None);
        j.melde_fremde_quelle(Quelle::RossPaket, b"ort", None);
        assert_eq!(j.len(), 3);
        match j.pruefen() {
            Pruefung::Ok { eintraege, kopf } => {
                assert_eq!(eintraege, 3);
                assert_eq!(kopf.seq, 2);
            }
            Pruefung::Bruch(b) => panic!("verkettete Funde müssen OK sein, war {b:?}"),
        }
    }

    #[test]
    fn kein_platz_kein_fund_verloren_geht_an_aufrufer() {
        // Kappe 0 ⇒ nichts wird angenommen; der Aufrufer muss flüchtig melden.
        let mut j = Journal::neu(0);
        assert_eq!(j.melde_gastausstieg(48, 0x10, None), None);
        assert!(j.is_empty());
    }
}
