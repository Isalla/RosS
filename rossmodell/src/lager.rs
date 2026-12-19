//! Das Lager (M4-6): rohe Bildbytes der Ablage `/Modelle` werden zu
//! Lesbarem — Name, Bauart, Wortschatz, Groesse — und die Auswahl, die
//! Karte und Konsole dasselbe Wort nennt (§18).
//!
//! Gelesen wird nur der Kopf; Gewichte betreten dieses Crate nie. Was
//! keinen lesbaren Kopf traegt, wird nicht weggeworfen, sondern
//! benannt: ein Bild, das Ross nicht verstehen kann, ist eine Zeile im
//! Protokoll, keine Panik.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use rossai::gguf::{lesen, GGUFehler};

/// Die eine Bauart, die Ross in M4 traegt (M4-4). Auswahl und Karte
/// nennen sie beim Wort — fremde Bilder bleiben im Lager liegen.
pub const BAUART: &str = "llama";

/// Der kuerzeste denkbare GGUF-Kopf: Magie (4) + Fassung (4) +
/// Tensorzahl (8) + Metaanzahl (8). Kürzer kann kein Kopf sein.
pub const KOPF_MIN: u64 = 24;

/// Ein Bild des Lagers, von aussen gesehen.
#[derive(PartialEq, Eq, Debug, Clone)]
pub struct ModellSicht {
    /// Dateistamm ohne Verzeichnis und ohne `.gguf`-Endung.
    pub name: String,
    /// `general.architecture` — so, wie das Bild sie nennt.
    pub baumuster: String,
    /// Laenge von `tokenizer.ggml.tokens`; None heisst: das Bild nennt
    /// keinen Wortschatz — ehrlich unbekannt, nicht geraten.
    pub umfang: Option<u64>,
    /// Groesse des Bildes in Bytes.
    pub groesse: u64,
}

impl ModellSicht {
    /// Die eine Anzeige — Karte und Konsole sprechen dieses Wort
    /// unveraendert (§18-Paritaet).
    pub fn anzeige(&self) -> String {
        let wortschatz = match self.umfang {
            Some(n) => format!("Wortschatz {n} Woerter"),
            None => String::from("Wortschatz unbekannt"),
        };
        format!(
            "{} — {} — {} — {} Bytes",
            self.name, self.baumuster, wortschatz, self.groesse
        )
    }
}

/// Warum eine Datei nicht im Vorrat steht — jeder Grund traegt den
/// Dateinamen, damit das Protokoll nachvollziehbar bleibt.
#[derive(PartialEq, Eq, Debug, Clone)]
pub enum LagerFehler {
    /// Kuemer als der kuerzeste moegliche Kopf — da passt kein Kopf hin.
    ZuKurz { datei: String, bytes: u64 },
    /// Ueber der Groessenkappe des Lagers — ein Bild diese Formats ist
    /// keine Ablagenware.
    ZuGross { datei: String, bytes: u64 },
    /// Der Kopfleser verweigerte mit seinem benannten Grund.
    Kopf { datei: String, grund: String },
    /// Der Kopf liesst sich, nennt aber keine Bauart — ohne sie ist das
    /// Bild nur ein Byteberg.
    BaumusterFehlt { datei: String },
}

impl LagerFehler {
    /// Dasselbe Wort fuer Protokoll und Konsole.
    pub fn text(&self) -> String {
        match self {
            LagerFehler::ZuKurz { datei, bytes } => {
                format!("{datei}: {bytes} Bytes — davon passt kein Kopf hin")
            }
            LagerFehler::ZuGross { datei, bytes } => {
                format!("{datei}: {bytes} Bytes — ueber der Kappe des Lagers")
            }
            LagerFehler::Kopf { datei, grund } => format!("{datei}: {grund}"),
            LagerFehler::BaumusterFehlt { datei } => {
                format!("{datei}: der Kopf nennt keine Bauart")
            }
        }
    }
}

/// Das Lesbar-Wort eines Kopffehlers — Kurztexte, damit die Lagerzeile
/// lesbar bleibt.
pub fn kopf_fehler_text(f: &GGUFehler) -> String {
    match f {
        GGUFehler::FremdeMagie => String::from("die ersten vier Bytes sind nicht GGUF"),
        GGUFehler::FassungUnbekannt(s) => format!("Fassung {s} ist ausserhalb des Bekannten"),
        GGUFehler::Abgeschnitten => {
            String::from("der Kopf verspricht Bytes, die die Datei nicht hat")
        }
        GGUFehler::Ungueltig(t) => String::from(*t),
    }
}

/// Das Lager: die gelesenen Modelle in Eingabereihefolge und die
/// benannten Ablehnungen daneben. Beides ist Text fuer Protokoll und
/// Karte; nichts davon verschwindet.
#[derive(PartialEq, Eq, Debug, Default)]
pub struct Lager {
    modelle: Vec<ModellSicht>,
    abgelehnt: Vec<LagerFehler>,
}

impl Lager {
    /// Aus Dateien (Pfad + Bytes) wird der Vorrat. `kappe` ist die
    /// Groessenkappe je Bild — sie hoert beim Kernel auf, weil nur der
    /// weiss, wie viel die Ablage traegt. Diese Funktion panic-free:
    /// jeder Ausfall wird ein Eintrag in [`Lager::abgelehnt`].
    pub fn lesen(eintraege: &[(String, Vec<u8>)], kappe: u64) -> Lager {
        let mut l = Lager::default();
        for (pfad, bytes) in eintraege {
            let datei = stamm(pfad);
            let groesse = bytes.len() as u64;
            if groesse < KOPF_MIN {
                l.abgelehnt.push(LagerFehler::ZuKurz {
                    datei,
                    bytes: groesse,
                });
                continue;
            }
            if groesse > kappe {
                l.abgelehnt.push(LagerFehler::ZuGross {
                    datei,
                    bytes: groesse,
                });
                continue;
            }
            let kopf = match lesen(bytes) {
                Ok(k) => k,
                Err(grund) => {
                    l.abgelehnt.push(LagerFehler::Kopf {
                        datei,
                        grund: kopf_fehler_text(&grund),
                    });
                    continue;
                }
            };
            let Some(b) = kopf.text("general.architecture") else {
                l.abgelehnt.push(LagerFehler::BaumusterFehlt { datei });
                continue;
            };
            let umfang = kopf
                .liste("tokenizer.ggml.tokens")
                .map(|t| u64::try_from(t.len()).unwrap_or(u64::MAX));
            l.modelle.push(ModellSicht {
                name: datei,
                baumuster: b.to_string(),
                umfang,
                groesse,
            });
        }
        l
    }

    /// Der Vorrat, in Eingabereihefolge.
    pub fn inventar(&self) -> &[ModellSicht] {
        &self.modelle
    }

    /// Die benannten Ablehnungen — Protokollstoff, nie Verschweigen.
    pub fn abgelehnt(&self) -> &[LagerFehler] {
        &self.abgelehnt
    }

    /// Die Sicht zu einem Namen, wenn er im Vorrat steht.
    pub fn sicht(&self, name: &str) -> Option<&ModellSicht> {
        self.modelle.iter().find(|s| s.name == name)
    }
}

/// Warum eine Wahl misslang.
#[derive(PartialEq, Eq, Debug)]
pub enum WahlFehler {
    /// Diesen Namen fuehrt das Lager nicht — auch nicht als Ablehnung.
    Unbekannt { name: String },
    /// Das Bild steht im Lager, aber seine Bauart traegt Ross noch nicht.
    Fremd { name: String, baumuster: String },
}

impl WahlFehler {
    /// Dasselbe Ablehnungswort fuer Karte und Konsole.
    pub fn text(&self) -> String {
        match self {
            WahlFehler::Unbekannt { name } => {
                format!("kein Modell namens {name} im Lager")
            }
            WahlFehler::Fremd { name, baumuster } => {
                format!("die Bauart {baumuster} von {name} traegt Ross noch nicht")
            }
        }
    }
}

/// Die Auswahl: hochstens ein Bild aus dem Lager, auf Bauart geprueft.
#[derive(PartialEq, Eq, Debug, Default)]
pub struct Auswahl {
    gewaehlt: Option<String>,
}

impl Auswahl {
    pub fn neu() -> Auswahl {
        Auswahl { gewaehlt: None }
    }

    /// Ein Modell waehlen — nur, wenn das Lager es kennt und Ross seine
    /// Bauart traegt. Der alte Stand bleibt bei jedem Fehler unangetastet.
    pub fn setzen(&mut self, lager: &Lager, name: &str) -> Result<(), WahlFehler> {
        let sicht = lager.sicht(name).ok_or_else(|| WahlFehler::Unbekannt {
            name: name.to_string(),
        })?;
        if sicht.baumuster != BAUART {
            return Err(WahlFehler::Fremd {
                name: name.to_string(),
                baumuster: sicht.baumuster.clone(),
            });
        }
        self.gewaehlt = Some(name.to_string());
        Ok(())
    }

    /// Der Name des gewaehlten Bildes, wenn eines gewaehlt wurde.
    pub fn gewaehlt(&self) -> Option<&str> {
        self.gewaehlt.as_deref()
    }

    /// Das eine Wort der Auswahl — Karte und Konsole uebernehmen es
    /// unveraendert (§18-Paritaet). Ist das Gewaehlte spaeter aus dem
    /// Lager verschwunden, sagt das Bild es ehrlich.
    pub fn wort(&self, lager: &Lager) -> String {
        match &self.gewaehlt {
            None => String::from("kein Modell gewaehlt."),
            Some(name) => match lager.sicht(name) {
                Some(s) => format!("gewaehlt: {}", s.anzeige()),
                None => format!("gewaehlt: {name} — doch es steht nicht mehr im Lager."),
            },
        }
    }
}

/// Der Dateistamm: letzter Pfadteil, ohne `.gguf`-Endung wenn da.
fn stamm(pfad: &str) -> String {
    let letzter = match pfad.rfind('/') {
        Some(i) => &pfad[i + 1..],
        None => pfad,
    };
    match letzter.strip_suffix(".gguf") {
        Some(k) => k.to_string(),
        None => letzter.to_string(),
    }
}
