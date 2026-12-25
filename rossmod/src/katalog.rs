//! Datei-Katalog zur Laufzeit (M12-3, docs/29 §2.5 / docs/30).
//!
//! Eine **Leseansicht** auf das Datei-Verzeichnis eines geprüften Pakets: Sie
//! beantwortet „welchen Zweck hat diese Datei?" und „welche Dateien haben
//! diesen Zweck?", ohne dass jemand den Pfad nach Endung raten muss (§17). Der
//! Katalog wird **aus dem signierten Manifest** gebaut, nie aus dem
//! Dateisystem — damit gilt die Regel „registriert vs. nur auf Platte": Nur
//! deklarierte Dateien erscheinen; Scratch-Reste und Nutzerdateien haben
//! **keinen** Zweck und sind hier unsichtbar. Der Katalog ist damit **keine
//! neue Pforte**, die ein Gast seitlich erreicht (V7) — er zeigt stets nur das
//! eigene, geprüfte Paket.
//!
//! Zweck ist **kein Recht** (docs/29 §2.6): [`DateiKatalog::ist_ausfuehrbar`]
//! sagt nur, welche Datei der deklarierte Einstieg ist; die Erlaubnis zu tun,
//! was sie tut, bleibt bei `capabilities` + Konsent.

use alloc::string::String;
use alloc::vec::Vec;

use rosslib::Dateizweck;

use crate::manifest::Manifest;

/// Leseansicht auf die deklarierten Dateien eines Pakets (in Manifest-Reihenfolge).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct DateiKatalog {
    dateien: Vec<(String, Dateizweck)>,
    einstieg: Option<String>,
}

impl DateiKatalog {
    /// Baut den Katalog aus einem geparsten Manifest. Für `ross/1` (und jedes
    /// ABI ohne Datei-Semantik) sind `dateien`/`einstieg` leer — der Katalog ist
    /// dann leer, was korrekt „keine deklarierten Zwecke" bedeutet.
    pub fn aus_manifest(m: &Manifest) -> DateiKatalog {
        DateiKatalog {
            dateien: m
                .dateien
                .iter()
                .map(|d| (d.pfad.clone(), d.zweck))
                .collect(),
            einstieg: m.einstieg.clone(),
        }
    }

    /// Der deklarierte Starteinstieg, falls das Paket einen trägt.
    pub fn einstieg(&self) -> Option<&str> {
        self.einstieg.as_deref()
    }

    /// Welchen Zweck hat `pfad`? `None` für jede nicht deklarierte Datei
    /// (Scratch, Nutzerreste, erfundene Pfade) — die Regel „nur auf Platte
    /// ist nicht registriert".
    pub fn was_ist(&self, pfad: &str) -> Option<Dateizweck> {
        self.dateien
            .iter()
            .find(|(p, _)| p == pfad)
            .map(|(_, z)| *z)
    }

    /// Alle deklarierten Pfade mit dem gesuchten Zweck (z. B. alle `Ressource`
    /// — so lädt eine Engine Assets nach Bedeutung, statt Pfade zu raten).
    pub fn dateien_mit_zweck(&self, zweck: Dateizweck) -> Vec<&str> {
        self.dateien
            .iter()
            .filter(|(_, z)| *z == zweck)
            .map(|(p, _)| p.as_str())
            .collect()
    }

    /// Durchsetzungskern (M12-4): ausführbar ist genau die Datei mit Zweck
    /// [`Dateizweck::Einstieg`]. Alles andere — auch eine gültige ELF-Datei —
    /// ist Daten und wird nicht gestartet (§17: nie nach Endung, nie nach Rat).
    pub fn ist_ausfuehrbar(&self, pfad: &str) -> bool {
        matches!(self.was_ist(pfad), Some(Dateizweck::Einstieg))
    }

    /// Anzahl der deklarierten Dateien.
    pub fn anzahl(&self) -> usize {
        self.dateien.len()
    }

    /// Leseiterator über alle `(pfad, zweck)`-Paare in Manifest-Reihenfolge.
    pub fn alle(&self) -> impl Iterator<Item = (&str, Dateizweck)> {
        self.dateien.iter().map(|(p, z)| (p.as_str(), *z))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest;

    const V2: &str = "name = \"spiele.raider\"\nversion = \"0.2.1\"\nclass = \"optional\"\nabi = \"ross/2\"\ncapabilities = [\"display\"]\neinstieg = \"raider.rex\"\n\n[[datei]]\npfad = \"raider.rex\"\nzweck = \"einstieg\"\n\n[[datei]]\npfad = \"daten/held.png\"\nzweck = \"ressource\"\n\n[[datei]]\npfad = \"daten/gelaende.tga\"\nzweck = \"ressource\"\n\n[[datei]]\npfad = \"lib/physik.rex\"\nzweck = \"bibliothek\"\n\n[[datei]]\npfad = \"modell/ki.gguf\"\nzweck = \"modell\"\n";

    fn katalog() -> DateiKatalog {
        DateiKatalog::aus_manifest(&manifest::parse(V2).expect("parsen"))
    }

    #[test]
    fn was_ist_liefert_deklarierte_zwecke() {
        let k = katalog();
        assert_eq!(k.anzahl(), 5);
        assert_eq!(k.was_ist("raider.rex"), Some(Dateizweck::Einstieg));
        assert_eq!(k.was_ist("lib/physik.rex"), Some(Dateizweck::Bibliothek));
        assert_eq!(k.was_ist("modell/ki.gguf"), Some(Dateizweck::Modell));
    }

    #[test]
    fn nicht_deklarierte_dateien_sind_unsichtbar() {
        // Die Regel „registriert vs. nur auf Platte": Scratch-Reste, erfundene
        // oder blind mitgeführte Pfade haben keinen Zweck.
        let k = katalog();
        assert_eq!(k.was_ist("scratch/spielstand.dat"), None);
        assert_eq!(k.was_ist("daten/nicht_deklariert.bin"), None);
        assert_eq!(k.was_ist(""), None);
        assert!(!k.ist_ausfuehrbar("scratch/eingabe.rex"));
    }

    #[test]
    fn dateien_nach_zweck_sammeln() {
        let k = katalog();
        let mut res = k.dateien_mit_zweck(Dateizweck::Ressource);
        res.sort_unstable();
        assert_eq!(res, vec!["daten/gelaende.tga", "daten/held.png"]);
        assert_eq!(
            k.dateien_mit_zweck(Dateizweck::Einstieg),
            vec!["raider.rex"]
        );
        assert!(k.dateien_mit_zweck(Dateizweck::Shader).is_empty());
    }

    #[test]
    fn nur_der_einstieg_ist_ausfuehrbar() {
        let k = katalog();
        assert_eq!(k.einstieg(), Some("raider.rex"));
        assert!(k.ist_ausfuehrbar("raider.rex"));
        // Ein Bibliotheks-/Ressource-Pfad ist nie ausführbar, auch nicht .rex.
        assert!(!k.ist_ausfuehrbar("lib/physik.rex"));
        assert!(!k.ist_ausfuehrbar("daten/held.png"));
    }

    #[test]
    fn ross1_hat_leeren_katalog() {
        // Das Grund-ABI traegt keine Zwecke — die Leseansicht ist leer, ohne
        // dass das einen Fehler waere.
        let m = manifest::parse(
            "name = \"shell.ross\"\nversion = \"1.0.0\"\nclass = \"system\"\nabi = \"ross/1\"\n",
        )
        .expect("parsen");
        let k = DateiKatalog::aus_manifest(&m);
        assert_eq!(k.anzahl(), 0);
        assert_eq!(k.einstieg(), None);
        assert_eq!(k.was_ist("alles"), None);
        assert!(!k.ist_ausfuehrbar("irgendwas"));
    }

    #[test]
    fn alle_zehlt_durch() {
        let k = katalog();
        assert_eq!(k.alle().count(), 5);
        assert!(k
            .alle()
            .any(|(p, z)| p == "raider.rex" && z == Dateizweck::Einstieg));
    }
}
