//! Ross-Ereignisjournal (M14-1) — anhängend, hashverkettet, vorwärtsprüfbar.
//!
//! Das Journal ist ein **Ring fester Datensätze** ([`Satz`], [`SATZ_GROESSE`]
//! Bytes) auf Ross' bestehender State-Partition. Es verschiebt **keine**
//! Vertrauensgrenze; es schreibt nur Funde so auf, dass sie den Neustart
//! überleben und **manipulationssicher** gelesen werden können:
//!
//! - **Anhängend.** [`Journal::schreibe`] hängt hinten an und setzt den neuen
//!   Kopf. Ein alter Satz wird über diese API **nie** überschrieben; erst wenn
//!   der Ring voll ist, weicht der **älteste** Eintrag ([`Journal::pruefen`]
//!   meldet das Fenster dann als abgeschnitten, nicht als Bruch).
//! - **Verkettet.** Jeder Satz trägt `fort = SHA-256(vor ‖ inhalt)` über die
//!   M13-Wurzel [`rosslib::sha`] (dieselbe, die `rossmod::krypto::Sha256Digester`
//!   umschließt). Kein FNV, kein Toy-Backend.
//! - **Vorwärtsprüfung.** [`Journal::pruefen`] geht die Kette von vorn durch und
//!   nennt bei einem Bit-Fehler exakt die **Folge-Nummer der Bruchstelle**.
//! - **Kopf überlebt Neustart.** [`Journal::kopf`] liefert `(seq, fort)`; der
//!   Aufrufer (M14-2, die Block-Ablege) bewahrt ihn ausserhalb des Rings auf.
//!   Beim nächsten Boot prüft [`Journal::pruefen_gegen`], ob der wiedererlangte
//!   Ring wirklich am selben Kopf endet — ein **zurückgedrehter** oder
//!   **abgeschnittener** Ring fällt auf, obwohl er innerlich konsistent wirkt.
//!
//! `no_std` + `forbid(unsafe_code)`, keine Fremd-Crates (docs/32 §13-Tor 1).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;

mod satz;
pub use satz::{
    genesis_vor, Art, Quelle, Satz, DIGEST, FLAG_GEKURZT, FLAG_HAT_ZEIT, SATZ_GROESSE, TEXT_KAPPE,
    VERSION,
};

pub mod ablage;
pub mod akte;
pub mod einspeis;
pub mod muster;

/// Der vertraute Kopf einer Kette: letzte Folge-Nummer und ihr Fort.
///
/// Dies ist der kleine, **dauerhaft** aufzubewahrende Anker (M14-2 schreibt ihn
/// in einen Header-Slot der State-Partition). Er ist das Gedächtnis, das über
/// einen Neustart hinweg sagt: „die Kette endete zuletzt hier".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kopf {
    /// Folge-Nummer des neuesten Satzes.
    pub seq: u64,
    /// Der Fort dieses neuesten Satzes.
    pub fort: [u8; DIGEST],
}

/// Warum eine Kette nicht durchprüft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bruchgrund {
    /// Ein Satz ist byte-weise verändert: sein gespeicherter Fort passt nicht
    /// mehr zum Inhalt (Bit-Kipp, Textaustausch, Kopf-Fälschung).
    FortGefaelscht,
    /// Die Verknüpfung reißt: `vor` eines Satzes ist nicht der Fort seines
    /// Vorgängers (Satz eingefügt, entfernt oder vertauscht).
    Verkettung,
    /// Die Folge-Nummern springen (Satz fehlt in der Mitte).
    Luecke,
    /// Der erste Satz der Kette hängt nicht an der Genesis.
    GenesisFalsch,
    /// Ein Slot ist kein gültiger Satz (fremde Version, unrealistische Länge).
    KeinSatz,
    /// Der geprüfte Ring endet nicht am erwarteten Kopf — abgeschnitten oder
    /// zurückgedreht (nur bei [`Journal::pruefen_gegen`]).
    KopfVerloren,
}

/// Eine Bruchstelle: **welche** Folge betroffen ist und **warum**.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bruch {
    /// Folge-Nummer des ersten Satztes, an dem die Kette reißt.
    pub bei_seq: u64,
    /// Die Art des Bruchs.
    pub grund: Bruchgrund,
}

/// Das Ergebnis einer Vorwärtsprüfung.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pruefung {
    /// Kette ist heil bis zum Kopf.
    Ok {
        /// Zahl der geprüften Sätze im Fenster.
        eintraege: usize,
        /// Der geprüfte Kopf.
        kopf: Kopf,
    },
    /// Kette ist gebrochen — mit exakter Stelle.
    Bruch(Bruch),
}

/// Ein anhängendes, verkettetes Ereignisjournal.
///
/// Intern ein `Vec` mit **harter** Kapazität. Ist sie erreicht, weicht beim
/// Anhängen der älteste Satz (Ring), und [`Journal::abgeschnitten`] merkt sich,
/// dass der Fensteranfang nicht mehr die Genesis ist — damit die Prüfung das
/// Entfernen des Kopfes nicht als Bruch fehldeutet.
#[derive(Debug, Clone)]
pub struct Journal {
    kapazitaet: usize,
    saetze: Vec<Satz>,
    /// Fort des letzten herausgefallenen Satztes, falls der Ring schon
    /// überlief; sonst `None` (Fenster beginnt an der Genesis).
    verlorener_vor: Option<[u8; DIGEST]>,
    /// Zahl der insgesamt jemals angehängten Sätze (für `seq`).
    gesamt: u64,
}

impl Journal {
    /// Ein leeres Journal mit fester Ring-Kapazität (Anzahl Sätze). `0` ist
    /// erlaubt und bedeutet „nimmt nichts an" (fail-closed beim Anhängen).
    pub fn neu(kapazitaet: usize) -> Journal {
        Journal {
            kapazitaet,
            saetze: Vec::new(),
            verlorener_vor: None,
            gesamt: 0,
        }
    }

    /// (crate-intern) Baut ein Journal aus einem rohen Satzfenster **ohne** die
    /// Kette zu prüfen oder zu verkürzen — nur für die Akten-Verifikation
    /// ([`akte`]). Die Scheiben-Lader [`Journal::lade`] / [`Journal::lade_fenster`]
    /// schneiden fail-closed hinter einem Bruch ab und lassen ihn damit
    /// unauffällig werden; die Aktenprüfung dagegen muss einen manipulierten
    /// Eintrag **benennen**. Deshalb nimmt dieser Konstruktor jeden Satz, der
    /// strukturell lesbar ist (auch mit falsch gespeichertem Fort), und überlässt
    /// es [`Journal::pruefen`], die Bruchstelle zu melden.
    pub(crate) fn aus_rohem_fenster(saetze: Vec<Satz>) -> Journal {
        // Beginnt das Fenster nicht an der Genesis, ist der Vorgänger aus dem
        // Ring gefallen — als Anker vermerken, damit die innere Kette nicht als
        // Bruch fehlgelesen wird (wie [`Journal::lade_fenster`]).
        let verlorener_vor = saetze.first().filter(|s| s.seq != 0).map(|s| s.vor);
        let gesamt = saetze.last().map(|s| s.seq.saturating_add(1)).unwrap_or(0);
        let kapazitaet = saetze.len();
        Journal {
            kapazitaet,
            saetze,
            verlorener_vor,
            gesamt,
        }
    }

    /// Zahl der Sätze im aktuellen Fenster.
    pub fn len(&self) -> usize {
        self.saetze.len()
    }

    /// Ist das Fenster leer?
    pub fn is_empty(&self) -> bool {
        self.saetze.is_empty()
    }

    /// Read-only-Ansicht des Fensters (ältester → neuester Satz) — für den
    /// Serien-Report (M14-2). Über diese Sicht wird **nie** geschrieben; Anhängen
    /// geht nur über [`Journal::schreibe`].
    pub fn fenster(&self) -> &[Satz] {
        &self.saetze
    }

    /// Hat der Ring schon Sätze durch Überlauf verloren (Fenster beginnt nicht
    /// mehr an der Genesis)?
    pub fn abgeschnitten(&self) -> bool {
        self.verlorener_vor.is_some()
    }

    /// Der aktuelle Kopf der Kette (`None` bei leerem Journal).
    pub fn kopf(&self) -> Option<Kopf> {
        self.saetze.last().map(|s| Kopf {
            seq: s.seq,
            fort: s.fort(),
        })
    }

    /// Hängt ein Ereignis an und liefert die vergebene Folge-Nummer.
    ///
    /// Der erste Satz (`seq == 0`) verkettet an [`genesis_vor`], jeder weitere
    /// an den Fort des Vorletzten. Ist der Ring voll, weicht der älteste Satz.
    /// Bei Kapazität `0` schlägt Anhängen fehl (`None`) — der Aufrufer meldet
    /// den Fehlweg dann flüchtig (fail-closed, docs/32).
    pub fn schreibe(
        &mut self,
        art: Art,
        quelle: Quelle,
        text: &[u8],
        zeit: Option<u64>,
    ) -> Option<u64> {
        if self.kapazitaet == 0 {
            return None;
        }
        let vor = match self.kopf() {
            Some(k) => k.fort,
            None => genesis_vor(),
        };
        let seq = self.gesamt; // monoton, auch über Ring-Überlauf hinweg
        let s = Satz::neu(seq, art, quelle, vor, text, zeit);
        if self.saetze.len() == self.kapazitaet {
            // Ring voll: ältester Satz weicht, sein Fort wird Fenster-Anker.
            let alt = self.saetze.remove(0);
            self.verlorener_vor = Some(alt.fort());
        }
        self.saetze.push(s);
        self.gesamt = self.gesamt.checked_add(1)?;
        Some(seq)
    }

    /// Vorwärtsprüfung des aktuellen Fensters ohne äußeren Anker.
    ///
    /// Beginnt der Ring abgeschnitten, wird nur die **innere** Kette geprüft
    /// (Verknüpfung + Integrität der überlebenden Sätze); der Übergang vom
    /// letzten Verlorenen zum ersten Überlebenden ist per Definition nicht mehr
    /// gegen eine Vorgänger-Nummer prüfbar. Für Neustart-Integrität nutze
    /// [`Journal::pruefen_gegen`] mit dem gespeicherten [`Kopf`].
    pub fn pruefen(&self) -> Pruefung {
        self.pruefen_bis_kein_kopf()
    }

    /// Vorwärtsprüfung **gegen** einen erwarteten Kopf: meldet
    /// [`Bruchgrund::KopfVerloren`], wenn der Ring früher endet als der Anker
    /// (abgeschnitten oder zurückgedreht), obwohl er innerlich konsistent wirkt.
    pub fn pruefen_gegen(&self, erwarteter: Kopf) -> Pruefung {
        let pr = self.pruefen_bis_kein_kopf();
        match pr {
            Pruefung::Ok { eintraege, kopf } => {
                // Der Kopf muss dem erwarteten entsprechen, sonst fehlt etwas am
                // Ende — auch wenn jede erhaltene Kette für sich stimmt.
                if kopf.seq != erwarteter.seq || kopf.fort != erwarteter.fort {
                    let (bei, grund) = if self.is_empty() {
                        (erwarteter.seq, Bruchgrund::KopfVerloren)
                    } else {
                        // Bruchstelle ist die Folge direkt nach dem letzten
                        // überlebenden Satz.
                        (kopf.seq.saturating_add(1), Bruchgrund::KopfVerloren)
                    };
                    Pruefung::Bruch(Bruch {
                        bei_seq: bei,
                        grund,
                    })
                } else {
                    Pruefung::Ok { eintraege, kopf }
                }
            }
            bruch => bruch,
        }
    }

    fn pruefen_bis_kein_kopf(&self) -> Pruefung {
        if self.saetze.is_empty() {
            // Ein leeres Journal ist kein Fehler: „0 Einträge", kein Panic.
            return Pruefung::Ok {
                eintraege: 0,
                kopf: Kopf {
                    seq: u64::MAX,
                    fort: [0u8; DIGEST],
                },
            };
        }
        let mut erwartete_seq = self.saetze[0].seq;
        let mut letzter_fort: Option<[u8; DIGEST]> = None;
        for s in &self.saetze {
            // Integrität des Satzes selbst: gespeicherter Scheiben-Fort vs.
            // Inhalt. Ein nachträglich veränderter Satz (Bit-Kipp, Texttausch)
            // hat einen Fort, der nicht mehr zu seiner Ableitung passt.
            if !s.ist_unversehrt() {
                return Pruefung::Bruch(Bruch {
                    bei_seq: s.seq,
                    grund: Bruchgrund::FortGefaelscht,
                });
            }
            // Fortlaufende Folge.
            if s.seq != erwartete_seq {
                return Pruefung::Bruch(Bruch {
                    bei_seq: s.seq,
                    grund: Bruchgrund::Luecke,
                });
            }
            // Verknüpfung: genesisankert oder an Vorgänger-Fort.
            match letzter_fort {
                Some(vorher) => {
                    if s.vor != vorher {
                        return Pruefung::Bruch(Bruch {
                            bei_seq: s.seq,
                            grund: Bruchgrund::Verkettung,
                        });
                    }
                }
                None => {
                    // Erster Satz im Fenster. Ist er Kette-Anfang (seq 0), muss
                    // sein `vor` die Genesis sein. Ist der Ring abgeschnitten,
                    // darf er an einem bekannten verlorenen Fort hängen — oder
                    // gar nicht zuordenbar sein (dann verkettet-Bruch nur, wenn
                    // wir einen Anker haben und er nicht passt).
                    if s.seq == 0 {
                        if s.vor != genesis_vor() {
                            return Pruefung::Bruch(Bruch {
                                bei_seq: s.seq,
                                grund: Bruchgrund::GenesisFalsch,
                            });
                        }
                    } else if let Some(alt) = self.verlorener_vor {
                        if s.vor != alt {
                            return Pruefung::Bruch(Bruch {
                                bei_seq: s.seq,
                                grund: Bruchgrund::Verkettung,
                            });
                        }
                    }
                }
            }
            letzter_fort = Some(s.fort());
            erwartete_seq = s.seq.saturating_add(1);
        }
        let kopf = self.kopf().expect("nicht leer ⇒ hat Kopf");
        Pruefung::Ok {
            eintraege: self.saetze.len(),
            kopf,
        }
    }

    /// Serialisiert das gesamte Fenster als aneinandergereihte, feste Slots —
    /// genau das, was M14-2 in die State-Partition schreibt.
    pub fn serialisieren(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.saetze.len() * SATZ_GROESSE);
        for s in &self.saetze {
            out.extend_from_slice(&s.serialisieren());
        }
        out
    }

    /// Liest ein Fenster aus Aneinanderreihung von Slots und **prüft jede
    /// Kette beim Einhängen**: ein Slot mit falschem Fort oder reißender
    /// Verknüpfung wird verworfen, die Kette endet am letzten heilen Satz
    /// (fail-closed: kein Satz hinter dem Bruch erreicht das Journal).
    ///
    /// Gibt zurück, wie viele Sätze übernommen wurden. Ein abgeschnittener
    /// Export ist damit **lesbar bis zur Bruchstelle**, aber der Rest ist raus —
    /// nie wird hinter einem Bruch blind weiter vertraut.
    pub fn lade(&mut self, bytes: &[u8]) -> usize {
        let mut i = 0;
        let mut gelesen = 0;
        while i + SATZ_GROESSE <= bytes.len() {
            let slot = &bytes[i..i + SATZ_GROESSE];
            i += SATZ_GROESSE;
            let s = match Satz::lesen(slot) {
                Some(s) => s,
                None => break, // kein Satz ⇒ Kette endet hier (fail-closed)
            };
            if !s.ist_unversehrt() {
                break; // gespeicherter Fort passt nicht zum Inhalt ⇒ Kette endet hier
            }
            let erwartet_vor = match self.kopf() {
                Some(k) => k.fort,
                None => genesis_vor(),
            };
            if self.is_empty() {
                if s.seq != 0 || s.vor != erwartet_vor {
                    break; // Kopf passt nicht zur Genesis — nichts übernehmen
                }
            } else if s.vor != erwartet_vor {
                break; // Verknüpfung gerissen
            }
            self.saetze.push(s);
            self.gesamt = self.gesamt.max(s.seq + 1);
            gelesen += 1;
        }
        gelesen
    }

    /// Lädt ein **Fenster**, wie [`Journal::serialisieren`] es schreibt — auch
    /// wenn es **mitten in der Kette** beginnt (der Ring ist überlaufen, der
    /// Fensteranfang ist nicht mehr die Genesis). Das ist der Lader der
    /// Scheiben-Ablege [`ablage`].
    ///
    /// Beginnt der erste Satz nicht bei `seq 0`, wird sein `vor` als
    /// [`Journal::verlorener_vor`] gesetzt: die Kette bleibt dann innerlich
    /// prüfbar, ohne eine falsche Genesis vorzuspielen. Genau wie [`lade`] gilt
    /// **fail-closed**: ein Satz mit falschem Fort oder reißender Verknüpfung
    /// beendet das Einhängen — nie wird hinter einem Bruch weiter vertraut.
    pub fn lade_fenster(&mut self, bytes: &[u8]) -> usize {
        let mut i = 0;
        let mut gelesen = 0;
        while i + SATZ_GROESSE <= bytes.len() {
            let slot = &bytes[i..i + SATZ_GROESSE];
            i += SATZ_GROESSE;
            let s = match Satz::lesen(slot) {
                Some(s) => s,
                None => break, // kein Satz ⇒ Fenster endet hier (fail-closed)
            };
            if !s.ist_unversehrt() {
                break; // gespeicherter Fort passt nicht zum Inhalt ⇒ Ende
            }
            if self.is_empty() {
                // Erster überlebender Satz: ist er nicht Kette-Anfang, ist sein
                // Vorgänger aus dem Fenster gefallen — als Anker vermerken.
                if s.seq != 0 {
                    self.verlorener_vor = Some(s.vor);
                }
            } else {
                let erwartet_vor = self.kopf().expect("nicht leer ⇒ hat Kopf").fort;
                if s.vor != erwartet_vor {
                    break; // Verknüpfung gerissen
                }
            }
            self.saetze.push(s);
            self.gesamt = self.gesamt.max(s.seq + 1);
            gelesen += 1;
        }
        gelesen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn einfuegen(j: &mut Journal, n: usize) {
        for i in 0..n {
            j.schreibe(Art::Sonstiges, Quelle::Kern, b"ereignis", Some(i as u64));
        }
    }

    #[test]
    fn leer_kein_panic() {
        let j = Journal::neu(8);
        assert_eq!(j.len(), 0);
        assert!(j.kopf().is_none());
        // „0 Einträge", kein Panic.
        match j.pruefen() {
            Pruefung::Ok { eintraege, .. } => assert_eq!(eintraege, 0),
            other => panic!("leer soll Ok/0 sein, war {other:?}"),
        }
    }

    #[test]
    fn anhaengen_lesen_rundlauf() {
        let mut j = Journal::neu(16);
        einfuegen(&mut j, 5);
        assert_eq!(j.len(), 5);
        assert!(matches!(j.pruefen(), Pruefung::Ok { eintraege: 5, .. }));
        // Serilisieren → laden in ein frisches Journal ⇒ dieselbe Kette.
        let bytes = j.serialisieren();
        assert_eq!(bytes.len(), 5 * SATZ_GROESSE);
        let mut k = Journal::neu(16);
        assert_eq!(k.lade(&bytes), 5);
        assert_eq!(k.kopf(), j.kopf());
        assert!(matches!(k.pruefen(), Pruefung::Ok { eintraege: 5, .. }));
    }

    #[test]
    fn seq_monoton() {
        let mut j = Journal::neu(4);
        assert_eq!(
            j.schreibe(Art::Systemstart, Quelle::Kern, b"start", Some(0)),
            Some(0)
        );
        assert_eq!(
            j.schreibe(Art::EptVerletzung, Quelle::Rosshyp, b"verletzung", None),
            Some(1)
        );
        assert_eq!(
            j.schreibe(Art::JournalNot, Quelle::RossJournal, b"voll", None),
            Some(2)
        );
    }

    #[test]
    fn bit_flip_alter_satz_nennt_bruchstelle() {
        let mut j = Journal::neu(16);
        einfuegen(&mut j, 6);
        // Satz mit seq=2 im Fenster angreifen: ein Bit im Textfeld kippen,
        // Fort im Slot unangetastet lassen.
        let idx = 2;
        let mut bytes = j.serialisieren();
        let off = idx * SATZ_GROESSE;
        // Offsets aus satz.rs: Text beginnt bei 58.
        bytes[off + 58] ^= 0x08;
        let mut k = Journal::neu(16);
        // lade ist fail-closed: übernimmt nur bis zum Bruch, hier 2 Sätze.
        assert_eq!(k.lade(&bytes), 2, "Kette endet am manipulationsfreien Teil");

        // Direkte Vorwärtsprüfung eines Journals mit eingebautem Bruch: Wir
        // bauen den manipulierten Satz ins Fenster und lassen pruefen ran.
        let mut angreifer = Journal::neu(16);
        einfuegen(&mut angreifer, 6);
        // Verändere den seq=2-Satz im internen Fenster und prüfe.
        {
            let s = &mut angreifer.saetze[2];
            // Fort neu? Nein — wir lassen den gespeicherten Fort alt, ändern
            // den Inhalt: dazu muss das Fenster einen korrupten Satz halten.
            // Wir serialisieren, kippen, und lesen den Satz zurück (fort alt).
            let mut b = s.serialisieren();
            b[58] ^= 0x08;
            *s = Satz::lesen(&b).unwrap();
        }
        match angreifer.pruefen() {
            Pruefung::Bruch(b) => {
                assert_eq!(b.bei_seq, 2, "exakt die Folge des manipulierten Satzes");
                assert_eq!(b.grund, Bruchgrund::FortGefaelscht);
            }
            other => panic!("Bruch erwartet, war {other:?}"),
        }
    }

    #[test]
    fn luecke_bei_entferntem_satz() {
        let mut j = Journal::neu(16);
        einfuegen(&mut j, 5);
        // Entferne einen mittleren Satz ⇒ die Folge springt (seq 2 fehlt).
        j.saetze.remove(2);
        match j.pruefen() {
            Pruefung::Bruch(b) => {
                assert_eq!(b.grund, Bruchgrund::Luecke);
                assert_eq!(
                    b.bei_seq, 3,
                    "der erste Satz nach der Lücke meldet den Sprung"
                );
            }
            other => panic!("Lücken-Bruch erwartet, war {other:?}"),
        }
    }

    #[test]
    fn verkettung_reisst_bei_geaendertem_glied() {
        let mut j = Journal::neu(16);
        einfuegen(&mut j, 4); // seq 0..3
                              // Angreifer ändert den INHALT (art) von Glied seq=1 und rechnet NUR
                              // dessen Fort neu — das Glied bleibt selbst-konsistent, der Link zu
                              // seq 0 unangetastet. Die Folgekette kann er nicht nachziehen, ohne
                              // dass seq 2 abreißt (sein `vor` zeigt noch auf seq 1s alten Fort).
        j.saetze[1].art = Art::JournalNot;
        j.saetze[1].fort_gespeichert = j.saetze[1].fort();
        match j.pruefen() {
            Pruefung::Bruch(b) => {
                assert_eq!(b.grund, Bruchgrund::Verkettung);
                assert_eq!(
                    b.bei_seq, 2,
                    "seq 2 zeigt noch auf den alten Fort von seq 1"
                );
            }
            other => panic!("Verkettungs-Bruch erwartet, war {other:?}"),
        }
    }

    #[test]
    fn ring_voll_aeltester_weicht_kopf_bleibt_pruefbar() {
        let mut j = Journal::neu(3);
        einfuegen(&mut j, 3);
        assert_eq!(j.len(), 3);
        assert!(!j.abgeschnitten());
        // Vierter Satz: seq=0 weicht, Kopf bleibt prüfbar.
        j.schreibe(Art::JournalNot, Quelle::RossJournal, b"vierter", None);
        assert_eq!(j.len(), 3, "Ring wächst nicht über die Kapazität");
        assert!(j.abgeschnitten());
        // Der gebliebene Kopf ist seq=3.
        assert_eq!(j.kopf().unwrap().seq, 3);
        // Innerlich ist der Ring weiter prüfbar (abgeschnitten, nicht gebrochen).
        assert!(matches!(j.pruefen(), Pruefung::Ok { eintraege: 3, .. }));
        // Und gegen den eigenen Kopf geprüft: ok.
        let kopf = j.kopf().unwrap();
        assert!(matches!(j.pruefen_gegen(kopf), Pruefung::Ok { .. }));
    }

    #[test]
    fn kopf_ueberlebt_neustart_und_findet_rollback() {
        let mut j = Journal::neu(16);
        einfuegen(&mut j, 4);
        let kopf = j.kopf().unwrap();
        // „Boot": Fenster wiederherstellen und gegen Kopf prüfen.
        let bytes = j.serialisieren();
        let mut boot = Journal::neu(16);
        boot.lade(&bytes);
        assert!(matches!(boot.pruefen_gegen(kopf), Pruefung::Ok { .. }));

        // Angriff: zwei neueste Sätze abschneiden (Rollback). Ring wirkt innerlich
        // konsistent, endet aber früher als der gespeicherte Kopf.
        let mut gekappt = boot.serialisieren();
        let neu_len = (4 - 2) * SATZ_GROESSE;
        gekappt.truncate(neu_len);
        let mut boot2 = Journal::neu(16);
        boot2.lade(&gekappt);
        assert!(
            matches!(boot2.pruefen(), Pruefung::Ok { eintraege: 2, .. }),
            "innerlich ok"
        );
        match boot2.pruefen_gegen(kopf) {
            Pruefung::Bruch(b) => assert_eq!(b.grund, Bruchgrund::KopfVerloren),
            other => panic!("KopfVerloren erwartet, war {other:?}"),
        }
    }

    #[test]
    fn kapazitaet_null_fail_closed() {
        let mut j = Journal::neu(0);
        // Nirgends Platz ⇒ Anhängen schlägt fehl, meldet aber keinen Phantom-Satz.
        assert_eq!(
            j.schreibe(Art::JournalNot, Quelle::RossJournal, b"nirgends", None),
            None
        );
        assert_eq!(j.len(), 0);
    }

    #[test]
    fn genesis_manipulation_faellt_auf() {
        let mut j = Journal::neu(16);
        einfuegen(&mut j, 3);
        // `vor` des ersten Satzes verfälschen **und dessen Fort nachrechnen**,
        // damit der Satz selbst-konsistent bleibt — sonst fängt ihn zuerst die
        // Fort-Prüfung. So bleibt nur die Genesis-Abweichung als Grund übrig.
        j.saetze[0].vor = [7u8; DIGEST];
        j.saetze[0].fort_gespeichert = j.saetze[0].fort();
        match j.pruefen() {
            Pruefung::Bruch(b) => assert_eq!(b.grund, Bruchgrund::GenesisFalsch),
            other => panic!("GenesisFalsch erwartet, war {other:?}"),
        }
    }

    #[test]
    fn lade_verwirft_nach_bruch() {
        let mut j = Journal::neu(16);
        einfuegen(&mut j, 5);
        let mut bytes = j.serialisieren();
        // Letzten Satz kaputt machen (Version falsch) ⇒ lade stoppt davor.
        let off = (5 - 1) * SATZ_GROESSE;
        bytes[off] = 99;
        let mut k = Journal::neu(16);
        assert_eq!(k.lade(&bytes), 4, "nichts hinter dem Bruch wird übernommen");
    }
}
