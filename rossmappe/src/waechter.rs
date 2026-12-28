//! Der Änderungsraten-Wächter (M16/S-2, reiner Kern — kein I/O, alloziert nie).
//!
//! Der Wächter beantwortet genau eine Frage: **Feuert derselbe Akteur in einem
//! Zeitfenster mehr Änderungen als die Kappe erlaubt?** Er zählt Taten —
//! Anlegen, Umschreiben, Umbenennen, Löschen — und nie Namen oder Endungen
//! (§17: die Endung ist kein Muster-Beweis, die Tat ist es; ein Umbenennen-
//! Sturm zählt als Umbenennen-Sturm, egal welche Endung dabei entsteht).
//!
//! Bewusste Grenzen:
//! * **Feste Fenster, keine Ereignislisten.** Je Akteur läuft ein Fenster
//!   [`FENSTER_MS`] und ein Zähler; überschreitet der Zähler [`KAPPE`], ist
//!   Sturm. Ein Fensterwechsel zählt ab dem Ereignis neu — dass über eine
//!   Fensternaht hinweg 2·Kappe Taten passen, ist bekannt und billig: die
//!   Schwelle soll Stürme im Tausenderbereich trennen, keine
//!   Grenzfall-Arithmetik.
//! * **Sturm bleibt stehen.** Einmal erkannt, meldet der Akteur bei jedem
//!   weiteren Ereignis erneut Sturm — bis `entschaerfen` ihn entlastet (die
//!   Aufhebung ist eine Tat der Verwaltung, kein Zeitablauf: eine
//!   automatische Entsperrung nach Frist wäre ein zweiter Wächter ohne Zeugen).
//! * **Auch der Zähler hat Kappen.** [`MAX_VERURSACHER`] Akteure finden Platz,
//!   der nächste wird **benannt abgewiesen** — fail-closed: wer den Wächter
//!   mit Müll-Akteuren zuparken will, nimmt sich selbst das Recht zu
//!   schreiben, statt dem nächsten Opfer die Augen zu nehmen. Akteur-Namen,
//!   die nicht dem Nennungsraum der Modulsperrliste entsprechen (a–z, 0–9,
//!   `.`, `_`, `-`), werden ebenfalls benannt abgewiesen: was nicht nennbar
//!   ist, kann nicht beobachtet werden, und Unbeobachtetes schreibt hier nicht.
//!
//! Die Schwellen sind hier, nicht versteckt: `FENSTER_MS = 30_000`,
//! `KAPPE = 64`, `MAX_VERURSACHER = 16`.
//!
//! **Tarpit (M16-2/S-6).** Der Wächter führt je Akteur auch eine Hemmung: wer
//! einen Lockvogel antrifft, wird beim nächsten Schritt um `HEMM_GRUND_MS`
//! verzögert, bei jedem weiteren Treffer doppelt so lang, bis `HEMM_KAPPE_MS`.
//! Die Hemmung ist **Bremsen, nicht Blockieren und nicht Strafen** (§13-Tor 4):
//! sie ändert keine Daten, sperrt niemanden aus und erlischt — wie alles hier —
//! mit der Verwaltungstat `entschaerfen`. Ein Lesetreffer zählt **nicht** als
//! Tat: Lesen ist keine Änderung (S-2 zählt Taten, nicht Neugier).

/// Grundverzögerung des Tarpits nach dem ersten Köder-Treffer (Millisekunden).
pub const HEMM_GRUND_MS: u64 = 50;
/// Obergrenze der Hemmung — Verdoppeln endet hier, der Zähler überläuft nie.
pub const HEMM_KAPPE_MS: u64 = 2_000;

/// Dauer des Zählfensters in Millisekunden (auf der Boot-Zeit des Kerns).
pub const FENSTER_MS: u64 = 30_000;
/// Mehr als so viele Änderungen je Akteur und Fenster sind Sturm.
pub const KAPPE: u32 = 64;
/// Harte Obergrenze der beobachteten Akteure — mehr Plätze gibt es nie.
pub const MAX_VERURSACHER: usize = 16;
/// Längste Akteurkennung in Bytes (derselbe Nennungsraum wie `rossrecovery::Sperren`).
pub const AKTEUR_B: usize = 24;

/// Die vier Taten, die der Wächter zählt. „neue Endung" ist keine eigene Tat:
/// sie äußert sich als Anlegen oder Umbenennen — und nur Taten zählen (§17).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Aenderung {
    Neu,
    Umschreiben,
    Umbenennen,
    Loeschen,
}

impl Aenderung {
    pub fn name(&self) -> &'static str {
        match self {
            Aenderung::Neu => "Anlegen",
            Aenderung::Umschreiben => "Umschreiben",
            Aenderung::Umbenennen => "Umbenennen",
            Aenderung::Loeschen => "Loeschen",
        }
    }
}

/// Der benannte Sturm — nennt den Verursacher und die Tatenvorräte des
/// Fensters, damit Konsole, Karte und Journal dasselbe Wort sagen können.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sturm {
    name: [u8; AKTEUR_B],
    len: u8,
    /// Gezählte Änderungen im Fenster, als der Wächter ansprang
    /// (`u32::MAX` bei Zählerüberlauf — der bleibt benannt, nicht still).
    pub zaehler: u32,
    pub fenster_ms: u64,
    /// Gezaehlte `Neu`-Taten im Fenster — die jetzige ist **mitgezaehlt**,
    /// denn der Zaehler misst die Rate, nicht die Quittung. Was wirklich
    /// geschrieben wurde, meldet allein die Mappe (Stand/Liste).
    pub angelegt: u32,
    /// Wie [`Sturm::angelegt`]: Taten inklusive des abgewiesenen Versuchs.
    pub umgeschrieben: u32,
    pub umbenannt: u32,
    pub geloescht: u32,
    grund: &'static str,
}

impl Sturm {
    /// Den Akteur beim Namen.
    pub fn verursacher(&self) -> &str {
        core::str::from_utf8(&self.name[..usize::from(self.len)]).unwrap_or("")
    }
    /// Der wahre Grund, benannt (S-3).
    pub fn grund(&self) -> &'static str {
        self.grund
    }
}

/// Die Antwort auf ein Ereignis.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Aktion {
    /// Weiter so.
    Okay,
    /// Der Akteur hat die Kappe überschritten — er ist ab jetzt gesperrt,
    /// bis `entschaerfen` ihn entlastet.
    Sturm(Sturm),
    /// Alle Akteurplätze belegt: ein neuer Akteur wird **abgewiesen**, weil
    /// unbeobachtetes Schreiben es nicht gibt — fail-closed.
    VerursacherKappe,
    /// Name außerhalb des Nennungsraums (a–z 0–9 . _ -): unnennt ist unbeobachtbar.
    AkteurName,
}

/// Merkt sich einen Akteur: Fenster, Zähler, Taten, Sturmstellung.
#[derive(Clone, Copy)]
struct Akteur {
    besetzt: bool,
    name: [u8; AKTEUR_B],
    len: u8,
    fenster_start: u64,
    zaehler: u32,
    sturm: bool,
    grund: &'static str,
    /// Tarpit-Hemmung in ms (M16-2): wächst bei Köder-Treffern, erlischt nur
    /// durch Verwaltungstat (`entschaerfen`) — nie durch Zeitablauf.
    hemm_ms: u64,
    angelegt: u32,
    umgeschrieben: u32,
    umbenannt: u32,
    geloescht: u32,
}

impl Default for Akteur {
    fn default() -> Self {
        Akteur {
            besetzt: false,
            name: [0; AKTEUR_B],
            len: 0,
            fenster_start: 0,
            zaehler: 0,
            sturm: false,
            grund: "",
            hemm_ms: 0,
            angelegt: 0,
            umgeschrieben: 0,
            umbenannt: 0,
            geloescht: 0,
        }
    }
}

impl Akteur {
    fn heisst(&self, name: &str) -> bool {
        self.besetzt && &self.name[..usize::from(self.len)] == name.as_bytes()
    }
    fn sturm(&self) -> Sturm {
        Sturm {
            name: self.name,
            len: self.len,
            zaehler: self.zaehler,
            fenster_ms: FENSTER_MS,
            angelegt: self.angelegt,
            umgeschrieben: self.umgeschrieben,
            umbenannt: self.umbenannt,
            geloescht: self.geloescht,
            grund: self.grund,
        }
    }
}

/// Nennungsraum wie bei `rossrecovery::Sperren::zeichen_pruefen`: klein,
/// Ziffern, Punkt, Unterstrich, Bindestrich — mehr nicht, damit ein kaputter
/// Name kaputt bleibt und kein Pfad in den Namen geschmuggelt wird.
fn akteur_zeichen(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= AKTEUR_B
        && name.bytes().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-')
        })
}

/// Der Wächter selbst: [`MAX_VERURSACHER`] Akteurplätze, feste Fenster, kein I/O.
#[derive(Default)]
pub struct Waechter {
    aktoren: [Akteur; MAX_VERURSACHER],
}

impl Waechter {
    pub fn neu() -> Self {
        Self::default()
    }

    /// Meldet eine Tat. **Vor** jeder Änderung aufrufen; nur `Aktion::Okay`
    /// bedeutet: schreiben.
    pub fn melde(&mut self, verursacher: &str, art: Aenderung, zeit_ms: u64) -> Aktion {
        if !akteur_zeichen(verursacher) {
            return Aktion::AkteurName;
        }
        let idx = match self.aktoren.iter().position(|a| a.heisst(verursacher)) {
            Some(i) => i,
            None => match self.aktoren.iter().position(|a| !a.besetzt) {
                Some(frei) => {
                    let mut n = [0u8; AKTEUR_B];
                    n[..verursacher.len()].copy_from_slice(verursacher.as_bytes());
                    self.aktoren[frei] = Akteur {
                        besetzt: true,
                        name: n,
                        len: verursacher.len() as u8,
                        fenster_start: zeit_ms,
                        ..Akteur::default()
                    };
                    frei
                }
                None => return Aktion::VerursacherKappe,
            },
        };
        let a = &mut self.aktoren[idx];
        if a.sturm {
            return Aktion::Sturm(a.sturm());
        }
        // Fensterwechsel: ab jetzt neu gezählt. Die Schwelle darf nie
        // überlaufen (saturierend); ein Sprung der Zeit zurück lässt das Fenster
        // stehen — vertauschte Zeiten zählen nicht als Schonung.
        let fenster_ende = a.fenster_start.saturating_add(FENSTER_MS);
        if zeit_ms >= fenster_ende {
            a.fenster_start = zeit_ms;
            a.zaehler = 0;
            a.angelegt = 0;
            a.umgeschrieben = 0;
            a.umbenannt = 0;
            a.geloescht = 0;
        }
        a.zaehler = match a.zaehler.checked_add(1) {
            Some(z) => z,
            None => {
                // Überlauf des Fensterzählers selbst: das ist nicht „noch mal
                // von vorn", das ist Blindheit — und Blindheit meldet.
                a.zaehler = u32::MAX;
                a.sturm = true;
                a.grund = "Zaehlerueberlauf";
                return Aktion::Sturm(a.sturm());
            }
        };
        match art {
            Aenderung::Neu => a.angelegt = a.angelegt.saturating_add(1),
            Aenderung::Umschreiben => a.umgeschrieben = a.umgeschrieben.saturating_add(1),
            Aenderung::Umbenennen => a.umbenannt = a.umbenannt.saturating_add(1),
            Aenderung::Loeschen => a.geloescht = a.geloescht.saturating_add(1),
        }
        if a.zaehler > KAPPE {
            a.sturm = true;
            a.grund = "Aenderungsrate ueber der Kappe";
            return Aktion::Sturm(a.sturm());
        }
        Aktion::Okay
    }

    /// Steht der Akteur unter Sturm (gesperrt, bis entlastet)?
    pub fn steht_gesperrt(&self, verursacher: &str) -> bool {
        self.aktoren
            .iter()
            .any(|a| a.heisst(verursacher) && a.sturm)
    }

    /// Boot-Vorbelegung: ein Name von der Modulsperrliste (§9) bekommt — falls
    /// noch nicht beobachtet — einen Platz **mit** Sturmstellung: wer einmal
    /// gesperrt wurde, schreibt erst nach Verwaltungstat wieder. Namen außerhalb
    /// des Nennungsraums und volle Tafeln werden ignoriert (die Sperre selbst
    /// wirkt weiter — Vorbelegung darf nie eine Absage neu erfinden).
    pub fn sperre_verursacher(&mut self, verursacher: &str) {
        if !akteur_zeichen(verursacher) {
            return;
        }
        if let Some(a) = self.aktoren.iter_mut().find(|a| a.heisst(verursacher)) {
            a.sturm = true;
            a.grund = "Sperre von der Scheibe";
            return;
        }
        if let Some(frei) = self.aktoren.iter().position(|a| !a.besetzt) {
            let mut n = [0u8; AKTEUR_B];
            n[..verursacher.len()].copy_from_slice(verursacher.as_bytes());
            self.aktoren[frei] = Akteur {
                besetzt: true,
                name: n,
                len: verursacher.len() as u8,
                sturm: true,
                grund: "Sperre von der Scheibe",
                ..Akteur::default()
            };
        }
    }

    /// Verwaltungstat: nimmt einen Akteur wieder an — zählt neu, Sturmstellung
    /// weg **und Hemmung weg** (beides Sperren, die nur die Verwaltung hebt).
    /// Ruft der Kernel, wenn die Sperrliste den Namen entlässt.
    pub fn entschaerfen(&mut self, verursacher: &str) -> bool {
        match self.aktoren.iter_mut().find(|a| a.heisst(verursacher)) {
            Some(a) => {
                a.sturm = false;
                a.grund = "";
                a.hemm_ms = 0;
                a.zaehler = 0;
                a.angelegt = 0;
                a.umgeschrieben = 0;
                a.umbenannt = 0;
                a.geloescht = 0;
                true
            }
            None => false,
        }
    }

    /// Stand eines Akteurs für Konsole und Karte: (zähler, angelegt,
    /// umgeschrieben, umbenannt, gelöscht, sturm).
    pub fn stand(&self, verursacher: &str) -> Option<(u32, u32, u32, u32, u32, bool)> {
        self.aktoren
            .iter()
            .find(|a| a.heisst(verursacher))
            .map(|a| {
                (
                    a.zaehler,
                    a.angelegt,
                    a.umgeschrieben,
                    a.umbenannt,
                    a.geloescht,
                    a.sturm,
                )
            })
    }

    // ---- Tarpit (M16-2/S-6) ------------------------------------------------

    /// Meldet das Antreffen eines Lockvogels durch `leser`. Die Hemmung wächst:
    /// erste Treffer `HEMM_GRUND_MS`, jeder weitere verdoppelt, Schluss bei
    /// `HEMM_KAPPE_MS` (`saturating`/`min` — kein Überlauf, keine Überraschung).
    /// Gibt die neue Hemmung in ms zurück; `None` heißt: **nicht zählbar** —
    /// unnennter Leser oder volle Akteurtafel. Der Treffer selbst ist damit
    /// nicht weg: Wer hier `None` hört, meldet den Fund trotzdem (S-3) und
    /// sagt, dass die Hemmung nicht zählen konnte — fail-offen gebremst statt
    /// still. Die Hemmung ist flüchtig wie der Wächter selbst (Boot-Sicht);
    /// der Köder auf der Scheibe bleibt.
    pub fn koeder_treffer(&mut self, leser: &str, zeit_ms: u64) -> Option<u64> {
        if !akteur_zeichen(leser) {
            return None;
        }
        let idx = match self.aktoren.iter().position(|a| a.heisst(leser)) {
            Some(i) => i,
            None => {
                let Some(frei) = self.aktoren.iter().position(|a| !a.besetzt) else {
                    return None; // volle Tafel — der Fund bleibt beim Aufrufer meldefähig
                };
                let mut n = [0u8; AKTEUR_B];
                n[..leser.len()].copy_from_slice(leser.as_bytes());
                self.aktoren[frei] = Akteur {
                    besetzt: true,
                    name: n,
                    len: leser.len() as u8,
                    fenster_start: zeit_ms,
                    ..Akteur::default()
                };
                frei
            }
        };
        let a = &mut self.aktoren[idx];
        a.hemm_ms = if a.hemm_ms == 0 {
            HEMM_GRUND_MS
        } else {
            a.hemm_ms.saturating_mul(2).min(HEMM_KAPPE_MS)
        };
        Some(a.hemm_ms)
    }

    /// Wie lange der Leser beim nächsten Schritt zu bremsen ist (ms, 0 = frei).
    /// Der Kernel setzt die Verzögerung um (`stall`) — der Wächter selbst
    /// kennt keine Uhr zum Warten, nur das Wort davon.
    pub fn hemmzeit(&self, leser: &str) -> u64 {
        self.aktoren
            .iter()
            .find(|a| a.heisst(leser))
            .map_or(0, |a| a.hemm_ms)
    }
}
