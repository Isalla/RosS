//! JSON als Leser und Schreiber (M4-8): der kleinste Vorrat, den der
//! OpenAI-Endpunkt braucht — strikt im Lesen, ehrlich im Schreiben.
//! Kein Panic auf fremden Bytes: jeder Widerspruch nennt sich mit der
//! Stelle, an der der Leser stand.
//!
//! Ross liest die volle Grammatik (RFC 8259) bis auf zwei benannte
//! Grenzen: U+0000 als nacktes Zeichen und einsame Surrogate (ein
//! `\uD800` ohne sein Paar) sind Ablehnungen, keine Ersetzungen.
//! Zahlen landen als `f64` — der Endpunkt braucht sie nur als Zahl;
//! geschrieben wird nur, was Ross selbstfasst (Texte, Integer).

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Nie tiefer geschachtelt als dieses — Rekursion bleibt flach.
const TIEFE_KAPPE: usize = 64;
/// Ein Dokument ueber dieser Laenge wird nicht gelesen.
const STOFF_KAPPE: usize = 1024 * 1024;

/// Ein gelesener Wert.
#[derive(PartialEq, Debug, Clone)]
pub enum Wert {
    Null,
    Bool(bool),
    Zahl(f64),
    Text(String),
    Liste(Vec<Wert>),
    /// Objekt — SchluesselSortierung durch BTreeMap; doppelte
    /// Schluessel: der letzte gewinnt (RFC-8259-Sitte der Praxis).
    Feld(BTreeMap<String, Wert>),
}

impl Wert {
    /// Textblick, sonst None.
    pub fn text(&self) -> Option<&str> {
        match self {
            Wert::Text(t) => Some(t),
            _ => None,
        }
    }

    /// Objektblick, sonst None.
    pub fn feld(&self) -> Option<&BTreeMap<String, Wert>> {
        match self {
            Wert::Feld(m) => Some(m),
            _ => None,
        }
    }

    /// Listenblick, sonst None.
    pub fn liste(&self) -> Option<&[Wert]> {
        match self {
            Wert::Liste(l) => Some(l),
            _ => None,
        }
    }
}

/// Ein Wert (und nur einer) aus Bytes lesen.
pub fn lese(stoff: &[u8]) -> Result<Wert, String> {
    if stoff.len() > STOFF_KAPPE {
        return Err(format!("das Dokument ueberschreitet {STOFF_KAPPE} Bytes."));
    }
    let mut leser = Leser {
        b: stoff,
        i: 0,
        tiefe: 0,
    };
    leser.weissraum();
    let wert = leser.wert()?;
    leser.weissraum();
    if leser.i != leser.b.len() {
        return Err(leser.meldung("Muell hinter dem Wert"));
    }
    Ok(wert)
}

/// Einen Text als JSON-Zeichenkette schreiben (mit Anfuehrungszeichen).
/// Ross schreibt UTF-8 ausser den Pflichtfluchten: `"` und `\`
/// rueckwaertssraeggestrichen, die Kontrollzeichen unter 0x20 als
/// `\u00XX` (mit den gangigen Kuerzeln fuer `\n`, `\r`, `\t`).
pub fn text_escaped(t: &str) -> String {
    let mut out = String::with_capacity(t.len() + 2);
    out.push('"');
    for c in t.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// ------------------------------------------------------------------ Leser

struct Leser<'a> {
    b: &'a [u8],
    i: usize,
    tiefe: usize,
}

impl<'a> Leser<'a> {
    fn meldung(&self, was: &str) -> String {
        format!("JSON bei Byte {}: {}", self.i, was)
    }

    fn weissraum(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn schau(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn wert(&mut self) -> Result<Wert, String> {
        let Some(c) = self.schau() else {
            return Err(self.meldung("das Dokument bricht ab"));
        };
        match c {
            b'{' => self.objekt(),
            b'[' => self.liste(),
            b'"' => Ok(Wert::Text(self.string()?)),
            b't' => self.wort("true", Wert::Bool(true)),
            b'f' => self.wort("false", Wert::Bool(false)),
            b'n' => self.wort("null", Wert::Null),
            b'-' | b'0'..=b'9' => self.zahl(),
            _ => Err(self.meldung("kein Anfang eines Werts")),
        }
    }

    fn wort(&mut self, w: &str, wert: Wert) -> Result<Wert, String> {
        if self.b[self.i..].starts_with(w.as_bytes()) {
            self.i += w.len();
            Ok(wert)
        } else {
            Err(self.meldung("ein Wortstuempel passt nicht"))
        }
    }

    fn zahl(&mut self) -> Result<Wert, String> {
        let anfang = self.i;
        if self.schau() == Some(b'-') {
            self.i += 1;
        }
        // Fuehrende Null mit Folgeziffer ist kein JSON (RFC 8259).
        if self.schau() == Some(b'0') && matches!(self.b.get(self.i + 1), Some(b'0'..=b'9')) {
            return Err(self.meldung("eine fuehrende Null mausert sich nicht zur Zahl"));
        }
        let ziffern = self.ziffern();
        if ziffern == 0 {
            return Err(self.meldung("eine Zahl braucht Ziffern"));
        }
        if self.schau() == Some(b'.') {
            self.i += 1;
            if self.ziffern() == 0 {
                return Err(self.meldung("nach dem Punkt fehlen Ziffern"));
            }
        }
        if matches!(self.schau(), Some(b'e') | Some(b'E')) {
            self.i += 1;
            if matches!(self.schau(), Some(b'+') | Some(b'-')) {
                self.i += 1;
            }
            if self.ziffern() == 0 {
                return Err(self.meldung("am Exponenten fehlen Ziffern"));
            }
        }
        let text = core::str::from_utf8(&self.b[anfang..self.i])
            .map_err(|_| self.meldung("die Zahl ist kein lesbarer Text"))?;
        let wert = text
            .parse::<f64>()
            .map_err(|_| self.meldung("die Zahl ist ausser Reich"))?;
        // Rust rechnet uebergrosse Exponenten still in unendliche Weiten
        // (1e999 -> inf) — wo Ross doch partout nichts raten will, ist
        // ausser Reich hier benannt, nicht durchgewinkt (Gate-Fund F8).
        if !wert.is_finite() {
            return Err(self.meldung("die Zahl ist ausser Reich"));
        }
        Ok(Wert::Zahl(wert))
    }

    fn ziffern(&mut self) -> usize {
        let anfang = self.i;
        while matches!(self.schau(), Some(b'0'..=b'9')) {
            self.i += 1;
        }
        self.i - anfang
    }

    /// Eine Zeichenkette lesen — inklusive der Fluchten, aber ohne
    /// einsame Surrogate: ein hohes `\uD800..DBFF` verlangt sein
    /// tiefes Paar unmittelbar dahinter.
    fn string(&mut self) -> Result<String, String> {
        if self.schau() != Some(b'"') {
            return Err(self.meldung("eine Zeichenkette beginnt mit einem Anfuehrungszeichen"));
        }
        self.i += 1;
        let mut out = String::new();
        loop {
            let Some(c) = self.schau() else {
                return Err(self.meldung("die Zeichenkette endet nie"));
            };
            self.i += 1;
            match c {
                b'"' => return Ok(out),
                b'\\' => {
                    let Some(e) = self.schau() else {
                        return Err(self.meldung("die Flucht bricht ab"));
                    };
                    self.i += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hoch = self.hex4()?;
                            if (0xD800..0xDC00).contains(&hoch) {
                                // Hohes Surrogatein braucht seinen tiefen
                                // Gegenpart — sonst ist es ein halber Punkt.
                                if self.schau() == Some(b'\\')
                                    && self.b[self.i..].starts_with(b"\\u")
                                {
                                    self.i += 2;
                                    let tief = self.hex4()?;
                                    if !(0xDC00..0xE000).contains(&tief) {
                                        return Err(
                                            self.meldung("kein tiefes Surrogate nach dem hohen")
                                        );
                                    }
                                    let punkt =
                                        0x1_0000 + ((hoch - 0xD800) << 10) + (tief - 0xDC00);
                                    let c = char::from_u32(punkt)
                                        .ok_or_else(|| self.meldung("kein Punkt im Universum"))?;
                                    out.push(c);
                                } else {
                                    return Err(self.meldung("ein hohes Surrogate steht einsam da"));
                                }
                            } else if (0xDC00..0xE000).contains(&hoch) {
                                return Err(self.meldung("ein tiefes Surrogate steht einsam da"));
                            } else if hoch == 0 {
                                return Err(self.meldung("Nullenzeichen verweigert Ross im Text"));
                            } else {
                                let c = char::from_u32(hoch)
                                    .ok_or_else(|| self.meldung("kein Punkt im Universum"))?;
                                out.push(c);
                            }
                        }
                        _ => return Err(self.meldung("diese Flucht kennt Ross nicht")),
                    }
                }
                0x00 => return Err(self.meldung("Nullenzeichen im Text ist kein JSON")),
                c if c < 0x20 => {
                    return Err(self.meldung("ein nacktes Kontrollzeichen ist kein JSON"))
                }
                _ => {
                    // UTF-8-Rohtext: vom ersten Byte fuehrt core weiter;
                    // ungueltige Folgen nennt sich der Nachleser.
                    self.i -= 1;
                    let anfang = self.i;
                    let laenge = utf8_breite(c);
                    if anfang + laenge > self.b.len()
                        || core::str::from_utf8(&self.b[anfang..anfang + laenge]).is_err()
                    {
                        self.i = anfang + 1;
                        return Err(self.meldung("kein gueltiges UTF-8 im Text"));
                    }
                    let s = core::str::from_utf8(&self.b[anfang..anfang + laenge])
                        .map_err(|_| self.meldung("kein gueltiges UTF-8 im Text"))?;
                    out.push_str(s);
                    self.i = anfang + laenge;
                }
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        if self.i + 4 > self.b.len() {
            return Err(self.meldung("vier Hexziffern werden knapp"));
        }
        let mut wert = 0u32;
        for k in 0..4 {
            let z = self.b[self.i + k];
            let wert_ziffer = match z {
                b'0'..=b'9' => u32::from(z - b'0'),
                b'a'..=b'f' => u32::from(z - b'a') + 10,
                b'A'..=b'F' => u32::from(z - b'A') + 10,
                _ => return Err(self.meldung("keine Hexziffer")),
            };
            wert = wert * 16 + wert_ziffer;
        }
        self.i += 4;
        Ok(wert)
    }

    fn objekt(&mut self) -> Result<Wert, String> {
        if self.tiefe >= TIEFE_KAPPE {
            return Err(self.meldung("tiefer als 64 Schachteln"));
        }
        self.i += 1;
        self.tiefe += 1;
        let mut karte = BTreeMap::new();
        self.weissraum();
        if self.schau() == Some(b'}') {
            self.i += 1;
            self.tiefe -= 1;
            return Ok(Wert::Feld(karte));
        }
        loop {
            self.weissraum();
            let schluessel = self.string()?;
            self.weissraum();
            if self.schau() != Some(b':') {
                self.tiefe -= 1;
                return Err(self.meldung("nach dem Schluessel fehlt der Doppelpunkt"));
            }
            self.i += 1;
            self.weissraum();
            let wert = self.wert()?;
            karte.insert(schluessel, wert);
            self.weissraum();
            match self.schau() {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    self.tiefe -= 1;
                    return Ok(Wert::Feld(karte));
                }
                _ => {
                    self.tiefe -= 1;
                    return Err(self.meldung("im Objekt folgt weder Komma noch Ende"));
                }
            }
        }
    }

    fn liste(&mut self) -> Result<Wert, String> {
        if self.tiefe >= TIEFE_KAPPE {
            return Err(self.meldung("tiefer als 64 Schachteln"));
        }
        self.i += 1;
        self.tiefe += 1;
        let mut glieder = Vec::new();
        self.weissraum();
        if self.schau() == Some(b']') {
            self.i += 1;
            self.tiefe -= 1;
            return Ok(Wert::Liste(glieder));
        }
        loop {
            self.weissraum();
            glieder.push(self.wert()?);
            self.weissraum();
            match self.schau() {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    self.tiefe -= 1;
                    return Ok(Wert::Liste(glieder));
                }
                _ => {
                    self.tiefe -= 1;
                    return Err(self.meldung("in der Liste folgt weder Komma noch Ende"));
                }
            }
        }
    }
}

/// Die Breite eines UTF-8-Anfangszeichens (1..4); Fuehrungsbytes sind 1.
fn utf8_breite(c: u8) -> usize {
    if c < 0x80 {
        1
    } else if c >> 5 == 0b110 {
        2
    } else if c >> 4 == 0b1110 {
        3
    } else if c >> 3 == 0b11110 {
        4
    } else {
        1
    }
}
