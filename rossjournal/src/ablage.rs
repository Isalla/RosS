//! Scheiben-Ablege (M14-2): persistenter Ring + Neustart-Anker auf Ross'
//! bestehender State-Partition.
//!
//! Das Journal ([`crate::Journal`]) lebt im RAM; damit seine Funde den Neustart
//! überleben, legt diese Ablege es auf die Scheibe:
//!
//! * **Ein Header-LBA** (ab `base_lba`) trägt Kopf-Folge `seq`, Kopf-`fort`,
//!   die Zahl der Ring-Sätze und eine Prüfsumme (SHA-256, M13-Wurzel). Das ist
//!   der kleine, dauerhaft gültige Anker [`crate::Kopf`] — er überlebt auch dann,
//!   wenn der Ring selbst schon überlaufen ist.
//! * **Darreichende LBAs** (ab `base_lba + 1`) tragen den serialisierten Ring
//!   ([`Journal::serialisieren`]), zwei 256-Byte-Sätze je 512-Byte-LBA.
//!
//! Die Ablege kennt **kein** `rossblk`: sie arbeitet auf der winzigen
//! [`Scheibe`]-Naht (LBAs à [`LBA_BYTES`] Bytes), damit `rossjournal` frei von
//! Fremd-Modulen bleibt. Der Kernel adaptert sein Blockgerät darauf und wahrt
//! die bestehende State-Partition: `Bootzustand`, Kontentop und Sperren belegen
//! deren LBAs 0..3, das Journal bekommt einen `base_lba >= 3`.
//!
//! Leitplanken (docs/32):
//! * **fail-closed beim Laden.** Ein unlesbarer Header (fremde Magie, falsche
//!   Fassung, falsche Prüfsumme, gefülltes Reservat) ⇒ **leeres** Journal, nie
//!   ein erfundener Kopf. Ein Satz hinter einem Bruch wird nicht eingehängt.
//! * **Kein Auto-Upload.** Nur lesend/schreibend auf die eigene Partition.
//! * **Arithmetik checked.** LBA-/Puffergrößen über `checked_*`.

use crate::{Journal, Kopf, DIGEST, SATZ_GROESSE};
use alloc::vec;
use rosslib::sha::sha256;

/// Bytes je LBA — Ross' Grundmaß (wie die State-Partition es bietet). Bewusst
/// lokal definiert, damit `rossjournal` nicht von `rossblk` abhängt.
pub const LBA_BYTES: usize = 512;

/// Magie des Journal-Headers (kurz, fest, prüfbar).
const MAGIE: &[u8; 4] = b"ROJ1";
/// Formatversion des Headers.
const FASSUNG: u8 = 1;
/// Präfix des Headers, über den die Prüfsumme läuft (Bytes `0..PRUEF_BIS`).
const PRUEF_BIS: usize = 48;
/// Breite des in den Header geschriebenen SHA-256-Prüfwerts (gekürzt).
const PRUEF_LEN: usize = 16;
/// Gesamtlänge des genutzten Header-Bereichs (Rest muss null sein).
const HEADER_GENUTZT: usize = 64;

/// Warum eine Ablege-Aktion fehlschlug.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AblageFehler {
    /// Das Gerät hat einen Schreibzugriff abgelehnt (Voll / Read-only / IO).
    Schreibfehler,
    /// Das Fenster passt nicht in den Header (Satzanzahl über `u16`-Kappe).
    ZuVieleEintraege,
}

/// Die winzige blockorientierte Naht, auf der die Ablege arbeitet.
///
/// Bewusst schmal gehalten (nur LBAs lesen/schreiben), damit sie ohne
/// Abhängigkeit von `rossblk` auskommt. Der Kernel implementiert sie für sein
/// Blockgerät; die Tests für eine RAM-Scheibe.
pub trait Scheibe {
    /// Liest `out.len()` Bytes (Vielfaches von [`LBA_BYTES`]) ab LBA `anfang`.
    /// `false` bei Bereichs- oder Medienfehler.
    fn lies(&self, anfang: u64, out: &mut [u8]) -> bool;

    /// Schreibt `daten` (Vielfaches von [`LBA_BYTES`]) ab LBA `anfang`. `false`
    /// bei Fehler oder wenn das Gerät keine Schreibzugriffe kennt (fail-closed).
    fn schreibe(&mut self, anfang: u64, daten: &[u8]) -> bool;
}

/// Baut den 512-Byte-Header aus Satzanzahl und optionalem Kopf.
fn header_bytes(anzahl: u16, kopf: Option<Kopf>) -> [u8; LBA_BYTES] {
    let mut b = [0u8; LBA_BYTES];
    b[..4].copy_from_slice(MAGIE);
    b[4] = FASSUNG;
    // b[5] reserviert, bleibt 0.
    b[6..8].copy_from_slice(&anzahl.to_le_bytes());
    let (seq, fort) = match kopf {
        Some(k) => (k.seq, k.fort),
        None => (0, [0u8; DIGEST]),
    };
    b[8..16].copy_from_slice(&seq.to_le_bytes());
    b[16..48].copy_from_slice(&fort);
    let summe = sha256(&b[..PRUEF_BIS]);
    b[PRUEF_BIS..PRUEF_BIS + PRUEF_LEN].copy_from_slice(&summe[..PRUEF_LEN]);
    b
}

/// Parst den Header streng. `None` bei jeder Abweichung (fremde Magie, falsche
/// Fassung, gesetztes Reservat, falsche Prüfsumme) — ein halb geschriebener oder
/// fremder Header ist **kein** Kopf, sondern „nichts wiederherzustellen".
///
/// Gibt `(satzanzahl, optionaler Kopf)` zurück; der Kopf ist `None`, wenn die
/// Satzanzahl 0 ist (leeres Journal — kein gültiger Kettenkopf).
fn header_aus(b: &[u8]) -> Option<(u16, Option<Kopf>)> {
    if b.len() != LBA_BYTES || &b[..4] != MAGIE || b[4] != FASSUNG || b[5] != 0 {
        return None;
    }
    let summe = sha256(&b[..PRUEF_BIS]);
    if b[PRUEF_BIS..PRUEF_BIS + PRUEF_LEN] != summe[..PRUEF_LEN] {
        return None;
    }
    if b[HEADER_GENUTZT..] != [0u8; LBA_BYTES - HEADER_GENUTZT] {
        return None;
    }
    let anzahl = u16::from_le_bytes([b[6], b[7]]);
    let seq = u64::from_le_bytes(b[8..16].try_into().ok()?);
    let mut fort = [0u8; DIGEST];
    fort.copy_from_slice(&b[16..48]);
    let kopf = if anzahl == 0 {
        None
    } else {
        Some(Kopf { seq, fort })
    };
    Some((anzahl, kopf))
}

/// Persistiert das Fenster und seinen Kopf ab `base_lba` (Header), Ring ab
/// `base_lba + 1`. Bestätigt den Header durch Rücklesung — erst wenn er
/// zurückkommt, gilt die Kette als gemerkt.
pub fn sichere(
    scheibe: &mut dyn Scheibe,
    base_lba: u64,
    journal: &Journal,
) -> Result<(), AblageFehler> {
    let len = journal.len();
    let anzahl = u16::try_from(len).map_err(|_| AblageFehler::ZuVieleEintraege)?;
    let header = header_bytes(anzahl, journal.kopf());
    if !scheibe.schreibe(base_lba, &header) {
        return Err(AblageFehler::Schreibfehler);
    }
    if len > 0 {
        let mut ring = journal.serialisieren();
        // Auf volles LBA-Vielfaches mit Nullen auffüllen (Scheibe spricht LBAs).
        let rest = ring.len() % LBA_BYTES;
        if rest != 0 {
            ring.resize(ring.len() + (LBA_BYTES - rest), 0);
        }
        if !scheibe.schreibe(
            base_lba.checked_add(1).ok_or(AblageFehler::Schreibfehler)?,
            &ring,
        ) {
            return Err(AblageFehler::Schreibfehler);
        }
    }
    // Rücklese-Bestätigung des Headers (Muster `Bootzustand::schreibe`).
    let mut zurueck = [0u8; LBA_BYTES];
    if !scheibe.lies(base_lba, &mut zurueck) || zurueck != header {
        return Err(AblageFehler::Schreibfehler);
    }
    Ok(())
}

/// Lädt Fenster und persistierten Kopf ab `base_lba`.
///
/// Gibt `(Journal, erwarteter Kopf)` zurück. Ein unlesbarer Header oder ein
/// Fehler beim Lesen ⇒ **leeres** Journal und `None` (fail-closed — nichts wird
/// erfunden). Der erwartete Kopf ist der zuletzt gemeldete Kettenkopf; ihm kann
/// der Aufrufer mit [`Journal::pruefen_gegen`] prüfen, ob der wiedererlangte Ring
/// wirklich dort endet (Rollback / Abschneiden fällt so auf, auch wenn jede
/// erhaltene Teilkette innerlich stimmt).
pub fn laden(scheibe: &dyn Scheibe, base_lba: u64, kapazitaet: usize) -> (Journal, Option<Kopf>) {
    let leer = || Journal::neu(kapazitaet);
    let mut header = [0u8; LBA_BYTES];
    if !scheibe.lies(base_lba, &mut header) {
        return (leer(), None);
    }
    let (anzahl, erwarteter) = match header_aus(&header) {
        Some(v) => v,
        None => return (leer(), None),
    };
    // Nie mehr Sätze lesen, als die Kappe fasst (Header ist prüfsummen-geschützt,
    // aber die Kappe ist harte Leitplanke).
    let anzahl = (anzahl as usize).min(kapazitaet);
    if anzahl == 0 {
        return (leer(), None);
    }
    let ring_bytes = match anzahl.checked_mul(SATZ_GROESSE) {
        Some(n) => n,
        None => return (leer(), None),
    };
    let lbas = ring_bytes.div_ceil(LBA_BYTES);
    let puffer_len = match lbas.checked_mul(LBA_BYTES) {
        Some(n) => n,
        None => return (leer(), None),
    };
    let mut puffer = vec![0u8; puffer_len];
    if !scheibe.lies(base_lba.checked_add(1).unwrap_or(base_lba), &mut puffer) {
        return (leer(), None);
    }
    let mut journal = Journal::neu(kapazitaet);
    journal.lade_fenster(&puffer);
    (journal, erwarteter)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Art, Pruefung, Quelle};
    use alloc::vec::Vec;

    /// RAM-Scheibe, die — wie die echte — nur ganze LBAs schreibt.
    struct RamScheibe {
        daten: Vec<u8>,
    }

    impl RamScheibe {
        fn neu(lbas: usize) -> RamScheibe {
            RamScheibe {
                daten: vec![0u8; lbas * LBA_BYTES],
            }
        }
    }

    impl Scheibe for RamScheibe {
        fn lies(&self, anfang: u64, out: &mut [u8]) -> bool {
            if out.is_empty() || !out.len().is_multiple_of(LBA_BYTES) {
                return false;
            }
            let anfang = anfang as usize * LBA_BYTES;
            match self.daten.get(anfang..anfang + out.len()) {
                Some(s) => {
                    out.copy_from_slice(s);
                    true
                }
                None => false,
            }
        }
        fn schreibe(&mut self, anfang: u64, daten: &[u8]) -> bool {
            if daten.is_empty() || !daten.len().is_multiple_of(LBA_BYTES) {
                return false;
            }
            let anfang = anfang as usize * LBA_BYTES;
            if anfang + daten.len() > self.daten.len() {
                return false;
            }
            self.daten[anfang..anfang + daten.len()].copy_from_slice(daten);
            true
        }
    }

    fn befuellen(j: &mut Journal, n: usize) {
        for i in 0..n {
            j.schreibe(Art::Sonstiges, Quelle::Kern, b"fund", Some(i as u64));
        }
    }

    const BASIS: u64 = 3; // Journal beginnt hinter Bootzustand/Konto/Sperren.

    #[test]
    fn sichere_laden_rundlauf() {
        let mut scheibe = RamScheibe::neu(16);
        let mut j = Journal::neu(32);
        befuellen(&mut j, 5);
        sichere(&mut scheibe, BASIS, &j).expect("geschrieben");

        let (j2, erwarteter) = laden(&scheibe, BASIS, 32);
        assert_eq!(j2.len(), 5, "alle fünf Sätze wieder da");
        assert_eq!(
            j2.fenster().iter().map(|s| s.seq).collect::<Vec<_>>(),
            vec![0, 1, 2, 3, 4]
        );
        // Der wiedererlangte Ring endet exakt am gemeldeten Kopf.
        let kopf = erwarteter.expect("füller hat Kopf");
        assert!(matches!(j2.pruefen_gegen(kopf), Pruefung::Ok { .. }));
    }

    #[test]
    fn leerer_kopf_nach_neustart_rundet_aber_nichts_dazu() {
        // Nur ein Satz, dann Neustart: Folge und Fort bleiben erhalten.
        let mut scheibe = RamScheibe::neu(8);
        let mut j = Journal::neu(8);
        j.schreibe(Art::Systemstart, Quelle::Kern, b"boot", None);
        sichere(&mut scheibe, BASIS, &j).expect("geschrieben");
        let (mut j2, erwarteter) = laden(&scheibe, BASIS, 8);
        assert_eq!(j2.len(), 1);
        assert_eq!(erwarteter.unwrap().seq, 0);
        // Weiterhängen setzt bei Folge 1 fort (kein Zurückdrehen des Zählers).
        let seq = j2.schreibe(Art::Sonstiges, Quelle::Kern, b"neu", None);
        assert_eq!(seq, Some(1));
    }

    #[test]
    fn leerer_speicher_ergibt_leeres_journal() {
        let scheibe = RamScheibe::neu(8); // nie beschrieben, alles 0
        let (j, erwarteter) = laden(&scheibe, BASIS, 16);
        assert!(j.is_empty(), "leere Scheibe erfindet keinen Kopf");
        assert_eq!(erwarteter, None);
    }

    #[test]
    fn header_manipulation_faellt_auf_leer() {
        let mut scheibe = RamScheibe::neu(8);
        let mut j = Journal::neu(8);
        befuellen(&mut j, 3);
        sichere(&mut scheibe, BASIS, &j).expect("geschrieben");
        // Ein Bit im Header kippen ⇒ Prüfsumme/Struktur passt nicht ⇒ leer.
        scheibe.daten[(BASIS as usize) * LBA_BYTES + 6] ^= 0x01;
        let (j2, erwarteter) = laden(&scheibe, BASIS, 8);
        assert!(j2.is_empty(), "manipulierter Header ist kein Kopf");
        assert_eq!(erwarteter, None);
    }

    #[test]
    fn gefuelltes_reservat_ist_kein_kopf() {
        let mut scheibe = RamScheibe::neu(8);
        let mut j = Journal::neu(8);
        befuellen(&mut j, 2);
        sichere(&mut scheibe, BASIS, &j).expect("geschrieben");
        // Bit im ungenutzten Header-Bereich (nach 64) setzen — aber Prüfsumme
        // beachten: der geprüfte Bereich bleibt heil, das Reservat ist gefüllt.
        scheibe.daten[(BASIS as usize) * LBA_BYTES + 100] = 0xFF;
        let (j2, _) = laden(&scheibe, BASIS, 8);
        assert!(j2.is_empty(), "gefülltes Reservat ist kein gültiger Header");
    }

    #[test]
    fn ring_ueberlauf_ueberlebt_neustart_pruefbar() {
        // Kappe 4, sechs Anhaenge => Ring uebergelaufen, Fenster beginnt bei seq 2.
        let mut scheibe = RamScheibe::neu(8);
        let mut j = Journal::neu(4);
        befuellen(&mut j, 6);
        assert_eq!(j.len(), 4, "Fenster hält nur die letzten vier");
        assert!(j.abgeschnitten());
        sichere(&mut scheibe, BASIS, &j).expect("geschrieben");

        let (j2, erwarteter) = laden(&scheibe, BASIS, 4);
        assert_eq!(j2.len(), 4);
        assert_eq!(
            j2.fenster()[0].seq,
            2,
            "Fenster beginnt mitten in der Kette"
        );
        assert!(j2.abgeschnitten(), "Wissensstand: Anfang liegt außerhalb");
        // Die überlebende Kette ist innerlich heil und endet am gemeldeten Kopf.
        let kopf = erwarteter.expect("Kopf vorhanden");
        match j2.pruefen_gegen(kopf) {
            Pruefung::Ok { eintraege, .. } => assert_eq!(eintraege, 4),
            Pruefung::Bruch(b) => panic!("ubergelaufener Ring muss gegen Kopf OK sein, war {b:?}"),
        }
    }

    #[test]
    fn rollback_findet_als_kopf_verloren() {
        // Nach dem Speichern einen Satz aus dem Ring löschen (Abschneiden):
        let mut scheibe = RamScheibe::neu(8);
        let mut j = Journal::neu(8);
        befuellen(&mut j, 3);
        sichere(&mut scheibe, BASIS, &j).expect("geschrieben");
        let kopf = j.kopf().expect("kopf");
        // Den letzten Satz (seq 2, dritter Slot) auf der Scheibe überschreiben:
        // drei Sätze = 768 B, der dritte liegt bei Byte 512 im Ringbereich.
        let ring_start = ((BASIS as usize) + 1) * LBA_BYTES;
        let letzter_byte = ring_start + 2 * SATZ_GROESSE;
        scheibe.daten[letzter_byte..letzter_byte + SATZ_GROESSE].fill(0);
        let (j2, erwarteter) = laden(&scheibe, BASIS, 8);
        assert_eq!(j2.len(), 2, "nur die zwei heilen Sätze werden eingehängt");
        assert_eq!(
            erwarteter.unwrap(),
            kopf,
            "Header meldet noch den alten Kopf"
        );
        match j2.pruefen_gegen(kopf) {
            Pruefung::Bruch(b) => {
                assert_eq!(b.grund, crate::Bruchgrund::KopfVerloren);
                assert_eq!(b.bei_seq, 2, "Bruchstelle ist direkt nach dem Letzten");
            }
            Pruefung::Ok { .. } => panic!("abgeschnittener Ring muss KopfVerloren melden"),
        }
    }
}
