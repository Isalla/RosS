//! Der Wolke-Ordner (M6-4): ein **HTTP-Ordnermount** im Explorer
//! (§6, docs/22). Der Wirts-Server liefert eine Liste — Zeile je Datei,
//! Name, Leerlauf, Größe in Bytes. Der Leser härtet jede Zeile: Namen
//! ohne Pfadtrenner, ohne führenden Punkt, nur druckbares ASCII, mit
//! Kappen für Liste, Einträge, Namen und Größe. Ein Widerspruch ist ein
//! benannter [`WolkenFehler`] — gemountet wird nur, was ganz liest.
//!
//! Die Wolke ist **nur lesbar** (besetzbar wie die Read-only-Wurzel):
//! der Mount zeigt, was der Server nennt; zurückschreiben kennt Ross
//! nicht. Der Knotenpfad ist `/Wolke`, die Kinder `/Wolke/<name>` —
//! Pfade werden nirgends zerteilt und neu zusammengesetzt verglichen,
//! dieselbe Sitte wie im [`Entdecker`](crate::Entdecker).

use alloc::string::String;
use alloc::vec::Vec;

/// Der Wurzelknoten des Mounts.
pub const WOLKE_KNOTEN: &str = "/Wolke";
/// Nie mehr Bytes Liste als dieses (64 KiB).
pub const LISTE_KAPPE: usize = 64 * 1024;
/// Nie mehr Einträge als dieses.
pub const EINTRAG_KAPPE: usize = 64;
/// Kein Dateiname über diese Länge.
pub const NAME_KAPPE: usize = 64;
/// Keine Datei über diese Größe (4 MiB — das Mount zeigt, es schleppt nicht).
pub const GROESSE_KAPPE: usize = 4 * 1024 * 1024;

/// Ein genannter Dateieintrag der Wolke.
#[derive(PartialEq, Eq, Debug, Clone)]
pub struct Eintrag {
    pub name: String,
    pub groesse: usize,
}

/// Der gemountete Ordnerinhalt.
#[derive(PartialEq, Eq, Debug, Clone, Default)]
pub struct Wolke {
    pub eintraege: Vec<Eintrag>,
}

/// Warum eine Liste nicht mountet — jede Zeile nennt ihren Platz.
#[derive(PartialEq, Eq, Debug, Clone)]
pub enum WolkenFehler {
    /// Die Liste überschreitet die Kappe.
    ListeZuLang,
    /// Mehr Einträge als die Kappe.
    ZuVieleEintraege,
    /// Zeile ohne trennendes Leerlauf vor der Größe (Zehl ab 1).
    ZeileOhneGroesse(usize),
    /// Die Größe ist keine Zahl oder über der Kappe (Zehl ab 1).
    GroesseUngueltig(usize),
    /// Der Name ist leer, zu lang, trägt `/`, führt `.` oder ist
    /// nicht druckbar (Zehl ab 1).
    NameUngueltig(usize),
    /// Derselbe Name wird zweimal genannt.
    NameWiederholt(usize),
    /// Die Liste ist kein UTF-8-Text.
    ListeKeinText,
}

impl Wolke {
    /// Eine Liste lesen und härten; nur eine ganz lesbare mountet.
    pub fn aus_liste(stoff: &[u8]) -> Result<Wolke, WolkenFehler> {
        if stoff.len() > LISTE_KAPPE {
            return Err(WolkenFehler::ListeZuLang);
        }
        let text = core::str::from_utf8(stoff).map_err(|_| WolkenFehler::ListeKeinText)?;
        let mut eintraege: Vec<Eintrag> = Vec::new();
        for (n, zeile) in text.lines().enumerate() {
            let nr = n + 1;
            if zeile.is_empty() {
                continue; // Leerzeilen sind Ballast, kein Widerspruch.
            }
            if eintraege.len() >= EINTRAG_KAPPE {
                return Err(WolkenFehler::ZuVieleEintraege);
            }
            // Die Größe ist das LETZTE Feld — Namen dürfen Leerlauf
            // tragen, Ziffernfolgen am Zeilenende sonst nicht.
            let Some((name, groesse)) = zeile.rsplit_once(' ') else {
                return Err(WolkenFehler::ZeileOhneGroesse(nr));
            };
            let groesse = groesse
                .parse::<usize>()
                .map_err(|_| WolkenFehler::GroesseUngueltig(nr))?;
            if groesse > GROESSE_KAPPE {
                return Err(WolkenFehler::GroesseUngueltig(nr));
            }
            if name.is_empty()
                || name.len() > NAME_KAPPE
                || name.ends_with(' ')
                || name.starts_with('.')
                || !name
                    .bytes()
                    .all(|z| (0x20u8..=0x7e).contains(&z) && z != b'/')
            {
                return Err(WolkenFehler::NameUngueltig(nr));
            }
            if eintraege.iter().any(|e| e.name == name) {
                return Err(WolkenFehler::NameWiederholt(nr));
            }
            eintraege.push(Eintrag {
                name: String::from(name),
                groesse,
            });
        }
        Ok(Wolke { eintraege })
    }

    /// Der Eintrag zu einem Namen.
    pub fn datei(&self, name: &str) -> Option<&Eintrag> {
        self.eintraege.iter().find(|e| e.name == name)
    }
}
