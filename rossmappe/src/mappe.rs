//! Die Mappe — Ross' eigener schreibbarer Dateispeicher auf der State-Partition.
//!
//! Lage (Abstände von `state.first_lba`, alles in LBAs à 512 Byte):
//!
//! ```text
//!  0         Bootzustand      (M2)
//!  1         Kontentop        (M3-7)
//!  2         Sperrliste       (M3-8, §9)
//!  3 .. 35   Journal          (M14: Header + 16 KiB Ring bei KAP = 64)
//!  36 .. 67  Anker-Tafel      (M21-2-B, wandert mit dem Journal)
//!  68        Tafel-Boden      (M21-2)
//!  128 .. 143 Verzeichnis A   (16 LBAs)   ── Mappe: zwei Kopien wie die GPT
//!  144 .. 159 Verzeichnis B   (16 LBAs)
//!  160 ..1183 Datenraum       (1024 LBAs = 512 KiB, append-eigen)
//! ```
//!
//! Der Sprung von 68 auf 128 ist Polster: `TAFEL_ABSTAND` hängt an `KAP` und
//! rückt mit, wenn das Journal je wächst — bis KAP ≈ 182 rückt nichts in die
//! Mappe hinein. Wer die Geometrie ändert, ändert sie **hier** und in
//! `kernel`/`rossrescue` — die Mappe prüft beim Öffnen gegen die
//! Partitions- und Gerätekanten (`checked_*`, fail-closed).
//!
//! Transaktion: Ändern heißt — neue Daten-LBAs schreiben, dann ein **neues
//! Verzeichnis** (Folge + 1) nach A schreiben und per Rücklesung bestätigen,
//! dann B nachziehen. Ein Riss erwischt höchstens eine Kopie mitten im Schreiben;
//! die andere bleibt die jüngere vollständige. Ein halber Schreibvorgang kann
//! keine Datei ergeben: ohne bestätigtes Verzeichnis zeigt die Scheibe nur die
//! alte Folge — die neuen Daten-LBAs sind verwaistes Polster, kein Inhalt.
//!
//! Löschungen sind **Gräber** (Grabmale im Verzeichnis): Liste und Lesezugriff
//! überspringen sie, die Zahl bleibt dem Wächter erhalten, und die Tafelplätze
//! werden nie frei — wer Gräber auffressen lässt, kann die Mappe nicht durch
//! Lösch-Stürme unbegrenzt umbauen. Physische Rückgabe gibt es nur durch
//! Neusortieren (`formatieren`), und das ist Verwaltungs-, nicht Laufzeitwerk.

use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use rossblk::{crc32, BlockDevice};

use crate::waechter::{Aenderung, Aktion, Sturm, Waechter};

/// Bytes je LBA — Ross' Grundmaß (wie die State-Partition es bietet).
pub const LBA_BYTES: usize = 512;

/// Magie des Verzeichnisblocks.
pub const VERZ_MAGIE: [u8; 4] = *b"RMDR";
/// Ausgabung — eine Änderung am Format hebt sie.
pub const FASSUNG: u8 = 1;

/// Verzeichniskopie A (Abstand von `state.first_lba`). Bewusst bei 128, damit
/// das Tafel-Gebiet (36–67) und sein Boden (68) Platz haben und mit `KAP`
/// mitrücken können, ohne die Mappe je anzufassen.
pub const VERZ_A_ABSTAND: u64 = 128;
/// Verzeichniskopie B.
pub const VERZ_B_ABSTAND: u64 = 144;
/// Größe einer Verzeichniskopie in LBAs.
pub const VERZ_LBAS: u64 = 16;
/// Größe einer Verzeichniskopie in Bytes.
pub const VERZ_B: usize = VERZ_LBAS as usize * LBA_BYTES;
/// Erste Daten-LBA (Abstand von `state.first_lba`).
pub const DATEN_ABSTAND: u64 = VERZ_B_ABSTAND + VERZ_LBAS;
/// Größe des Datenraums in LBAs.
pub const DATEN_LBAS: u64 = 1024;
/// Was eine Mappe ab `state.first_lba` zusammen braucht (Schluss-Kante).
pub const BENOTIGTE_LBAS: u64 = DATEN_ABSTAND + DATEN_LBAS;
/// Die State-Partition ist fest 2048 LBAs groß (GPT: 24582..26629) — die
/// Mappe darf nie über sie hinausreichen, sonst frisst sie Nachbarn.
pub const STATE_LBAS: u64 = 2048;
const _: () = assert!(BENOTIGTE_LBAS <= STATE_LBAS);

/// Harte Tafelgröße: nie mehr Datensätze — auch nicht Gräber. Bewusst
/// größer als die Wächter-Kappe: ein einziger Sturm darf die Tafel nicht
/// fullen und damit die `Voll`-Absage vorspielen, wo eigentlich der
/// Waechter waere. Groesster Wert, der in eine Verzeichniskopie passt:
/// `KOPF_B + n * REKORD_B + 4 <= VERZ_B` => n <= 85.
pub const MAX_DATEIEN: usize = 80;
/// Längster Dateiname in Bytes.
pub const NAME_B: usize = 48;
/// Längster Urhebername in Bytes — teilt den Nennungsraum mit dem Wächter.
pub const URHEBER_B: usize = 24;
const _: () = assert!(URHEBER_B == crate::waechter::AKTEUR_B);
/// Größte einzelne Datei in Bytes.
pub const MAX_DATEI_B: usize = 16 * 1024;
/// Größe eines Tafelsatzes in Bytes.
pub const REKORD_B: usize = 96;
/// Kopfgröße des Verzeichnisblocks vor dem ersten Satz.
const KOPF_B: usize = 16;
/// Byte, ab dem die CRC des Verzeichnisses steht; danach Null-Reservat.
const CRC_FELD_B: usize = KOPF_B + MAX_DATEIEN * REKORD_B;
/// Grabmal-Flag im Satz.
const FLAG_GRAB: u8 = 1;
/// Köder-Flag im Satz (M16-2/S-6): die Datei ist ein benannter Lockvogel —
/// sichtbar wie jede Datei, aber Kennzeichnung und Inhalt sagen: Attrappe.
const FLAG_KOEDER: u8 = 2;

/// Alle benannten Absagen dieses Speichers (S-3: jeder Fehlweg hat ein Wort).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fehler {
    /// Die Scheibe selbst sagte nein.
    Io,
    /// Geschriebene Bytes kamen nicht gleich zurück — kein Commit.
    Bestaetigt,
    /// Frisches Medium: hier liegt (noch) keine Mappe — **kein** stilles „leer".
    Unformatiert,
    /// Beide Verzeichniskopien sind Müll — Rescue ist am Zug, nie Raten.
    Unlesbar,
    /// Eine gültige Mappe liegt schon — `formatieren` überschreibt nicht.
    Formatiert,
    /// State-Partition oder Gerät zu klein für die Geometrie.
    ZuKlein,
    /// Blockgröße nicht 512 — Ross' Grundmaß fehlt.
    Blockgroesse,
    /// Name oder Urheber außerhalb des Nennungsraums (a–z 0–9 . _ -).
    NameUngueltig,
    /// Dieser sichtbare Name ist schon vergeben.
    Existiert,
    /// Kein sichtbarer Datensatz dieses Namens.
    NichtGefunden,
    /// Die Datei gehört einem anderen Akteur — fremdes Eigentum rührt man nicht an.
    FremdesEigentum,
    /// Datei größer als [`MAX_DATEI_B`] — die Kappe ist die Antwort.
    ZuGross,
    /// Tafel voll oder Datenetat erschöpft — benannt, kein Wachsen.
    Voll,
    /// Gelesene Bytes passen nicht zur Prüfsumme des Verzeichnisses.
    Beschadigt,
    /// Der Wächter meldete Sturm — der Akteur ist gesperrt, Nichts geschrieben.
    Sturm(Sturm),
    /// Alle Wächter-Plätze belegt — ein neuer Akteur schreibt hier nicht.
    WaechterVoll,
    /// Der Leser ist nicht nennbar (a–z 0–9 . _ -) — ein unbeobachteter
    /// Leseweg existiert nicht; unbenament lies nur über `lies`.
    KeinLeser,
}

impl Fehler {
    /// Das eine Wort für Konsole, Karte und Journal (derselbe Fehlweg, dasselbe Wort).
    pub fn grund(&self) -> &'static str {
        match self {
            Fehler::Io => "Scheibe verweigerte",
            Fehler::Bestaetigt => "Ruecklesung ungleich",
            Fehler::Unformatiert => "Mappe nicht angelegt",
            Fehler::Unlesbar => "beide Verzeichnisse unlesbar",
            Fehler::Formatiert => "Mappe bereits angelegt",
            Fehler::ZuKlein => "Partition zu klein",
            Fehler::Blockgroesse => "keine 512-B-LBA",
            Fehler::NameUngueltig => "Name nicht nennbar",
            Fehler::Existiert => "Name schon vergeben",
            Fehler::NichtGefunden => "kein solcher Name",
            Fehler::FremdesEigentum => "fremdes Eigentum",
            Fehler::ZuGross => "Datei ueber Kappe",
            Fehler::Voll => "Mappe voll",
            Fehler::Beschadigt => "Pruefsumme paetzt nicht",
            Fehler::Sturm(_) => "Akteur gesperrt",
            Fehler::WaechterVoll => "Waechter voll",
            Fehler::KeinLeser => "Leser nicht nennbar",
        }
    }
}

/// Ein sichtbarer Datensatz, wie ihn die Liste zeigt.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Info {
    pub name: String,
    pub urheber: String,
    pub laenge: u32,
    /// Folge des Verzeichnisses, das diese Datei zuletzt änderte.
    pub folge: u32,
    /// Lockvogel (M16-2/S-6): für den Angreifer Daten, für Ross benannte
    /// Attrappe — ihr Antreffen ist ein Ereignis, ihr Inhalt ist wertlos.
    pub koeder: bool,
}

/// Ein Tafelsatz inklusive Grabmal-Zustand und Lage.
#[derive(Clone, Copy)]
struct Rekord {
    grab: bool,
    /// Lockvogel-Kennzeichnung (M16-2/S-6) — wandert mit dem Satz durch CRC
    /// und Rücklesung; ein gekipptes Bit macht das Bild unlesbar, nicht einen
    /// Köder zum Wert.
    koeder: bool,
    name: [u8; NAME_B],
    nlen: u8,
    urh: [u8; URHEBER_B],
    ulen: u8,
    /// Erste Daten-LBA, Abstand von [`DATEN_ABSTAND`].
    start: u32,
    /// Bytes der Datei.
    laenge: u32,
    /// Verzeichnisfolge bei der letzten Änderung.
    folge: u32,
    /// CRC32 über die Datei-Bytes.
    pruef: u32,
}

impl Rekord {
    fn heisst(&self, name: &str) -> bool {
        !self.grab && &self.name[..usize::from(self.nlen)] == name.as_bytes()
    }
    fn namen(&self) -> (&str, &str) {
        (
            core::str::from_utf8(&self.name[..usize::from(self.nlen)]).unwrap_or(""),
            core::str::from_utf8(&self.urh[..usize::from(self.ulen)]).unwrap_or(""),
        )
    }
    fn info(&self) -> Info {
        let (n, u) = self.namen();
        Info {
            name: n.to_string(),
            urheber: u.to_string(),
            laenge: self.laenge,
            folge: self.folge,
            koeder: self.koeder,
        }
    }
}

/// Das geladene Verzeichnis: Folge, Allokationszeiger, Tafel.
#[derive(Clone)]
struct Verz {
    folge: u32,
    /// Nächste freie Daten-LBA (Abstand von [`DATEN_ABSTAND`]).
    nachste: u32,
    records: Vec<Rekord>,
}

impl Verz {
    fn leer() -> Self {
        Verz {
            folge: 0,
            nachste: 0,
            records: Vec::new(),
        }
    }
}

/// Nennungsraum (Wächter wie Sperren): klein, Ziffern, Punkt, Unterstrich,
/// Bindestrich — kein Schrägstrich, damit in einen Namen kein Pfad gehört.
/// Ein Punkt am Anfang ist erlaubt: versteckte Lockvögel (M16-2) wohnen hier.
fn zeichen_pruefen(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= NAME_B
        && name.bytes().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-')
        })
}

fn urheber_pruefen(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= URHEBER_B
        && name.bytes().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-')
        })
}

/// Ross' eigene, schreibbare Mappe. Sie **leiht** das Schreibgerät nur aus
/// (Borrow, kein Besitz): Der Kernel hält die Scheibe in Händen und kann —
/// wie beim Journal-Überzug — weitere Gerätefenster darauf öffnen; die Mappe
/// schreibt nie, während ein anderer Aufrufer an derselben Scheibe arbeitet.
/// Der Wächter ist eingebaut — ändernde Aufrufe laufen durch ihn hindurch.
pub struct Mappe<'a, D: BlockDevice + ?Sized> {
    dev: &'a mut D,
    basis: u64,
    verz: Verz,
    waechter: Waechter,
}

impl<'a, D: BlockDevice + ?Sized> Mappe<'a, D> {
    /// Öffnet die Mappe auf der State-Partition ab `state_anfang`.
    ///
    /// Liest beide Verzeichniskopien und entscheidet streng: gültige Kopien
    /// gewinnen (bei Folgegleichheit müssen die Bytes gleich sein), Müll neben
    /// Null ist `Unlesbar` (Raten ist verboten), zweimal Null ist
    /// `Unformatiert`.
    pub fn oeffnen(dev: &'a mut D, state_anfang: u64) -> Result<Mappe<'a, D>, Fehler> {
        if dev.block_size() != LBA_BYTES {
            return Err(Fehler::Blockgroesse);
        }
        let ende = state_anfang
            .checked_add(BENOTIGTE_LBAS)
            .ok_or(Fehler::ZuKlein)?;
        if ende > dev.block_count() {
            return Err(Fehler::ZuKlein);
        }
        let fa = Self::fund(&*dev, state_anfang + VERZ_A_ABSTAND)?;
        let fb = Self::fund(&*dev, state_anfang + VERZ_B_ABSTAND)?;
        let verz = match (fa, fb) {
            (Fund::Gut(x), Fund::Gut(y)) => {
                if x.folge > y.folge {
                    x
                } else if y.folge > x.folge {
                    y
                } else if x.records_gleich(&y) && x.nachste == y.nachste {
                    x
                } else {
                    // Gleiche Folge, verschiedener Inhalt — welche Tat zuletzt
                    // geschah, ist nicht mehr erkennbar.
                    return Err(Fehler::Unlesbar);
                }
            }
            // Muell neben einer gueltigen Kopie ist der frisch gerissene Satz:
            // A wird pro Transaktion zuerst beschrieben, B hinkt nach — die
            // gueltige Kopie ist damit die aeltere Vollstaendige. Nie raten,
            // nie mischen.
            (Fund::Gut(x), _) | (_, Fund::Gut(x)) => x,
            (Fund::Null, Fund::Null) => return Err(Fehler::Unformatiert),
            _ => return Err(Fehler::Unlesbar),
        };
        Ok(Mappe {
            dev,
            basis: state_anfang,
            verz,
            waechter: Waechter::neu(),
        })
    }

    /// Legt eine frische Mappe an — nur auf echtem Null-Grund. Liegt dort
    /// schon etwas, kommt `Formatiert` (überschreiben ist Verwaltungsakt mit
    /// eigenem Weg, nie ein Nebenprodukt des Öffnens).
    pub fn formatieren(dev: &'a mut D, state_anfang: u64) -> Result<Mappe<'a, D>, Fehler> {
        if dev.block_size() != LBA_BYTES {
            return Err(Fehler::Blockgroesse);
        }
        let ende = state_anfang
            .checked_add(BENOTIGTE_LBAS)
            .ok_or(Fehler::ZuKlein)?;
        if ende > dev.block_count() {
            return Err(Fehler::ZuKlein);
        }
        let fa = Self::fund(&*dev, state_anfang + VERZ_A_ABSTAND)?;
        let fb = Self::fund(&*dev, state_anfang + VERZ_B_ABSTAND)?;
        match (fa, fb) {
            (Fund::Gut(_), _) | (_, Fund::Gut(_)) => return Err(Fehler::Formatiert),
            (Fund::Null, Fund::Null) => {}
            // Muell ueberschreibt man nicht blind, ohne dass jemand hingesehen
            // hat: Rescue ist am Zug.
            _ => return Err(Fehler::Unlesbar),
        }
        let verz = Verz::leer();
        let bbytes = verz_bytes(&verz);
        dev.write_blocks(state_anfang + VERZ_A_ABSTAND, &bbytes)
            .map_err(|_| Fehler::Io)?;
        let mut zurueck = [0u8; VERZ_B];
        dev.read_blocks(state_anfang + VERZ_A_ABSTAND, &mut zurueck)
            .map_err(|_| Fehler::Io)?;
        if zurueck != bbytes {
            return Err(Fehler::Bestaetigt);
        }
        dev.write_blocks(state_anfang + VERZ_B_ABSTAND, &bbytes)
            .ok();
        Ok(Mappe {
            dev,
            basis: state_anfang,
            verz,
            waechter: Waechter::neu(),
        })
    }

    pub fn waechter(&self) -> &Waechter {
        &self.waechter
    }

    pub fn waechter_mut(&mut self) -> &mut Waechter {
        &mut self.waechter
    }

    /// Stand für Konsole und Karte: (Verzeichnisfolge, verbrauchte LBAs,
    /// sichtbare Dateien).
    pub fn stand(&self) -> (u32, u32, usize) {
        (
            self.verz.folge,
            self.verz.nachste,
            self.verz.records.iter().filter(|r| !r.grab).count(),
        )
    }

    /// Die sichtbaren Dateien (Gräber nie).
    pub fn liste(&self) -> Vec<Info> {
        self.verz
            .records
            .iter()
            .filter(|r| !r.grab)
            .map(Rekord::info)
            .collect()
    }

    pub fn info(&self, name: &str) -> Option<Info> {
        self.verz
            .records
            .iter()
            .find(|r| r.heisst(name))
            .map(Rekord::info)
    }

    /// Liest eine Datei und prüft die Bytes gegen die Verzeichnis-Prüfsumme.
    /// Unbenannter Leseweg: er meldet keinen Treffer — ein Köder, den niemand
    /// als Leser benennt, bleibt unauffällig. Wer beobachtet lesen will,
    /// benutze `lies_als`.
    pub fn lies(&self, name: &str) -> Result<(Info, Vec<u8>), Fehler> {
        let r = *self
            .verz
            .records
            .iter()
            .find(|r| r.heisst(name))
            .ok_or(Fehler::NichtGefunden)?;
        let (_, _, mut daten) = self.lies_extent(r.start, r.laenge)?;
        daten.truncate(r.laenge as usize);
        if crc32(&daten) != r.pruef {
            return Err(Fehler::Beschadigt);
        }
        Ok((r.info(), daten))
    }

    // ---- Köderfeld (M16-2/S-6) ---------------------------------------------

    /// Trifft ein Lesen dieses Namens auf einen Lockvogel? (Gräber treffen nie.)
    pub fn tritt_bei(&self, name: &str) -> bool {
        self.verz.records.iter().any(|r| r.heisst(name) && r.koeder)
    }

    /// **Beobachteter** Leseweg (M16-2): liest wie `lies`, meldet aber das
    /// Antreffen eines Lockvogels dem Wächter — die Hemmung des Lesers wächst
    /// (Tarpit). Der Leser muss nennbar sein (a–z 0–9 `. _ -`): ein
    /// unbeobachteter Weg durchs Köderfeld gibt es nicht. Das Antreffen ist
    /// **kein** Scheitern: bytes kommen zurück, die Datei ist gelesen; gemeldet
    /// wird der Fund als drittes Glied (`true` = Treffer). Warten ist nicht
    /// Sache der Mappe — die Mappe hat keine Uhr; der Kernel bremst den Leser
    /// um `waechter().hemmzeit(leser)` Millisekunden, bevor er ihn weiterlässt.
    pub fn lies_als(
        &mut self,
        leser: &str,
        name: &str,
        zeit_ms: u64,
    ) -> Result<(Info, Vec<u8>, bool), Fehler> {
        if !urheber_pruefen(leser) {
            return Err(Fehler::KeinLeser);
        }
        let r = *self
            .verz
            .records
            .iter()
            .find(|r| r.heisst(name))
            .ok_or(Fehler::NichtGefunden)?;
        let (_, _, mut daten) = self.lies_extent(r.start, r.laenge)?;
        daten.truncate(r.laenge as usize);
        if crc32(&daten) != r.pruef {
            return Err(Fehler::Beschadigt);
        }
        // Der Fund wird gemeldet, egal ob die Hemmung zählen konnte (volle
        // Akteurtafel darf einen Treffer nicht unsichtbar machen — S-3).
        if r.koeder {
            self.waechter.koeder_treffer(leser, zeit_ms);
        }
        Ok((r.info(), daten, r.koeder))
    }

    /// Zahl der sichtbaren Lockvögel (Stand für Konsole und Karte).
    pub fn zehle_koeder(&self) -> usize {
        self.verz
            .records
            .iter()
            .filter(|r| !r.grab && r.koeder)
            .count()
    }

    // ---- Ändern (jeder Weg läuft durch den Wächter) ----------------------

    /// Legt eine neue Datei an. Bei `Okay` des Wächters wird geschrieben;
    /// jede Absage schreibt **nichts** (S-5).
    pub fn lege_an(
        &mut self,
        urheber: &str,
        name: &str,
        daten: &[u8],
        zeit_ms: u64,
    ) -> Result<u32, Fehler> {
        self.lege_mit(urheber, name, daten, zeit_ms, false)
    }

    /// Legt einen **Lockvogel** aus (M16-2/S-6): sichtbar wie jede Datei, mit
    /// Köder-Kennzeichnung im Satz. Der Inhalt gehört dem Auslegenden — nach
    /// §13-Tor 4 muss er erkennbar Attrappe sein (keine Falle, kein Wert);
    /// geprüft wird er hier nicht, denn Köder sind Daten, kein Format.
    /// Das Legen ist eine Tat der Verwaltung und zählt wie jede Änderung.
    pub fn lege_koeder(
        &mut self,
        urheber: &str,
        name: &str,
        daten: &[u8],
        zeit_ms: u64,
    ) -> Result<u32, Fehler> {
        self.lege_mit(urheber, name, daten, zeit_ms, true)
    }

    fn lege_mit(
        &mut self,
        urheber: &str,
        name: &str,
        daten: &[u8],
        zeit_ms: u64,
        koeder: bool,
    ) -> Result<u32, Fehler> {
        self.waechter_einlage(urheber, Aenderung::Neu, zeit_ms)?;
        if !zeichen_pruefen(name) {
            return Err(Fehler::NameUngueltig);
        }
        if daten.len() > MAX_DATEI_B {
            return Err(Fehler::ZuGross);
        }
        if self.verz.records.iter().any(|r| r.heisst(name)) {
            return Err(Fehler::Existiert);
        }
        if self.verz.records.len() >= MAX_DATEIEN {
            return Err(Fehler::Voll);
        }
        let (start, lbas) = self.reservieren(daten.len() as u32)?;
        self.schreibe_daten(start, daten)?;
        let mut neu = self.verz.clone();
        neu.folge = neu.folge.checked_add(1).ok_or(Fehler::Voll)?;
        neu.nachste = neu.nachste.checked_add(lbas).ok_or(Fehler::Voll)?;
        neu.records
            .push(rekord_aus(name, urheber, start, daten, neu.folge, koeder));
        self.schreibe_verz(&neu)?;
        Ok(neu.folge)
    }

    /// Überschreibt eine eigene Datei vollständig (append-eigen: neue Bytes,
    /// alte Extents bleiben Polster bis zur Neusortierung).
    pub fn ersetze(
        &mut self,
        urheber: &str,
        name: &str,
        daten: &[u8],
        zeit_ms: u64,
    ) -> Result<u32, Fehler> {
        self.waechter_einlage(urheber, Aenderung::Umschreiben, zeit_ms)?;
        if daten.len() > MAX_DATEI_B {
            return Err(Fehler::ZuGross);
        }
        let idx = self
            .verz
            .records
            .iter()
            .position(|r| r.heisst(name))
            .ok_or(Fehler::NichtGefunden)?;
        if self.verz.records[idx].namen().1 != urheber {
            return Err(Fehler::FremdesEigentum);
        }
        let (start, lbas) = self.reservieren(daten.len() as u32)?;
        self.schreibe_daten(start, daten)?;
        let mut neu = self.verz.clone();
        neu.folge = neu.folge.checked_add(1).ok_or(Fehler::Voll)?;
        neu.nachste = neu.nachste.checked_add(lbas).ok_or(Fehler::Voll)?;
        // Wer einen Lockvogel überschreibt, nimmt ihn aus dem Dienst: der
        // Inhalt ist jetzt echt und darf nicht weiter Treffer melden
        // (§13-Tor 4 — die Kennzeichnung muss zur Wahrheit passen).
        neu.records[idx] = rekord_aus(name, urheber, start, daten, neu.folge, false);
        self.schreibe_verz(&neu)?;
        Ok(neu.folge)
    }

    /// Benennt eine eigene Datei um. Zählt als Umbenennen — das Verschlüsselungs-
    /// muster „gleiches Wort, neue Endung" läuft genau hier durch (§17: die Tat
    /// zählt, nicht die Endung).
    pub fn benenne_um(
        &mut self,
        urheber: &str,
        alt: &str,
        neu_name: &str,
        zeit_ms: u64,
    ) -> Result<u32, Fehler> {
        self.waechter_einlage(urheber, Aenderung::Umbenennen, zeit_ms)?;
        if !zeichen_pruefen(neu_name) {
            return Err(Fehler::NameUngueltig);
        }
        let idx = self
            .verz
            .records
            .iter()
            .position(|r| r.heisst(alt))
            .ok_or(Fehler::NichtGefunden)?;
        if self.verz.records[idx].namen().1 != urheber {
            return Err(Fehler::FremdesEigentum);
        }
        if alt == neu_name {
            // Die Tat des Wächters war sie schon; Bytes ändert sie keine.
            return Ok(self.verz.folge);
        }
        if self.verz.records.iter().any(|r| r.heisst(neu_name)) {
            return Err(Fehler::Existiert);
        }
        let mut neu = self.verz.clone();
        neu.folge = neu.folge.checked_add(1).ok_or(Fehler::Voll)?;
        let r = &mut neu.records[idx];
        r.nlen = neu_name.len() as u8;
        r.name[..neu_name.len()].copy_from_slice(neu_name.as_bytes());
        r.folge = neu.folge;
        self.schreibe_verz(&neu)?;
        Ok(neu.folge)
    }

    /// Löscht sichtbar — setzt ein Grabmal. Die Bytes bleiben lesbar für
    /// Rettung und Beweismittel; die Tafelplätze bleiben belegt (§13: der
    /// Löschquotient kann die Mappe nicht umbauen).
    pub fn loesche(&mut self, urheber: &str, name: &str, zeit_ms: u64) -> Result<u32, Fehler> {
        self.waechter_einlage(urheber, Aenderung::Loeschen, zeit_ms)?;
        let idx = self
            .verz
            .records
            .iter()
            .position(|r| r.heisst(name))
            .ok_or(Fehler::NichtGefunden)?;
        if self.verz.records[idx].namen().1 != urheber {
            return Err(Fehler::FremdesEigentum);
        }
        let mut neu = self.verz.clone();
        neu.folge = neu.folge.checked_add(1).ok_or(Fehler::Voll)?;
        neu.records[idx].grab = true;
        neu.records[idx].folge = neu.folge;
        self.schreibe_verz(&neu)?;
        Ok(neu.folge)
    }

    // ---- intern -----------------------------------------------------------

    /// Der zentrale Haken: meldet die Tat dem Wächter und übersetzt dessen
    /// Antwort in die Absage. Vor dieser Funktion hat keine ändernde Funktion
    /// die Scheibe berührt; nach ihr darf keine mehr ohne Erlaubnis.
    fn waechter_einlage(
        &mut self,
        urheber: &str,
        art: Aenderung,
        zeit_ms: u64,
    ) -> Result<(), Fehler> {
        if !urheber_pruefen(urheber) {
            return Err(Fehler::NameUngueltig);
        }
        match self.waechter.melde(urheber, art, zeit_ms) {
            Aktion::Okay => Ok(()),
            Aktion::Sturm(s) => Err(Fehler::Sturm(s)),
            Aktion::VerursacherKappe => Err(Fehler::WaechterVoll),
            Aktion::AkteurName => Err(Fehler::NameUngueltig),
        }
    }

    /// Reserviert zusammenhängende Daten-LBAs aus dem Etat (append only).
    fn reservieren(&self, laenge: u32) -> Result<(u32, u32), Fehler> {
        if laenge == 0 {
            return Ok((0, 0));
        }
        let lbas = laenge
            .checked_add(LBA_BYTES as u32 - 1)
            .ok_or(Fehler::Voll)?
            / LBA_BYTES as u32;
        let ende = self.verz.nachste.checked_add(lbas).ok_or(Fehler::Voll)?;
        if ende > DATEN_LBAS as u32 {
            return Err(Fehler::Voll);
        }
        Ok((self.verz.nachste, lbas))
    }

    /// Schreibt Datei-Bytes, auf ein volles LBA-Vielfaches mit Nullen gepolstert.
    fn schreibe_daten(&mut self, start_rel: u32, daten: &[u8]) -> Result<(), Fehler> {
        if daten.is_empty() {
            return Ok(());
        }
        let lbas = daten.len().div_ceil(LBA_BYTES);
        let mut puffer = vec![0u8; lbas * LBA_BYTES];
        puffer[..daten.len()].copy_from_slice(daten);
        let anfang = self
            .basis
            .checked_add(DATEN_ABSTAND)
            .and_then(|x| x.checked_add(u64::from(start_rel)))
            .ok_or(Fehler::ZuKlein)?;
        self.dev
            .write_blocks(anfang, &puffer)
            .map_err(|_| Fehler::Io)
    }

    /// Liest den Extent zurück; der Puffer hat LBA-Weite (Aufrufer stutzt).
    fn lies_extent(&self, start_rel: u32, laenge: u32) -> Result<(u32, u32, Vec<u8>), Fehler> {
        let lbas = (laenge as usize).div_ceil(LBA_BYTES);
        let mut puffer = vec![0u8; lbas * LBA_BYTES];
        let anfang = self
            .basis
            .checked_add(DATEN_ABSTAND)
            .and_then(|x| x.checked_add(u64::from(start_rel)))
            .ok_or(Fehler::ZuKlein)?;
        self.dev
            .read_blocks(anfang, &mut puffer)
            .map_err(|_| Fehler::Io)?;
        Ok((start_rel, laenge, puffer))
    }

    /// Schreibt ein neues Verzeichnis: A zuerst (mit Rücklese-Bestätigung),
    /// dann B nachziehend. Scheitert B, bleibt A die Wahrheit — die Kopie
    /// holt die nächste Transaktion nach; ein verwaistes B macht keinen
    /// Commit rückgängig, den A schon bestätigt hat.
    fn schreibe_verz(&mut self, neu: &Verz) -> Result<(), Fehler> {
        let bytes = verz_bytes(neu);
        let alt = verz_bytes(&self.verz);
        let lba_a = self.basis + VERZ_A_ABSTAND;
        self.dev
            .write_blocks(lba_a, &bytes)
            .map_err(|_| Fehler::Io)?;
        let mut zurueck = [0u8; VERZ_B];
        self.dev
            .read_blocks(lba_a, &mut zurueck)
            .map_err(|_| Fehler::Io)?;
        if zurueck != bytes {
            // Bestätigung fehlgeschlagen: alte Folge zurückschreiben, damit
            // die Scheibe nicht mit einem halben Satz weiterläuft.
            self.dev.write_blocks(lba_a, &alt).ok();
            return Err(Fehler::Bestaetigt);
        }
        self.dev
            .write_blocks(self.basis + VERZ_B_ABSTAND, &bytes)
            .ok();
        self.verz = neu.clone();
        Ok(())
    }

    /// Der Fundzustand eines Verzeichnisblocks: gültig,Nullblock oder Müll.
    /// Ein Io-Fehler der Scheibe ist kein Fund und wird sofort durchgereicht.
    fn fund(dev: &D, lba: u64) -> Result<Fund, Fehler> {
        let mut b = [0u8; VERZ_B];
        dev.read_blocks(lba, &mut b).map_err(|_| Fehler::Io)?;
        match verz_aus_bytes(&b) {
            Ok(Some(v)) => Ok(Fund::Gut(v)),
            Ok(None) => Ok(Fund::Null),
            Err(()) => Ok(Fund::Muell),
        }
    }
}

/// Was ein Blick auf einen Verzeichnisblock ergeben kann.
enum Fund {
    Gut(Verz),
    Null,
    Muell,
}

fn rekord_aus(
    name: &str,
    urheber: &str,
    start: u32,
    daten: &[u8],
    folge: u32,
    koeder: bool,
) -> Rekord {
    let mut r = Rekord {
        grab: false,
        koeder,
        name: [0; NAME_B],
        nlen: name.len() as u8,
        urh: [0; URHEBER_B],
        ulen: urheber.len() as u8,
        start,
        laenge: daten.len() as u32,
        folge,
        pruef: crc32(daten),
    };
    r.name[..name.len()].copy_from_slice(name.as_bytes());
    r.urh[..urheber.len()].copy_from_slice(urheber.as_bytes());
    r
}

impl Verz {
    fn records_gleich(&self, andere: &Verz) -> bool {
        if self.records.len() != andere.records.len() {
            return false;
        }
        self.records
            .iter()
            .zip(andere.records.iter())
            .all(|(x, y)| {
                x.grab == y.grab
                    && x.koeder == y.koeder
                    && x.nlen == y.nlen
                    && x.name[..usize::from(x.nlen)] == y.name[..usize::from(y.nlen)]
                    && x.ulen == y.ulen
                    && x.urh[..usize::from(x.ulen)] == y.urh[..usize::from(y.ulen)]
                    && x.start == y.start
                    && x.laenge == y.laenge
                    && x.folge == y.folge
                    && x.pruef == y.pruef
            })
    }
}

/// Serialisiert das Verzeichnis in den vollen Block — mit Null-Reservat,
/// damit ein Riss hinter dem CRC nicht als „gültig" durchgehen kann.
fn verz_bytes(v: &Verz) -> [u8; VERZ_B] {
    let mut b = [0u8; VERZ_B];
    b[..4].copy_from_slice(&VERZ_MAGIE);
    b[4] = FASSUNG;
    // b[5]: Reservat, bleibt Null.
    b[6..10].copy_from_slice(&v.folge.to_le_bytes());
    b[10..14].copy_from_slice(&v.nachste.to_le_bytes());
    b[14..16].copy_from_slice(&(v.records.len() as u16).to_le_bytes());
    for (i, r) in v.records.iter().enumerate() {
        let a = KOPF_B + i * REKORD_B;
        let mut flags = 0u8;
        if r.grab {
            flags |= FLAG_GRAB;
        }
        if r.koeder {
            flags |= FLAG_KOEDER;
        }
        b[a] = flags;
        b[a + 1] = r.nlen;
        b[a + 2..a + 2 + NAME_B].copy_from_slice(&r.name);
        b[a + 50] = r.ulen;
        b[a + 51..a + 51 + URHEBER_B].copy_from_slice(&r.urh);
        b[a + 75..a + 79].copy_from_slice(&r.start.to_le_bytes());
        b[a + 79..a + 83].copy_from_slice(&r.laenge.to_le_bytes());
        b[a + 83..a + 87].copy_from_slice(&r.folge.to_le_bytes());
        b[a + 87..a + 91].copy_from_slice(&r.pruef.to_le_bytes());
        // b[a + 91..a + 96]: Reservat, bleibt Null.
    }
    let crc = crc32(&b[..CRC_FELD_B]);
    b[CRC_FELD_B..CRC_FELD_B + 4].copy_from_slice(&crc.to_le_bytes());
    // Rest: Null-Reservat und muss Null bleiben.
    b
}

/// Strenges Lesen eines Verzeichnisblocks. `Ok(Some)` = gültig, `Ok(None)` =
/// Nullblock (frisches Medium), `Err` = Müll. Geprüft werden Magie, Fassung,
/// Reservate, Zahl, CRC, Namen gegen den Nennungsraum und das Null-Reservat
/// hinter dem CRC — ein halber Satz kann kein Verzeichnis ergeben.
fn verz_aus_bytes(b: &[u8; VERZ_B]) -> Result<Option<Verz>, ()> {
    if b.iter().all(|x| *x == 0) {
        return Ok(None);
    }
    if b[..4] != VERZ_MAGIE || b[4] != FASSUNG || b[5] != 0 {
        return Err(());
    }
    let folge = u32::from_le_bytes([b[6], b[7], b[8], b[9]]);
    let nachste = u32::from_le_bytes([b[10], b[11], b[12], b[13]]);
    let anzahl = u16::from_le_bytes([b[14], b[15]]) as usize;
    if anzahl > MAX_DATEIEN {
        return Err(());
    }
    let crc_feld = u32::from_le_bytes([
        b[CRC_FELD_B],
        b[CRC_FELD_B + 1],
        b[CRC_FELD_B + 2],
        b[CRC_FELD_B + 3],
    ]);
    if crc32(&b[..CRC_FELD_B]) != crc_feld {
        return Err(());
    }
    if b[CRC_FELD_B + 4..] != [0u8; VERZ_B - CRC_FELD_B - 4] {
        return Err(());
    }
    if nachste > DATEN_LBAS as u32 {
        return Err(());
    }
    let mut records = Vec::with_capacity(anzahl);
    for i in 0..anzahl {
        let a = KOPF_B + i * REKORD_B;
        let flags = b[a];
        if flags & !(FLAG_GRAB | FLAG_KOEDER) != 0 {
            return Err(());
        }
        let nlen = b[a + 1] as usize;
        let ulen = b[a + 50] as usize;
        if nlen == 0 || nlen > NAME_B || ulen == 0 || ulen > URHEBER_B {
            return Err(());
        }
        let mut name = [0u8; NAME_B];
        name[..nlen].copy_from_slice(&b[a + 2..a + 2 + nlen]);
        let mut urh = [0u8; URHEBER_B];
        urh[..ulen].copy_from_slice(&b[a + 51..a + 51 + ulen]);
        // Namen streng gegen den Nennungsraum — auch im Bild gilt: kein Rat.
        let name_s = core::str::from_utf8(&name[..nlen]).map_err(|_| ())?;
        let urh_s = core::str::from_utf8(&urh[..ulen]).map_err(|_| ())?;
        if !zeichen_pruefen(name_s) || !urheber_pruefen(urh_s) {
            return Err(());
        }
        let start = u32::from_le_bytes([b[a + 75], b[a + 76], b[a + 77], b[a + 78]]);
        let laenge = u32::from_le_bytes([b[a + 79], b[a + 80], b[a + 81], b[a + 82]]);
        let rfolge = u32::from_le_bytes([b[a + 83], b[a + 84], b[a + 85], b[a + 86]]);
        let pruef = u32::from_le_bytes([b[a + 87], b[a + 88], b[a + 89], b[a + 90]]);
        if b[a + 91..a + 96] != [0u8; 5] {
            return Err(());
        }
        // Satz-Inhalt muss zum Etat passen: eine Datei, deren Ende durch
        // Daten-LBAs ragt, ist ein kaputtes Bild, kein Inhalt.
        let ende = match u64::from(start).checked_add(u64::from(laenge)) {
            Some(_) => u64::from(start) + u64::from(laenge.div_ceil(LBA_BYTES as u32)),
            None => return Err(()),
        };
        if ende > DATEN_LBAS {
            return Err(());
        }
        records.push(Rekord {
            grab: flags & FLAG_GRAB != 0,
            koeder: flags & FLAG_KOEDER != 0,
            name,
            nlen: nlen as u8,
            urh,
            ulen: ulen as u8,
            start,
            laenge,
            folge: rfolge,
            pruef,
        });
    }
    Ok(Some(Verz {
        folge,
        nachste,
        records,
    }))
}
