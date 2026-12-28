//! Die Verwaltung: Paket-Byte rein, App-Raster raus — nach §10-Regeln.
//!
//! Der Vorrat haelt gepruefte Angebote samt Bytes; wer ihn fuellt, ist
//! dieser Schicht gleich (Depot-Leser, Netzweg, spaeter das UI). Von hier
//! aus gelten die §10-Regeln durch `rossshell` selbst: dieselbe Huelle,
//! dieselbe Rollenpruefung, derselbe lesbare Grund — Desktop-Klick und
//! Konsole teilen sich jede Entscheidung.
//!
//! Die Grundregel des Paketwesens bleibt auch hier: **geprueft wird vor
//! dem Auslegen** — ein Paket ohne gelungene Aufnahme kommt in keinen
//! Vorrat, ein Kernel-Paket wird nicht zur App, und ein Erststart ohne
//! passenden Konsent bleibt versperrt (§17). Der Produktionsweg des Kernels
//! legt seit M15-2 nicht mehr direkt hin, sondern durch die Pforte
//! ([`Verwaltung::vorrat_durch_pforte`]) — dieselbe Aufnahme, dazu die
//! pflichtgebundene Allowliste der Anker-Tafel (docs/33, V3).

use alloc::string::String;
use alloc::vec::Vec;
use rosslib::{Class, Scope};
use rossmod::container::{Digester, SignatureVerifier};
use rossmod::katalog::DateiKatalog;
use rossmod::zweckpruefung::ZweckFehler;
use rossshell::{App, Entdecker, Fehler, Huelle, Raster};

use crate::angebot::{aufnehmen, Angebot, AngebotFehler};
use crate::konsent::{Antwort, Konsentliste};
use crate::pforte::{erlaube, Abweisung, Freigabe};
use crate::verlag::Verlegerliste;

#[derive(PartialEq, Eq, Debug)]
pub enum VerwaltFehler {
    /// Im Vorrat liegt kein Paket dieses Namens.
    VorratFehlt,
    /// Die Aufnahme des Pakets schlug fehl — Stufe benannt.
    Angebot(AngebotFehler),
    /// Die §10-Regel sagte nein — der Grund bleibt lesbar.
    Ross(Fehler),
    /// Ein Kernel-Paket ist kein Programm fuer das Raster: dafuer ist
    /// der Update-Weg da (§8), nicht die Paketverwaltung.
    KernelPaket,
}

/// Blick in das Inventar: Paket mit Status, so wie es der Nutzer sieht.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PaketStatus {
    Verfuegbar,
    Installiert,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PaketSicht {
    pub name: String,
    pub version: String,
    pub hersteller: String,
    pub klasse: &'static str,
    pub status: PaketStatus,
}

struct Vorrat {
    angebot: Angebot,
    #[allow(dead_code)] // Bytes bleiben: spaeterer Slot-/Depot-Schreibweg
    bytes: Vec<u8>,
}

/// Die Werkzeugseite der Paketverwaltung. Die Huelle gehoert ihr —
/// Wer-Recht-Entscheidungen faellt ausschliesslich `rossshell`.
pub struct Verwaltung {
    pub huelle: Huelle,
    pub verleger: Verlegerliste,
    pub konsente: Konsentliste,
    vorrat: Vec<Vorrat>,
}

impl Default for Verwaltung {
    fn default() -> Self {
        Verwaltung {
            huelle: Huelle::neu(Raster::neu(), Entdecker::neu(&[])),
            verleger: Verlegerliste::leer(),
            konsente: Konsentliste::leer(),
            vorrat: Vec::new(),
        }
    }
}

impl Verwaltung {
    pub fn neu() -> Verwaltung {
        Verwaltung::default()
    }

    /// Paket in den Vorrat legen — erst die volle Aufnahme (Signatur →
    /// Struktur → Verlag → Deskriptor → Manifest), dann das Regal.
    /// Abgelehnte Bytes erreichen den Nutzer nie.
    pub fn vorrat_hinlegen<V: SignatureVerifier, D: Digester>(
        &mut self,
        bytes: &[u8],
        verifizierer: &V,
        digest: &D,
    ) -> Result<Angebot, VerwaltFehler> {
        let angebot = aufnehmen(bytes, verifizierer, digest, &self.verleger)
            .map_err(VerwaltFehler::Angebot)?;
        self.leg(&angebot, bytes);
        Ok(angebot)
    }

    /// Das Regal fuellen — gleicher Name, neuere Fassung gewinnt (zwei
    /// Angebote, eine Antwort?). Reachbar nur von dieser Schicht: herein
    /// kommt ausschliesslich, was Aufnahme oder Pforte geprueft haben.
    fn leg(&mut self, angebot: &Angebot, bytes: &[u8]) {
        if self.vorrat.iter().any(|v| v.angebot.name == angebot.name) {
            self.vorrat.retain(|v| v.angebot.name != angebot.name);
        }
        self.vorrat.push(Vorrat {
            angebot: angebot.clone(),
            bytes: bytes.to_vec(),
        });
    }

    /// Paket durch die **Pforte** in den Vorrat legen (M15-2, V3): die
    /// Entscheidung faellt [`crate::pforte::erlaube`] gegen die **aktive**
    /// Anker-Tafel — Signatur, dann zweckgebundene Allowliste, dann Zweck.
    /// Das Regal fuellt genau die Aufnahme, die die Pforte durchlaufen hat;
    /// jede Absage kommt benannt zurueck, damit der Meldeweg sie nennen kann.
    /// Gegen ueber [`Self::vorrat_hinlegen`] liegt der Unterschied in der
    /// Allowliste: hier gilt sie **pflichtgebunden** (`update` fuer das
    /// Depot, `modul` oder `update` fuer ein Modul — docs/33).
    pub fn vorrat_durch_pforte(
        &mut self,
        bytes: &[u8],
        tafel_bytes: &[u8],
        zeit: Option<u64>,
    ) -> Result<Freigabe, Abweisung> {
        let freigabe = erlaube(bytes, tafel_bytes, zeit)?;
        self.leg(&freigabe.angebot, bytes);
        Ok(freigabe)
    }

    pub fn angebot(&self, name: &str) -> Option<&Angebot> {
        self.vorrat
            .iter()
            .find(|v| v.angebot.name == name)
            .map(|v| &v.angebot)
    }

    /// Ein Paket zuruecknehmen aus dem Vorrat — das ist der §9-Schalter:
    /// Ein Modul auf der Sperrliste darf nicht im Regal stehen, auch
    /// wenn die Scheibe seine Bytes hergab. Pruefung und Rücknahme
    /// bleiben getrennt: die Aufnahme hat ihre Arbeit schon getan,
    /// die Liste entscheidet ueber das Angebot, nicht ueber die Bytes.
    /// `true` heisst: es war da und ist weg; `false`: nichts zurueckzunehmen.
    pub fn vorrat_entnehmen(&mut self, name: &str) -> bool {
        let vorher = self.vorrat.len();
        self.vorrat.retain(|v| v.angebot.name != name);
        self.vorrat.len() != vorher
    }

    /// Inventar: jedes Paket im Vorrat plus Vermerk, ob das Raster die
    /// App schon traegt.
    pub fn inventar(&self) -> Vec<PaketSicht> {
        self.vorrat
            .iter()
            .map(|v| PaketSicht {
                name: v.angebot.name.clone(),
                version: Angebot::versions_text(&v.angebot.version),
                hersteller: v.angebot.hersteller.clone(),
                klasse: klassen_text(v.angebot.klasse),
                status: match self.huelle.find_app(&v.angebot.name) {
                    Some(_) => PaketStatus::Installiert,
                    None => PaketStatus::Verfuegbar,
                },
            })
            .collect()
    }

    /// Installieren nach §10: die Rolle kommt aus der Sitzung, Scope und
    /// Klasse regeln den Rest — `system`/`core` nur Admin, der Rest in
    /// den Nutzerordner. Pruefen hat der Vorrat schon uebernommen.
    pub fn installieren(&mut self, name: &str) -> Result<Angebot, VerwaltFehler> {
        let v = self
            .vorrat
            .iter()
            .find(|v| v.angebot.name == name)
            .ok_or(VerwaltFehler::VorratFehlt)?;
        if v.angebot.ist_kernel {
            return Err(VerwaltFehler::KernelPaket);
        }
        let rolle = self
            .huelle
            .sitzung()
            .map(|s| s.nutzer.role)
            .map_err(VerwaltFehler::Ross)?;
        let app = app_aus_angebot(&v.angebot);
        self.huelle
            .installieren(app, rolle)
            .map_err(VerwaltFehler::Ross)?;
        Ok(v.angebot.clone())
    }

    /// Rechtsklick „Deinstallieren" (§10): die Huelle entscheidet —
    /// Standard/Optional sofort, Geschuetztes abgelehnt mit Grund.
    pub fn entfernen(&mut self, name: &str) -> Result<rosslib::Deinstall, VerwaltFehler> {
        self.huelle
            .deinstallieren(name)
            .map_err(VerwaltFehler::Ross)
    }

    /// §17-Konsent auf ein Angebot aus dem Vorrat. Bei Ja wird die App
    /// bereit, falls sie schon im Raster steht — der Raster-Echo, nicht
    /// die Wahrheit des Lifecycle-Crates (die liegt weiter bei rossmod).
    pub fn konsent(&mut self, name: &str, antwort: Antwort) -> Result<Angebot, VerwaltFehler> {
        let angebot = self
            .angebot(name)
            .ok_or(VerwaltFehler::VorratFehlt)?
            .clone();
        self.konsente.entscheiden(&angebot, antwort);
        if antwort == Antwort::Ja && self.huelle.find_app(name).is_some() {
            self.huelle
                .bereit_melden(name)
                .map_err(VerwaltFehler::Ross)?;
        }
        Ok(angebot)
    }

    /// Dasselbe fuer eine App, die nur im Raster steht (etwa das
    /// Systembild nach dem Flash): der Konsent gilt dem angezeigten
    /// Stand, nicht einem Vorrats-Doppelgaenger.
    pub fn konsent_app(&mut self, name: &str, antwort: Antwort) -> Result<(), VerwaltFehler> {
        let app = self
            .huelle
            .find_app(name)
            .ok_or(VerwaltFehler::Ross(Fehler::AppUnbekannt))?
            .clone();
        let angebot = angebot_aus_app(&app);
        self.konsente.entscheiden(&angebot, antwort);
        if antwort == Antwort::Ja {
            self.huelle
                .bereit_melden(name)
                .map_err(VerwaltFehler::Ross)?;
        }
        Ok(())
    }

    /// Der Erststart-Wächter (§17): frei nur bei passendem Ja.
    pub fn start_frei(&self, name: &str) -> bool {
        let Some(app) = self.huelle.find_app(name) else {
            return false;
        };
        self.konsente.frei_fuer(&angebot_aus_app(app))
    }
}

/// §10: Klasse entscheidet ueber den Scope — core/system gehoren
/// systemweit in den Admin-Ordner, der Rest in den Nutzerordner.
fn app_aus_angebot(a: &Angebot) -> App {
    App {
        name: a.name.clone(),
        hersteller: a.hersteller.clone(),
        klasse: a.klasse,
        scope: match a.klasse {
            Class::Core | Class::System => Scope::System,
            Class::Standard | Class::Optional => Scope::User,
        },
        faehigkeiten: a.faehigkeiten.clone(),
        icon_dabei: false,
        bereit: false,
    }
}

fn angebot_aus_app(a: &App) -> Angebot {
    Angebot {
        name: a.name.clone(),
        version: rossmod::manifest::Version {
            major: 0,
            minor: 0,
            patch: 0,
        },
        nonce: 0,
        hersteller: a.hersteller.clone(),
        klasse: a.klasse,
        faehigkeiten: a.faehigkeiten.clone(),
        ist_kernel: false,
        // Die Raster-Ansicht einer bereits installierten App traegt keinen
        // Container bei sich — der Datei-Katalog ist hier leer. Der Katalog
        // eines gemounteten Pakets kommt ueber den Pruef-/Mountweg (M12-4).
        katalog: DateiKatalog::default(),
    }
}

pub(crate) fn klassen_text(k: Class) -> &'static str {
    match k {
        Class::Core => "core",
        Class::System => "system",
        Class::Standard => "standard",
        Class::Optional => "optional",
    }
}

/// Jeder abgewiesene Griff wird ein lesbarer Satz — derselbe Text fuer
/// Desktop-Klonken und Konsole (§18-Paritaet).
pub fn grund_text(f: &Fehler) -> String {
    match f {
        Fehler::NichtAngemeldet => String::from("ohne Anmeldung kein Paketgriff"),
        Fehler::ZielIstKopflos => String::from("dieser Griff gehoert an den Desktop"),
        Fehler::Gesperrt => String::from("Bildschirm gesperrt — erst entsperren"),
        Fehler::EntsperrenAbgelehnt => String::from("Entsperren abgelehnt"),
        Fehler::KlasseGeschuetzt(k) => {
            alloc::format!(
                "{} ist geschuetzt (§10): Grund ist die Klasse",
                klassen_text(*k)
            )
        }
        Fehler::NurAdmin => String::from("systemweiter Eingriff braucht Admin (§10)"),
        Fehler::AppVorhanden => String::from("App ist schon registriert"),
        Fehler::AppUnbekannt => String::from("keine App dieses Namens"),
        Fehler::VerknuepfungVorhanden => String::from("Verknuepfung existiert schon"),
        Fehler::VerknuepfungFehlt => String::from("keine solche Verknuepfung"),
        Fehler::BeschriftungUngueltig => String::from("Beschriftung leer oder zu lang"),
        Fehler::KnotenFehlt => String::from("diesen Pfad kennt der Explorer nicht"),
        Fehler::ZugriffVerweigert => String::from("Rolle darf den Knoten nicht sehen (§6)"),
        Fehler::UnbekannterSchluessel => String::from("ausserhalb des Schemas (§18)"),
        Fehler::WertUngueltig(feld) => alloc::format!("Wert passt nicht zum Feld {feld}"),
    }
}

/// Jeder Abwehrgrund als lesbarer Satz — fuer seriellen Leitstand und
/// Desktop im selben Wort (§18-Paritaet).
pub fn verwalt_text(f: &VerwaltFehler) -> String {
    match f {
        VerwaltFehler::VorratFehlt => String::from("kein Paket dieses Namens im Vorrat"),
        VerwaltFehler::Angebot(a) => match a {
            AngebotFehler::Signatur => String::from("Signatur verworfen — Stufe 1"),
            AngebotFehler::Struktur => String::from("Struktur unlesbar — Stufe 2"),
            AngebotFehler::Deskriptor(e) => {
                alloc::format!("Deskriptor unlesbar — Stufe 3: {e:?}")
            }
            AngebotFehler::KeinVerlag => String::from("Schluessel ohne Verleger — niemand buergt"),
            AngebotFehler::ManifestFehlt => String::from("Manifest-Eintrag fehlt oder streitet"),
            AngebotFehler::ManifestMuell(e) => alloc::format!("Manifest unlesbar: {e:?}"),
            AngebotFehler::NameZwist {
                descriptor,
                manifest,
            } => alloc::format!("Deskriptor nennt {descriptor}, Manifest nennt {manifest}"),
            AngebotFehler::KernelZusatz => String::from("Kernel-Paket mit Manifest — unplausibel"),
            AngebotFehler::Zweck(z) => match z {
                ZweckFehler::KeinEinstieg => {
                    String::from("ross/2 ohne deklarierten Einstieg — fail-closed abgelehnt")
                }
                ZweckFehler::MehrdeutigerEinstieg => {
                    String::from("mehr als ein Einstieg — zwei Startdateien")
                }
                ZweckFehler::EinstiegZwist { feld, verzeichnis } => alloc::format!(
                    "Einstieg-Feld {feld} streitet mit dem Datei-Verzeichnis ({verzeichnis})"
                ),
                ZweckFehler::EinstiegFehlt(p) => {
                    alloc::format!("deklarierter Einstieg {p} fehlt als Datei")
                }
                ZweckFehler::DateiFehlt(p) => alloc::format!("deklarierter Pfad {p} ohne Datei"),
                ZweckFehler::ZweckFehlt(p) => {
                    alloc::format!("mitgeführte Datei {p} ohne deklarierten Zweck")
                }
            },
        },
        VerwaltFehler::Ross(f) => grund_text(f),
        VerwaltFehler::KernelPaket => String::from("Kernel-Paket: dafuer ist der Update-Weg (§8)"),
    }
}
