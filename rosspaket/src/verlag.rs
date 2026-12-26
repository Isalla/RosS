//! Die Verlegerliste (§15): wer darf Pakete schreiben?
//!
//! Der Vertrauensanker des Paketwesens ist der **beglaubigte
//! Signaturschluessel**, nie ein Name in einer Datei und schon gar nicht
//! die Endung (§17: `bild.pdf.rex`-Trick). Diese Liste bildet Schluessel
//! auf Herausgeber-Namen ab — der Herausgeber, den Angebot und Konsent
//! zeigen, stammt ausschliesslich daher.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Groesste Laenge eines Schluessel-Kennworts (Bytes).
pub const VERLAG_SCHLUESSEL_MAX: usize = 32;

/// Groesste Laenge eines Herausgeber-Namens (Zeichen).
pub const VERLAG_NAME_MAX: usize = 48;

#[derive(Clone, PartialEq, Eq, Debug)]
struct Eintrag {
    schluessel: Vec<u8>,
    name: String,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Verlegerliste {
    eintraege: Vec<Eintrag>,
}

impl Verlegerliste {
    pub fn leer() -> Verlegerliste {
        Verlegerliste::default()
    }

    /// Schluessel aufnehmen. Der Schluessel ist ein echter Public-Key (M13):
    /// rohe Bytes, Lauge im Rahmen (<= 32 Byte, z. B. Ed25519), nicht leer,
    /// kein Doppelschluessel — zwei Namen auf einem Schluessel waeren Raten,
    /// wem man traute. Der Anzeigenamen bleibt auf druckbares ASCII begrenzt
    /// (Konsole); der Schluessel selbst wird nie angezeigt, nur verglichen.
    pub fn aufnehmen(&mut self, schluessel: &[u8], name: &str) -> Result<(), VerlagFehler> {
        if schluessel.is_empty() || schluessel.len() > VERLAG_SCHLUESSEL_MAX {
            return Err(VerlagFehler::Schluessel);
        }
        if name.is_empty()
            || name.len() > VERLAG_NAME_MAX
            || !name.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
        {
            return Err(VerlagFehler::Name);
        }
        if self.eintraege.iter().any(|e| e.schluessel == schluessel) {
            return Err(VerlagFehler::Doppelung);
        }
        self.eintraege.push(Eintrag {
            schluessel: schluessel.to_vec(),
            name: name.to_string(),
        });
        Ok(())
    }

    pub fn anzahl(&self) -> usize {
        self.eintraege.len()
    }

    /// Der einzige Weg, an einen Herausgeber-Namen zu kommen: ueber den
    /// Schluessel. Unbeglaubigt bleibt `None` — „irgendwer" ist keine
    /// Auskunft, die man einem Nutzer zeigt.
    pub fn vertrauen(&self, key_id: &[u8]) -> Option<&str> {
        self.eintraege
            .iter()
            .find(|e| e.schluessel == key_id)
            .map(|e| e.name.as_str())
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum VerlagFehler {
    /// Schluessel leer oder laenger als der Rahmen (kein ASCII-Zwang — es ist
    /// ein echter Public-Key aus rohen Bytes).
    Schluessel,
    /// Name leer, zu lang oder mit Zeichen, die die Konsole nicht zeigt.
    Name,
    /// Derselbe Schluessel schon eingetragen.
    Doppelung,
}
