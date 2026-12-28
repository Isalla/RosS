//! Das Angebot: was ein geprüftes Paket dem Nutzer sagt.
//!
//! Ein Paket ist erst dann ein Angebot, wenn drei Zeugnisse vorliegen:
//! die **Signatur** bindet an einen beglaubigten Verleger (§15), die
//! **Struktur** ist ohne Abschneidung lesbar (§5-Grenzen), der
//! **Deskriptor** sagt, was und in welcher Fassung (§8/§15). Der
//! Herausgeber kommt aus der Verlegerliste — aus dem Signaturschluessel,
//! nie aus einem Feld, das der Paketautor frei drehen kann (§17: Endung
//! und Name sind Anzeige, nie Vertrauensanker).
//!
//! Modul-Pakete tragen ihr Modul-Manifest als Eintrag `manifest`
//! (Klasse und Capabilities fuer §17 und §10). Stimmt der Name aus dem
//! Deskriptor nicht mit dem aus dem Manifest ueberein, redet das Paket
//! mit zwei Mündern — Abbruch, kein Witz.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use rosslib::Class;
use rossmod::container::{Digester, Package, SignatureVerifier};
use rossmod::katalog::DateiKatalog;
use rossmod::manifest::{ManifestError, Version};
use rossmod::update::{parse_descriptor, Target, UpdateError};
use rossmod::zweckpruefung::ZweckFehler;

use crate::verlag::Verlegerliste;

/// Pfad des Modul-Manifests im Container (einziger erlaubter Name).
pub const MANIFEST_EINTRAG: &[u8] = b"manifest";

#[derive(PartialEq, Eq, Debug)]
pub enum AngebotFehler {
    /// Signatur verworfen oder Schluessel unbeglaubigt (Stufe 1).
    Signatur,
    /// Container-Struktur unlesbar (Stufe 2).
    Struktur,
    /// Deskriptor unlesbar (Stufe 3).
    Deskriptor(UpdateError),
    /// Signiert, aber der Schluessel steht in keiner Verlegerliste —
    /// ohne Verlag kein Herausgeber, ohne Herausgeber kein Angebot.
    KeinVerlag,
    /// Modulpaket ohne Manifest-Eintrag — Klasse und Capabilities fehlen.
    ManifestFehlt,
    /// Manifest-Eintrag unlesbar.
    ManifestMuell(ManifestError),
    /// Deskriptor nennt ein anderes Modul als das Manifest — zwei Muender.
    NameZwist {
        descriptor: String,
        manifest: String,
    },
    /// Kernel-Paket mit Manifest-Eintrag — das Ziel hat keine Klasse.
    KernelZusatz,
    /// `ross/2`: Datei-Verzeichnis passt nicht zum Container — fail-closed
    /// abgelehnt (kein/mehrdeutiger Einstieg, Geisterpfad, blinde Datei).
    Zweck(ZweckFehler),
}

/// Was der Nutzer sieht, bevor er etwas tut: Wer, was, welche Fassung,
/// welche Capabilities. Genau diese Zeilen haelt der Konsent fest (§17).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Angebot {
    pub name: String,
    pub version: Version,
    pub nonce: u64,
    pub hersteller: String,
    pub klasse: Class,
    pub faehigkeiten: Vec<String>,
    pub ist_kernel: bool,
    /// Leseansicht auf das deklarierte Datei-Verzeichnis (M12-3). Bei `ross/1`
    /// und Kernel-Paketen leer — dort gibt es keine deklarierten Zwecke.
    pub katalog: DateiKatalog,
}

impl Angebot {
    /// Die Fassung als Text — das Manifest kennt nur major.minor.patch.
    pub fn versions_text(v: &Version) -> String {
        alloc::format!("{}.{}.{}", v.major, v.minor, v.patch)
    }

    /// Die Angebotszeile des Dialogs und der Konsole (Paritaet §18).
    pub fn anzeige(&self) -> String {
        let caps = if self.faehigkeiten.is_empty() {
            String::from("keine")
        } else {
            self.faehigkeiten.join(", ")
        };
        alloc::format!(
            "{} {} von {} — Klasse {}, Faehigkeiten: {}",
            self.name,
            Self::versions_text(&self.version),
            self.hersteller,
            self.klasse_text(),
            caps
        )
    }

    /// Klassenname in Anzeigeform — Karte und Konsole lesen dasselbe Wort.
    pub fn klasse_text(&self) -> &'static str {
        match self.klasse {
            Class::Core => "core",
            Class::System => "system",
            Class::Standard => "standard",
            Class::Optional => "optional",
        }
    }
}

/// Die Pruefkette in fester Reihenfolge: Signatur → Struktur → Verlag →
/// Deskriptor → Manifest. Jeder Fehlschlag benennt die Stufe; die
/// Krypto-Backend kommen von aussen (Platzhalter bis zur Freigabe,
/// docs/08 — die Mechanik ist real und wird am Host geprueft).
pub fn aufnehmen<V: SignatureVerifier, D: Digester>(
    bytes: &[u8],
    verifizierer: &V,
    digest: &D,
    verleger: &Verlegerliste,
) -> Result<Angebot, AngebotFehler> {
    Package::verify_signature(bytes, verifizierer, digest).map_err(|_| AngebotFehler::Signatur)?;
    let inhalt = Package::inspect(bytes).map_err(|_| AngebotFehler::Struktur)?;
    let schluessel = schluessel_ident(&inhalt.sig_block).ok_or(AngebotFehler::Struktur)?;
    let hersteller = verleger
        .vertrauen(&schluessel)
        .ok_or(AngebotFehler::KeinVerlag)?
        .to_string();
    let text = core::str::from_utf8(&inhalt.manifest).map_err(|_| AngebotFehler::Struktur)?;
    let m = parse_descriptor(text).map_err(AngebotFehler::Deskriptor)?;
    let (name, klasse, faehigkeiten, katalog) = match &m.target {
        Target::Kernel => {
            if inhalt
                .entries
                .iter()
                .any(|e| e.path.as_slice() == MANIFEST_EINTRAG)
            {
                return Err(AngebotFehler::KernelZusatz);
            }
            (
                "kernel".to_string(),
                Class::Core,
                Vec::new(),
                DateiKatalog::default(),
            )
        }
        Target::Module(modul) => {
            // Genau ein Manifest-Eintrag: keiner ist Raterei, zwei sind
            // Streit — beides lehnt der Reader ab.
            let mut eintrag = None;
            for e in &inhalt.entries {
                if e.path.as_slice() == MANIFEST_EINTRAG {
                    if eintrag.is_some() {
                        return Err(AngebotFehler::ManifestFehlt);
                    }
                    eintrag = Some(e);
                }
            }
            let eintrag = eintrag.ok_or(AngebotFehler::ManifestFehlt)?;
            let text =
                core::str::from_utf8(&eintrag.data).map_err(|_| AngebotFehler::ManifestFehlt)?;
            let manifest = rossmod::manifest::parse(text).map_err(AngebotFehler::ManifestMuell)?;
            if &manifest.name != modul {
                return Err(AngebotFehler::NameZwist {
                    descriptor: modul.clone(),
                    manifest: manifest.name.clone(),
                });
            }
            // ross/2: Das deklarierte Datei-Verzeichnis muss den Container
            // exakt decken (fail-closed, M12-2). ross/1 geht unveraendert
            // durch — die Pruefung ist fuer das Grund-ABI leer.
            rossmod::zweckpruefung::pruefe(&manifest, &inhalt.entries, MANIFEST_EINTRAG)
                .map_err(AngebotFehler::Zweck)?;
            // Die geprüfte Deklaration wird zur Leseansicht (M12-3): Wer das
            // Angebot haelt, kann Dateien nach Zweck fragen, ohne Pfade zu
            // raten. Fuer ross/1 ist der Katalog leer.
            let katalog = DateiKatalog::aus_manifest(&manifest);
            (
                manifest.name,
                manifest.class,
                manifest.capabilities,
                katalog,
            )
        }
    };
    Ok(Angebot {
        name,
        version: m.version,
        nonce: m.nonce,
        hersteller,
        klasse,
        faehigkeiten,
        ist_kernel: matches!(m.target, Target::Kernel),
        katalog,
    })
}

/// Das Schluessel-Kennwort aus dem Signaturblock — dasselbe Layout, das
/// `verify_signature` prueft: [u16 LE Laenge][Schluessel][Signatur]. Die
/// Pruefung lief ueber genau diese Bytes; hier wird nur abgelesen, was
/// schon standinghielt.
pub(crate) fn schluessel_ident(block: &[u8]) -> Option<Vec<u8>> {
    if block.len() < 2 {
        return None;
    }
    let idlen = u16::from_le_bytes([block[0], block[1]]) as usize;
    let ende = 2usize.checked_add(idlen)?;
    if ende > block.len() {
        return None;
    }
    Some(block[2..ende].to_vec())
}
