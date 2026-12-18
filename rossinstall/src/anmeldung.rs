//! Die Anschlagtafel (M3-7c): Login-Maschine fuer Konsole und Desktop.
//!
//! Ein reiner Zustandsautomat auf Zeichen — der Kernel schiebt Tasten
//! hinein und bekommt Ereignisse zurueck; gemalt wird draussen. Warum
//! so: Konsole (Text) und Desktop (Karte) benutzen dieselbe Maschine,
//! damit sich beide Ziele identisch verhalten (§18) und die Pruefung
//! selbst auf dem Host testbar bleibt.
//!
//! Die Maschine kennt nur das Kontentop, nie ein Klartextarchiv: das
//! Passwortfeld wird bei Erfolg und bei Aufgabe mit Nullen ueberdeckt,
//! die Ausgabe (`Debug`) zeigt nur Felder, Laengen und Zaehler.

use alloc::string::String;
use alloc::vec::Vec;
use rossmod::identity::Role;

use crate::nutzer::Kontentop;

/// Groesser als jeder gueltige Name — Eingabe bleibt moeglich, die
/// Pruefung beim Absenden lehnt ab (sonst verschluckt die Kappe Tastre).
pub const NUTZER_KAPPE: usize = 32;
/// Laengstes Passwort, das die Maschine annimmt (§10: 8..=64 im Flow;
/// am Login gilt nur die obere Kante — Alt-Konten sollen nicht ausgesperrt
/// werden, wenn die Regel spaeter haertet).
pub const PW_KAPPE: usize = 64;
/// Nach so vielen Fehlschlaegen ist der Anlauf für diese Boot-Runde
/// verriegelt — ein Anschlagtafel-Sturmlauf endet am Zaehler, nicht am Glueck.
pub const MAX_VERSUCHE: u8 = 5;

/// Welches Feld gerade geschrieben wird.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Feld {
    Nutzer,
    Kennwort,
}

/// Warum eine Eingabe gerade nicht durchgeht — die Oberflaeche malt den
/// Text, die Maschine entscheidet ihn.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Grund {
    /// Nutzerfeld leer.
    KeinNutzer,
    /// Name erfuellt die Kontop-Regeln nicht.
    NameUngueltig,
    /// Kein Konto traf — Passwort oder Name daneben.
    KennwortFalsch,
    /// Verriegelt nach `MAX_VERSUCHE` Fehlschlaegen.
    Gesperrt,
}

/// Was eine Taste ausloeste.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Ereignis {
    /// Nur getippt oder rueckgenommen — weiter warten.
    Nichts,
    /// Nutzer angenommen, jetzt das Kennwort.
    Weiter,
    /// Angemeldet: Name und Rolle aus dem Kontentop.
    Angekommen(String, Role),
    /// Abweisung mit Grund.
    Abgewiesen(Grund),
    /// Escape: Feld zurueckgesetzt (Nutzer bleibt), nie ein Erfolg.
    Abbruch,
}

/// Die Anschlagtafel.
pub struct Anmeldung<'a> {
    top: &'a Kontentop,
    feld: Feld,
    nutzer: Vec<u8>,
    pw: Vec<u8>,
    versuche: u8,
    gesperrt: bool,
}

impl core::fmt::Debug for Anmeldung<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Anmeldung")
            .field("feld", &self.feld)
            .field("nutzer", &self.nutzer_anzahl())
            .field("pw", &self.pw.len())
            .field("versuche", &self.versuche)
            .field("gesperrt", &self.gesperrt)
            .finish()
    }
}

impl<'a> Anmeldung<'a> {
    pub fn neu(top: &'a Kontentop) -> Anmeldung<'a> {
        Anmeldung {
            top,
            feld: Feld::Nutzer,
            nutzer: Vec::new(),
            pw: Vec::new(),
            versuche: 0,
            gesperrt: false,
        }
    }

    pub fn feld(&self) -> Feld {
        self.feld
    }

    pub fn ist_gesperrt(&self) -> bool {
        self.gesperrt
    }

    pub fn versuche(&self) -> u8 {
        self.versuche
    }

    /// Der Name des offenen Feldes — die Konsole nennt ihn im Echo, die
    /// Karte in ihrer Statuszeile; beide zeigen denselben Text.
    pub fn feld_name(&self) -> &'static str {
        match self.feld {
            Feld::Nutzer => "Nutzerfeld",
            Feld::Kennwort => "Kennwortfeld",
        }
    }

    /// Zeichenzahl im Nutzerfeld — die Karte malt genau so viele Zeichen.
    pub fn nutzer_anzahl(&self) -> usize {
        self.nutzer.len()
    }

    /// Der getippte Name als Text — fuer die Karte. Das Feld nimmt nur
    /// ASCII-Namenszeichen an, die Umwandlung gelingt stets.
    pub fn nutzer_eingabe(&self) -> &str {
        core::str::from_utf8(&self.nutzer).unwrap_or("")
    }

    /// Punkte fuer das Kennwortfeld: nur die Zahl, nie der Inhalt.
    pub fn kennwort_anzahl(&self) -> usize {
        self.pw.len()
    }

    /// Eine Taste vom Tastaturtreiber. Escape = Abbruch, Enter = Feld
    /// absenden; Steuerzeichen ausser Ruecktaste/Enter/Escape tippen nicht.
    /// Strg+C erkennt der Kernel am Scan-Code und ruft `verriegeln`.
    pub fn gabe(&mut self, c: char) -> Ereignis {
        if self.gesperrt {
            return Ereignis::Abgewiesen(Grund::Gesperrt);
        }
        match c {
            '\u{8}' | '\u{7f}' => self.rueck(),
            '\n' | '\r' => self.absenden(),
            '\u{1b}' => self.abbruch(),
            // Steuerzeichen (Tab, Null, Escape-Steuerketten) tippen nicht.
            x if (x as u32) < ' ' as u32 => Ereignis::Nichts,
            x => self.tippe(x),
        }
    }

    fn tippe(&mut self, c: char) -> Ereignis {
        let kappe = match self.feld {
            Feld::Nutzer => NUTZER_KAPPE,
            Feld::Kennwort => PW_KAPPE,
        };
        let feld = match self.feld {
            Feld::Nutzer => &mut self.nutzer,
            Feld::Kennwort => &mut self.pw,
        };
        if feld.len() >= kappe {
            return Ereignis::Nichts;
        }
        // Das Nutzerfeld nimmt nur das Zeichenset der Kontonamen an
        // (a-z 0-9 _ -) — die Karte zeigt damit nie etwas, das die
        // Pruefung sicher verwirft.
        if self.feld == Feld::Nutzer && !name_zeichen(c) {
            return Ereignis::Nichts;
        }
        feld.push(c as u8);
        Ereignis::Nichts
    }

    fn rueck(&mut self) -> Ereignis {
        match self.feld {
            Feld::Nutzer => {
                self.nutzer.pop();
            }
            Feld::Kennwort => {
                self.pw.pop();
            }
        }
        Ereignis::Nichts
    }

    fn absenden(&mut self) -> Ereignis {
        match self.feld {
            Feld::Nutzer => {
                if self.nutzer.is_empty() {
                    return Ereignis::Abgewiesen(Grund::KeinNutzer);
                }
                // Kern-Regel: gueltige Name-Laenge; das Zeichenset stellte
                // schon beim Tippen sicher, nur die Laenge prueft hier.
                if self.nutzer.len() > crate::nutzer::NAME_B {
                    return Ereignis::Abgewiesen(Grund::NameUngueltig);
                }
                self.feld = Feld::Kennwort;
                Ereignis::Weiter
            }
            Feld::Kennwort => self.pruefen(),
        }
    }

    fn pruefen(&mut self) -> Ereignis {
        let treffer = self.top.pruefe(&self.pw);
        loesche(&mut self.pw);
        match treffer {
            Some((_, rolle)) => {
                let name = String::from_utf8(self.nutzer.clone()).unwrap_or_default();
                Ereignis::Angekommen(name, rolle)
            }
            None => {
                self.versuche += 1;
                if self.versuche >= MAX_VERSUCHE {
                    self.gesperrt = true;
                    return Ereignis::Abgewiesen(Grund::Gesperrt);
                }
                Ereignis::Abgewiesen(Grund::KennwortFalsch)
            }
        }
    }

    /// Escape: Kennwortfeld weg, Nutzerfeld bleibt — ein Vertippen im
    /// Passwort ist kein Grund, den Namen erneut zu tippen.
    fn abbruch(&mut self) -> Ereignis {
        loesche(&mut self.pw);
        if self.feld == Feld::Kennwort {
            self.feld = Feld::Nutzer;
        }
        Ereignis::Abbruch
    }

    /// Willentliche Abschaltung der Anschlagtafel (Kernel: Budget abgelaufen,
    /// Strg+C): verriegelt bis zum Naechstart.
    pub fn verriegeln(&mut self) {
        loesche(&mut self.pw);
        self.gesperrt = true;
    }
}

fn name_zeichen(c: char) -> bool {
    let b = c as u32;
    if b > 0x7f {
        return false;
    }
    let b = b as u8;
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'
}

/// Passwort-Reste mit Nullen ueberdecken, dann Kappe auf Null.
fn loesche(pw: &mut Vec<u8>) {
    for b in pw.iter_mut() {
        *b = 0;
    }
    pw.clear();
}
