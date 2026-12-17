//! String-Schluessel und Sprachkataloge (§21.1): kein harter Text im Code.
//!
//! Regeln, die dieses Modul durchsetzt:
//! - **Schluessel sind englisch, kanonisch, punktiert** (`settings.gpu.title`):
//!   nur `a-z`, `0-9`, `_` und `.`; Segmente nicht leer; Laenge gedeckelt.
//!   Umzieht eine Funktion ihren Namen, bricht keine Uebersetzung — weil die
//!   Schluessel stabil sind und nur die Werte uebersetzt werden.
//! - **Werte sind Rohtext** (UTF-8) und liegen in Katalogen pro Sprache.
//! - **Sprache pro Nutzer**, nicht pro System: ein `Katalog`-Paar aus
//!   Nutzer-Sprache + Fallback (kanonisch `en`) loest jeden Schluessel oder
//!   antwortet `Fehlend` — nie still englischen Key-Text als Anzeige.
//! - **Pluralregeln pro Sprache** (CLDR-artig,Minimum): englisch/deutsch
//!   kennen `one`/`other`; unbekannte Sprachen nehmen uniform `other`.
//!   Katalogeindraege fuehren die Form als Suffix (`...one`/`...other`).

use alloc::string::String;
use alloc::vec::Vec;

/// Maximallaenge eines Schluessels (Baumknoten-IDs leben mit ihm).
pub const SCHLUESSEL_MAX: usize = 128;
/// Sprachkuerzel: ISO-639-alpha2 + optional Region (`de`, `de-AT`, `en-US`).
pub const SPRACHE_MAX: usize = 8;

/// Warum ein Schluessel oder Sprachkuerzel ungueltig ist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaFehler {
    /// Leerer Schluessel.
    Leer,
    /// Groesser als `SCHLUESSEL_MAX`.
    ZuLang,
    /// Zeichen ausserhalb `a-z0-9_.`.
    Zeichen(char),
    /// Leeres Segment (Fuehrungs-/Doppelpunkt).
    Segment,
    /// Sprachkuerzel-Arsch (leer, zu lang, falsche Zeichen).
    Sprache,
}

/// Prueft einen Schluessel streng nach §21.1.
pub fn schluessel_pruefbar(s: &str) -> Result<(), SchemaFehler> {
    if s.is_empty() {
        return Err(SchemaFehler::Leer);
    }
    if s.len() > SCHLUESSEL_MAX {
        return Err(SchemaFehler::ZuLang);
    }
    // `split('.')` liefert bei fuehrendem/abschliessendem Punkt leere
    // Segmente — die sind verboten, genau wie Doppelpunkte.
    for teil in s.split('.') {
        if teil.is_empty() {
            return Err(SchemaFehler::Segment);
        }
        for c in teil.chars() {
            if !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
                return Err(SchemaFehler::Zeichen(c));
            }
        }
    }
    Ok(())
}

/// Prueft ein Sprachkuerzel: `aa` oder `aa-BB` (Silben: 2 Kleinbuchstaben,
/// Region 2 Grossbuchstaben) — mehr Sprachen folgen als Community-Pfade,
/// das Schema traegt sie.
pub fn sprache_pruefbar(s: &str) -> Result<(), SchemaFehler> {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > SPRACHE_MAX {
        return Err(SchemaFehler::Sprache);
    }
    if bytes.len() == 2 {
        if bytes.iter().all(|b| b.is_ascii_lowercase()) {
            return Ok(());
        }
        return Err(SchemaFehler::Sprache);
    }
    if bytes.len() == 5
        && bytes[2] == b'-'
        && bytes[..2].iter().all(|b| b.is_ascii_lowercase())
        && bytes[3..].iter().all(|b| b.is_ascii_uppercase())
    {
        return Ok(());
    }
    Err(SchemaFehler::Sprache)
}

/// Pluralform (CLDR-Minimum): Index in den Katalog-Fortsatz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Eins,
    Andere,
}

/// Welche Pluralform die Sprache fuer `n` Dinge verlangt. Deutsch und
/// Englisch kennen nur `one`/`other`; alles andere faellt auf `other` —
/// falsche Form statt falscher Sprache, und eine spaetter eintretende
/// Sprache mit echten Regeln aendert nur diese eine Funktion.
pub fn plural(sprache: &str, n: u64) -> Form {
    match sprache {
        "en" | "de" if n == 1 => Form::Eins,
        _ => Form::Andere,
    }
}

/// Ein Katalog: Sprache + Paare (Schluessel, Wert). Werte sind Rohtext;
/// Schluessel werden beim Bau geprueft — ein Katalog mit Schema-Muell
/// entsteht nicht.
#[derive(Debug, Clone)]
pub struct Katalog {
    sprache: String,
    eintraege: Vec<(String, String)>,
}

/// Was `text` antworten kann.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Text<'a> {
    /// Aufgeloester Rohtext (ausgeliehene Katalogwert-Borrow waere schoener,
    /// aber die Aufloesung ueber zwei Kataloge haelt an String fest).
    Gefunden(&'a str),
    /// In keiner Sprache gefunden — der Aufrufer entscheidet, was er zeigt
    /// (niemals still den Schluessel als Text verkaufen).
    Fehlend,
}

impl Katalog {
    /// Baut einen Katalog; der erste Schema-Verstoers ist der Fehler, ein
    /// halbfertiger Katalog bleibt nicht zurueck. Doppelte Schluessel:
    /// der letzte Eintrag zaehlt (Ueberschreiben ist erlaubt und dokumentiert).
    pub fn neu(sprache: &str, eintraege: &[(&str, &str)]) -> Result<Katalog, SchemaFehler> {
        sprache_pruefbar(sprache)?;
        let mut vec = Vec::with_capacity(eintraege.len());
        for (k, v) in eintraege {
            schluessel_pruefbar(k)?;
            // Der Wert darf leer sein (bewusste leere Uebersetzung), aber
            // der Schluessel muss einer sein.
            vec.push((String::from(*k), String::from(*v)));
        }
        Ok(Katalog {
            sprache: String::from(sprache),
            eintraege: vec,
        })
    }

    pub fn sprache(&self) -> &str {
        &self.sprache
    }

    pub fn anzahl(&self) -> usize {
        self.eintraege.len()
    }

    /// Direkter Fund in diesem Katalog.
    pub fn such(&self, schluessel: &str) -> Option<&str> {
        self.eintraege
            .iter()
            .rev() // letzter Eintrag gewinnt
            .find(|(k, _)| k == schluessel)
            .map(|(_, v)| v.as_str())
    }
}

/// Die Aufloesung fuer einen Nutzer: erst seine Sprache, dann Fallback
/// (der Katalog des Systems, kanonisch `en`). Beide Richtungen der Sprache
/// sind beim Bau geprueft.
#[derive(Debug, Clone)]
pub struct Aufloesung {
    nutzer: Katalog,
    fallback: Katalog,
}

impl Aufloesung {
    /// Nutzer-Sprache zuerst, Grundsprache (kanonisch `en`) als Netz;
    /// beide Kataloge sind beim Bau geprueft.
    pub fn neu(nutzer: Katalog, fallback: Katalog) -> Aufloesung {
        Aufloesung { nutzer, fallback }
    }

    /// Loest den Schluessel auf: Nutzer-Sprache zuerst, dann Fallback.
    /// `Plural` haelt die Zahl fuer die Formsuche (`k` + `.` + form).
    pub fn text(&self, schluessel: &str) -> Text<'_> {
        schluessel_pruefbar(schluessel)
            .ok()
            .and_then(|()| {
                self.nutzer
                    .such(schluessel)
                    .or_else(|| self.fallback.such(schluessel))
            })
            .map(Text::Gefunden)
            .unwrap_or(Text::Fehlend)
    }

    /// Wie `text`, aber mit Pluralform: sucht erst `schluessel.form`
    /// (`datei.stueck.one`), dann den nackten Schluessel (eine Form fuer
    // alle Sprachen, etwa Zahlenkolophonen).
    pub fn text_plural(&self, schluessel: &str, n: u64) -> Text<'_> {
        let form = plural(self.nutzer.sprache(), n);
        let kennung = match form {
            Form::Eins => concat_schluessel(schluessel, "one"),
            Form::Andere => concat_schluessel(schluessel, "other"),
        };
        match self.text(&kennung) {
            Text::Gefunden(t) => Text::Gefunden(t),
            Text::Fehlend => self.text(schluessel),
        }
    }

    /// Anzahl beider Kataloge (fuer Einstellungen-Diagnose: Deckung).
    pub fn deckung(&self) -> (usize, usize) {
        (self.nutzer.anzahl(), self.fallback.anzahl())
    }
}

/// `a.b` + `c` -> `a.b.c`; scheitert an Schema-Grenzen (Laenge).
fn concat_schluessel(basis: &str, endung: &str) -> String {
    let mut s = String::with_capacity(basis.len() + 1 + endung.len());
    s.push_str(basis);
    s.push('.');
    s.push_str(endung);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schluessel_schema_ist_streng() {
        assert_eq!(schluessel_pruefbar("settings.gpu.title"), Ok(()));
        assert_eq!(schluessel_pruefbar("modul_2.eintrag_x"), Ok(()));
        assert_eq!(schluessel_pruefbar(""), Err(SchemaFehler::Leer));
        assert_eq!(schluessel_pruefbar(".a"), Err(SchemaFehler::Segment));
        assert_eq!(schluessel_pruefbar("a."), Err(SchemaFehler::Segment));
        assert_eq!(schluessel_pruefbar("a..b"), Err(SchemaFehler::Segment));
        assert_eq!(
            schluessel_pruefbar("Gross"),
            Err(SchemaFehler::Zeichen('G'))
        );
        assert_eq!(
            schluessel_pruefbar("mit leer"),
            Err(SchemaFehler::Zeichen(' '))
        );
        assert_eq!(
            schluessel_pruefbar("umlüt"),
            Err(SchemaFehler::Zeichen('ü'))
        );
        assert_eq!(
            schluessel_pruefbar(&"a".repeat(129)),
            Err(SchemaFehler::ZuLang)
        );
    }

    #[test]
    fn sprachkuerzel_schema() {
        assert_eq!(sprache_pruefbar("de"), Ok(()));
        assert_eq!(sprache_pruefbar("en-US"), Ok(()));
        assert_eq!(sprache_pruefbar("DE"), Err(SchemaFehler::Sprache));
        assert_eq!(sprache_pruefbar("d"), Err(SchemaFehler::Sprache));
        assert_eq!(sprache_pruefbar("de_AT"), Err(SchemaFehler::Sprache));
        assert_eq!(sprache_pruefbar(""), Err(SchemaFehler::Sprache));
        assert_eq!(sprache_pruefbar("deutsch"), Err(SchemaFehler::Sprache));
    }

    #[test]
    fn plural_de_und_en_nur_eins_andere() {
        assert_eq!(plural("en", 1), Form::Eins);
        assert_eq!(plural("en", 0), Form::Andere);
        assert_eq!(plural("de", 1), Form::Eins);
        assert_eq!(plural("de", 2), Form::Andere);
        // Unbekannte Sprache: uniform other — nie eine erfundene Regel.
        assert_eq!(plural("ja", 1), Form::Andere);
    }

    fn katalog(spr: &str) -> Katalog {
        Katalog::neu(
            spr,
            &[
                ("app.title", "Ross"),
                (
                    "datei.stueck.one",
                    if spr == "de" { "1 Stueck" } else { "1 item" },
                ),
                (
                    "datei.stueck.other",
                    if spr == "de" { "n Stuecke" } else { "n items" },
                ),
                (
                    "nur.de",
                    if spr == "de" {
                        "nur auf Deutsch"
                    } else {
                        "NUR_DE_FEHLT"
                    },
                ),
            ],
        )
        .unwrap()
    }

    #[test]
    fn katalog_bau_prueft_jeden_schluessel() {
        // Ein einziger Schema-Muell verweigert den ganzen Katalog.
        assert_eq!(
            Katalog::neu("de", &[("ok.key", "x"), ("Boes", "y")]).err(),
            Some(SchemaFehler::Zeichen('B'))
        );
        assert_eq!(
            Katalog::neu("!", &[("a", "b")]).err(),
            Some(SchemaFehler::Sprache)
        );
    }

    #[test]
    fn aufloesung_nutzer_zuerst_dann_fallback() {
        let loesung = Aufloesung::neu(katalog("de"), katalog("en"));
        assert_eq!(loesung.text("app.title"), Text::Gefunden("Ross"));
        // In de steht "NUR_DE_FEHLT" nicht — der deutsche Katalog fuehrt den
        // Wert nur auf Englisch vor; echter Fallback:
        assert_eq!(loesung.text("nur.de"), Text::Gefunden("nur auf Deutsch"));
        // Fehlender Schluessel in beiden: benannt, nicht rategeraten.
        assert_eq!(loesung.text("gibt.es.nicht"), Text::Fehlend);
        // Schema-Muell als Suchkey ist fehlend, nicht Panik.
        assert_eq!(loesung.text("Gibt.Es.Nicht"), Text::Fehlend);
    }

    #[test]
    fn plural_suche_mit_nacktem_fallback() {
        let loesung = Aufloesung::neu(katalog("de"), katalog("en"));
        assert_eq!(
            loesung.text_plural("datei.stueck", 1),
            Text::Gefunden("1 Stueck")
        );
        assert_eq!(
            loesung.text_plural("datei.stueck", 3),
            Text::Gefunden("n Stuecke")
        );
        // Japanisch (Form other) trifft "datei.stueck.other":
        let ja = Aufloesung::neu(
            Katalog::neu("ja", &[("datei.stueck.other", "n ko")]).unwrap(),
            katalog("en"),
        );
        assert_eq!(ja.text_plural("datei.stueck", 1), Text::Gefunden("n ko"));
        // Katalog ohne Formen: nackter Schluessel traegt.
        let bloedel = Aufloesung::neu(
            Katalog::neu("de", &[("einfach", "einfach")]).unwrap(),
            katalog("en"),
        );
        assert_eq!(bloedel.text_plural("einfach", 5), Text::Gefunden("einfach"));
    }

    #[test]
    fn letzter_eintrag_gewinnt() {
        let k = Katalog::neu("de", &[("doppelt", "erstes"), ("doppelt", "letztes")]).unwrap();
        assert_eq!(k.such("doppelt"), Some("letztes"));
        assert_eq!(k.anzahl(), 2);
    }
}
