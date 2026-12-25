//! Modul-Manifest (§15): strenger TOML-Ausschnitt, validiert VOR jeglicher
//! Aktivierung. Die Strenge ist Sicherheitsentscheidung: Unbekannte Schluessel
//! werden abgelehnt — ein Feld, das der Kernel nicht interpretiert, darf
//! niemals Vertrauen beeinflussen.
//!
//! Zwei ABIs (§15: Kompatibilitaet vor Aktivierung, docs/29/30):
//! - `ross/1`: die Grundfelder (name/version/class/abi/capabilities).
//! - `ross/2`: dazu Datei-Zweck + Starteinstieg (M12) — Felder `einstieg` und
//!   wiederholte Abschnitte `[[datei]]` (pfad/zweck/sha256).
//!
//! Die Semantik-Zerrennung ueber Manifest-Grenzen hinweg (der Einstieg zeigt auf
//! eine im Container vorhandene Datei, genau ein Einstieg, Verzeichnis deckt die
//! Dateimenge exakt) prueft M12-2; hier Zaehlen nur Struktur und Form eines
//! einzelnen Manifests.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use rosslib::{Class, Dateizweck};

/// Das Grund-ABI, das Ross M1 versteht.
pub const SUPPORTED_ABI: &str = "ross/1";
/// Das Datei-/Zweck-ABI (M12): einfuehrt `einstieg` und `[[datei]]`.
pub const ABI_DATEIZWECK: &str = "ross/2";

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    /// Genau `x.y.z`, dezimal, keine Leerzeichen, keine Fuehrenden Nullen.
    pub fn parse(s: &str) -> Result<Version, ManifestError> {
        let mut parts = s.split('.');
        let mut nums = [0u32; 3];
        for slot in nums.iter_mut() {
            let p = parts.next().ok_or(ManifestError::BadVersion)?;
            if p.is_empty() || p.len() > 9 || !p.bytes().all(|b| b.is_ascii_digit()) {
                return Err(ManifestError::BadVersion);
            }
            if p.len() > 1 && p.starts_with('0') {
                return Err(ManifestError::BadVersion);
            }
            // max 9 Ziffern < u32::MAX, parse kann hier nicht ueberlaufen
            *slot = p.parse().map_err(|_| ManifestError::BadVersion)?;
        }
        if parts.next().is_some() {
            return Err(ManifestError::BadVersion);
        }
        Ok(Version {
            major: nums[0],
            minor: nums[1],
            patch: nums[2],
        })
    }
}

#[derive(PartialEq, Eq, Debug)]
pub enum ManifestError {
    MissingField(&'static str),
    UnknownKey(String),
    DuplicateKey(String),
    BadSyntax {
        line: usize,
    },
    BadName,
    BadVersion,
    BadClass,
    BadAbi,
    BadCapability(String),
    /// Wert fuer `pfad`/`einstieg` ist kein erlaubter Paktpfad (M12).
    BadPath(String),
    /// `zweck`-Kennung ist keiner `Dateizweck`-Variante zugeordnet (M12).
    BadZweck(String),
    /// `sha256` ist kein 64-stelliger Kleinschreibungs-Hexwert (M12).
    BadHash(String),
    /// Ein `[[datei]]`-Block laesst ein Pflichtfeld (pfad/zweck) aus (M12).
    MissingDateiField(&'static str),
    /// `ross/2` ohne mindestens einen `[[datei]]`-Eintrag (M12).
    KeineDatei,
    /// Zwei `[[datei]]`-Eintraege zeigen auf denselben Pfad (M12).
    DoppelterPfad(String),
    /// Ein Feld wird verwendet, das das gewaehlte ABI nicht kennt (M12).
    FeldNichtInAbi(&'static str),
}

/// Ein Datei-Eintrag des Verzeichnisses (`ross/2`): Pfad + Zweck + optionaler
/// Einzel-Hash. Der Hash ist erst mit der Krypto-Wurzel (S-1) real; Pflicht ist
/// er nicht.
#[derive(PartialEq, Eq, Debug)]
pub struct Datei {
    pub pfad: String,
    pub zweck: Dateizweck,
    pub sha256: Option<String>,
}

#[derive(PartialEq, Eq, Debug)]
pub struct Manifest {
    pub name: String,
    pub version: Version,
    pub class: Class,
    pub abi: String,
    pub capabilities: Vec<String>,
    /// Der deklarierte Starteinstieg (nur `ross/2`); sonst `None`.
    pub einstieg: Option<String>,
    /// Das Datei-Verzeichnis (nur `ross/2`); sonst leer.
    pub dateien: Vec<Datei>,
}

/// Sammelbehaelter fuer den gerade offenen `[[datei]]`-Block.
#[derive(Default)]
struct Block {
    pfad: Option<String>,
    zweck: Option<Dateizweck>,
    sha256: Option<String>,
}

impl Block {
    fn finish(self) -> Result<Datei, ManifestError> {
        Ok(Datei {
            pfad: self.pfad.ok_or(ManifestError::MissingDateiField("pfad"))?,
            zweck: self
                .zweck
                .ok_or(ManifestError::MissingDateiField("zweck"))?,
            sha256: self.sha256,
        })
    }
}

fn class_of(s: &str) -> Result<Class, ManifestError> {
    match s {
        "core" => Ok(Class::Core),
        "system" => Ok(Class::System),
        "standard" => Ok(Class::Standard),
        "optional" => Ok(Class::Optional),
        _ => Err(ManifestError::BadClass),
    }
}

/// Umgekehrte Punkt-Notation, mindestens zwei Segmente: `shell.ross`,
/// `game.raider`. Kleingebunden, Segmente starten mit Kleinbuchstaben.
pub(crate) fn valid_name(s: &str) -> bool {
    if s.len() < 3 || s.len() > 64 || !s.contains('.') {
        return false;
    }
    s.split('.').all(|seg| {
        let mut chars = seg.chars();
        match chars.next() {
            Some(c) if c.is_ascii_lowercase() => seg
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
            _ => false,
        }
    })
}

fn valid_capability(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.bytes().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-')
        })
}

/// Erlaubter Pfad innerhalb eines Pakets (M12): druckbares ASCII + Leerzeichen,
/// relativer POSIX-Pfad mit `/`, keine Flucht nach aussen (kein fuehrendes `/`,
/// kein `.`/`..`-Segment, kein `\`, keine Doppelslash, kein Schraegstrich-endend).
/// Ein Pfad, der den Paktkontext verlaesst, darf nie deklariert werden.
fn valid_path(s: &str) -> bool {
    if s.is_empty() || s.len() > 256 || !s.is_ascii() {
        return false;
    }
    if s.starts_with('/') || s.ends_with('/') || s.contains("//") || s.contains('\\') {
        return false;
    }
    s.split('/')
        .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
        && s.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
}

/// 64-stelliger Hex-Wert in Kleinschreibung (SHA-256).
fn is_sha256(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn quoted(v: &str, line: usize) -> Result<&str, ManifestError> {
    let b = v.as_bytes();
    if b.len() >= 2 && b[0] == b'"' && b[b.len() - 1] == b'"' && !v[1..v.len() - 1].contains('"') {
        Ok(&v[1..v.len() - 1])
    } else {
        Err(ManifestError::BadSyntax { line })
    }
}

fn string_list(v: &str, line: usize) -> Result<Vec<String>, ManifestError> {
    let t = v.trim();
    if !t.starts_with('[') || !t.ends_with(']') {
        return Err(ManifestError::BadSyntax { line });
    }
    let inner = t[1..t.len() - 1].trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }
    inner
        .split(',')
        .map(|p| quoted(p.trim(), line).map(str::to_string))
        .collect()
}

/// Parst und validiert ein Manifest. Reihenfolge: Struktur -> Feld -> Semantik.
/// Nach dem ersten `[[datei]]`-Header gelten Schluessel als Blockfelder
/// (pfad/zweck/sha256); Top-Level-Felder muessen vorher stehen (TOML-Sitte).
pub fn parse(input: &str) -> Result<Manifest, ManifestError> {
    let mut name: Option<String> = None;
    let mut version: Option<Version> = None;
    let mut class: Option<Class> = None;
    let mut abi: Option<String> = None;
    let mut capabilities: Option<Vec<String>> = None;
    let mut einstieg: Option<String> = None;
    let mut dateien: Vec<Datei> = Vec::new();
    let mut cur: Option<Block> = None;

    for (i, raw) in input.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let ln = i + 1;

        // Abschnitts-Header: schliesst den offenen Block und eroffnet einen neuen.
        if line == "[[datei]]" {
            if let Some(b) = cur.take() {
                dateien.push(b.finish()?);
            }
            cur = Some(Block::default());
            continue;
        }

        let (k, v) = line
            .split_once('=')
            .ok_or(ManifestError::BadSyntax { line: ln })?;
        let k = k.trim();
        let v = v.trim();

        // Innerhalb eines offenen Blocks: nur pfad/zweck/sha256 erlaubt.
        if let Some(b) = cur.as_mut() {
            match k {
                "pfad" => {
                    if b.pfad.is_some() {
                        return Err(ManifestError::DuplicateKey(k.to_string()));
                    }
                    let s = quoted(v, ln)?;
                    if !valid_path(s) {
                        return Err(ManifestError::BadPath(s.to_string()));
                    }
                    b.pfad = Some(s.to_string());
                }
                "zweck" => {
                    if b.zweck.is_some() {
                        return Err(ManifestError::DuplicateKey(k.to_string()));
                    }
                    let s = quoted(v, ln)?;
                    b.zweck = Some(
                        Dateizweck::aus_kennung(s)
                            .ok_or_else(|| ManifestError::BadZweck(s.to_string()))?,
                    );
                }
                "sha256" => {
                    if b.sha256.is_some() {
                        return Err(ManifestError::DuplicateKey(k.to_string()));
                    }
                    let s = quoted(v, ln)?;
                    if !is_sha256(s) {
                        return Err(ManifestError::BadHash(s.to_string()));
                    }
                    b.sha256 = Some(s.to_string());
                }
                other => return Err(ManifestError::UnknownKey(other.to_string())),
            }
            continue;
        }

        match k {
            "name" => {
                if name.is_some() {
                    return Err(ManifestError::DuplicateKey(k.to_string()));
                }
                let s = quoted(v, ln)?;
                if !valid_name(s) {
                    return Err(ManifestError::BadName);
                }
                name = Some(s.to_string());
            }
            "version" => {
                if version.is_some() {
                    return Err(ManifestError::DuplicateKey(k.to_string()));
                }
                version = Some(Version::parse(quoted(v, ln)?)?);
            }
            "class" => {
                if class.is_some() {
                    return Err(ManifestError::DuplicateKey(k.to_string()));
                }
                class = Some(class_of(quoted(v, ln)?)?);
            }
            "abi" => {
                if abi.is_some() {
                    return Err(ManifestError::DuplicateKey(k.to_string()));
                }
                let s = quoted(v, ln)?;
                if s != SUPPORTED_ABI && s != ABI_DATEIZWECK {
                    return Err(ManifestError::BadAbi);
                }
                abi = Some(s.to_string());
            }
            "capabilities" => {
                if capabilities.is_some() {
                    return Err(ManifestError::DuplicateKey(k.to_string()));
                }
                let list = string_list(v, ln)?;
                for c in &list {
                    if !valid_capability(c) {
                        return Err(ManifestError::BadCapability(c.clone()));
                    }
                }
                capabilities = Some(list);
            }
            "einstieg" => {
                if einstieg.is_some() {
                    return Err(ManifestError::DuplicateKey(k.to_string()));
                }
                let s = quoted(v, ln)?;
                if !valid_path(s) {
                    return Err(ManifestError::BadPath(s.to_string()));
                }
                einstieg = Some(s.to_string());
            }
            other => return Err(ManifestError::UnknownKey(other.to_string())),
        }
    }
    // moeglichst offenen Block am Dateiende schliessen.
    if let Some(b) = cur.take() {
        dateien.push(b.finish()?);
    }

    let abi = abi.ok_or(ManifestError::MissingField("abi"))?;
    let ist_v2 = abi == ABI_DATEIZWECK;

    // Strenge ABI-Trennung: Zweck-Felder kennt nur `ross/2` — was das Grund-ABI
    // nicht interpretiert, darf nicht stillschweigend mitlaufen (V1).
    if !ist_v2 && (einstieg.is_some() || !dateien.is_empty()) {
        return Err(ManifestError::FeldNichtInAbi("datei"));
    }
    if ist_v2 {
        if einstieg.is_none() {
            return Err(ManifestError::MissingField("einstieg"));
        }
        if dateien.is_empty() {
            return Err(ManifestError::KeineDatei);
        }
    }
    // Dasselbe Ziel zweimal deklarieren ist immer ein Fehler.
    for i in 0..dateien.len() {
        for j in 0..i {
            if dateien[i].pfad == dateien[j].pfad {
                return Err(ManifestError::DoppelterPfad(dateien[i].pfad.clone()));
            }
        }
    }

    Ok(Manifest {
        name: name.ok_or(ManifestError::MissingField("name"))?,
        version: version.ok_or(ManifestError::MissingField("version"))?,
        class: class.ok_or(ManifestError::MissingField("class"))?,
        abi,
        capabilities: capabilities.unwrap_or_default(),
        einstieg,
        dateien,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str =
        "name = \"shell.ross\"\nversion = \"1.0.0\"\nclass = \"system\"\nabi = \"ross/1\"\n";

    /// Ein gueltiges `ross/2`-Manifest: Einstieg + ein Asset.
    const V2: &str = "name = \"spiele.raider\"\nversion = \"0.2.1\"\nclass = \"optional\"\nabi = \"ross/2\"\ncapabilities = [\"display\", \"audio\"]\neinstieg = \"raider.rex\"\n\n[[datei]]\npfad = \"raider.rex\"\nzweck = \"einstieg\"\n\n[[datei]]\npfad = \"daten/held.png\"\nzweck = \"ressource\"\n";

    #[test]
    fn minimal_manifest() {
        let m = parse(MINIMAL).expect("parsen");
        assert_eq!(m.class, Class::System);
        assert_eq!(
            m.version,
            Version {
                major: 1,
                minor: 0,
                patch: 0
            }
        );
        assert!(m.capabilities.is_empty());
        // Grund-ABI traegt keine Datei-Semantik.
        assert_eq!(m.einstieg, None);
        assert!(m.dateien.is_empty());
    }

    #[test]
    fn kommentare_und_caps() {
        let m = parse(
            "# Ross Modul\nname = \"game.raider\"\nversion = \"0.2.1\"\nclass = \"optional\"\nabi = \"ross/1\"\ncapabilities = [\"display\", \"audio\", \"ai.inference\"]\n",
        )
        .expect("parsen");
        assert_eq!(m.class, Class::Optional);
        assert_eq!(m.capabilities.len(), 3);
        assert_eq!(m.capabilities[2], "ai.inference");
    }

    #[test]
    fn unbekannte_schluessel_verboten() {
        // fehlendes Pflichtfeld -> MissingField
        let e =
            parse("name = \"shell.ross\"\nversion = \"1.0.0\"\nabi = \"ross/1\"\n").unwrap_err();
        assert!(matches!(e, ManifestError::MissingField("class")), "{e:?}");
        // unbekannter Schluessel -> UnknownKey (Strenge: was wir nicht
        // interpretieren, darf nie Vertrauen beeinflussen)
        let e = parse(&format!("{MINIMAL}get_ueberall_macht = \"ja\"\n")).unwrap_err();
        assert!(matches!(e, ManifestError::UnknownKey(_)), "{e:?}");
    }

    #[test]
    fn fremdes_abi_abgelehnt() {
        // ross/2 ist seit M12 gueltig; ein echtes Fremd-ABI bleibt abgelehnt.
        let bad = "name = \"a.b\"\nversion = \"1.0.0\"\nclass = \"optional\"\nabi = \"ross/3\"\n";
        assert_eq!(parse(bad).unwrap_err(), ManifestError::BadAbi);
    }

    #[test]
    fn namen_und_version_strikt() {
        assert_eq!(
            parse(
                "name = \"shell\"\nversion = \"1.0.0\"\nclass = \"optional\"\nabi = \"ross/1\"\n"
            )
            .unwrap_err(),
            ManifestError::BadName
        );
        assert_eq!(
            parse("name = \"Shell.Ross\"\nversion = \"1.0.0\"\nclass = \"optional\"\nabi = \"ross/1\"\n").unwrap_err(),
            ManifestError::BadName
        );
        assert_eq!(
            parse("name = \"a.b\"\nversion = \"01.0.0\"\nclass = \"optional\"\nabi = \"ross/1\"\n")
                .unwrap_err(),
            ManifestError::BadVersion
        );
        assert_eq!(
            parse("name = \"a.b\"\nversion = \"1.0\"\nclass = \"optional\"\nabi = \"ross/1\"\n")
                .unwrap_err(),
            ManifestError::BadVersion
        );
    }

    #[test]
    fn doppelte_felder_und_cap_syntax() {
        let dup = format!("{MINIMAL}name = \"and.ders\"\n");
        assert!(matches!(
            parse(&dup).unwrap_err(),
            ManifestError::DuplicateKey(_)
        ));
        let bad_cap = "name = \"a.b\"\nversion = \"1.0.0\"\nclass = \"optional\"\nabi = \"ross/1\"\ncapabilities = [\"Mit Leerzeichen\"]\n";
        assert!(matches!(
            parse(bad_cap).unwrap_err(),
            ManifestError::BadCapability(_)
        ));
    }

    #[test]
    fn ross2_minimal() {
        let m = parse(V2).expect("parsen");
        assert_eq!(m.abi, ABI_DATEIZWECK);
        assert_eq!(m.einstieg.as_deref(), Some("raider.rex"));
        assert_eq!(m.dateien.len(), 2);
        assert_eq!(m.dateien[0].zweck, Dateizweck::Einstieg);
        assert_eq!(m.dateien[0].sha256, None);
        assert_eq!(m.dateien[1].pfad, "daten/held.png");
        assert_eq!(m.dateien[1].zweck, Dateizweck::Ressource);
    }

    #[test]
    fn ross2_sha256_wird_erkannt() {
        let hash = "a".repeat(64);
        let m = format!(
            "name = \"a.b\"\nversion = \"1.0.0\"\nclass = \"optional\"\nabi = \"ross/2\"\neinstieg = \"x.rex\"\n\n[[datei]]\npfad = \"x.rex\"\nzweck = \"einstieg\"\nsha256 = \"{hash}\"\n"
        );
        let manifest = parse(&m).expect("parsen");
        assert_eq!(manifest.dateien[0].sha256.as_deref(), Some(hash.as_str()));
    }

    #[test]
    fn ross2_ohne_einstieg_oder_dateien() {
        let ohne_einstieg =
            "name = \"a.b\"\nversion = \"1.0.0\"\nclass = \"optional\"\nabi = \"ross/2\"\n\n[[datei]]\npfad = \"x.rex\"\nzweck = \"einstieg\"\n";
        assert!(matches!(
            parse(ohne_einstieg).unwrap_err(),
            ManifestError::MissingField("einstieg")
        ));
        let ohne_datei =
            "name = \"a.b\"\nversion = \"1.0.0\"\nclass = \"optional\"\nabi = \"ross/2\"\neinstieg = \"x.rex\"\n";
        assert_eq!(parse(ohne_datei).unwrap_err(), ManifestError::KeineDatei);
    }

    #[test]
    fn ross2_strenge_fehlerfaelle() {
        let base = "name = \"a.b\"\nversion = \"1.0.0\"\nclass = \"optional\"\nabi = \"ross/2\"\neinstieg = \"x.rex\"\n";
        // unbekannter Zweck
        let unbekannt = format!("{base}\n[[datei]]\npfad = \"x.rex\"\nzweck = \"wunderwaffe\"\n");
        assert!(matches!(
            parse(&unbekannt).unwrap_err(),
            ManifestError::BadZweck(_)
        ));
        // Block ohne pfad
        let ohne_pf = format!("{base}\n[[datei]]\nzweck = \"einstieg\"\n");
        assert!(matches!(
            parse(&ohne_pf).unwrap_err(),
            ManifestError::MissingDateiField("pfad")
        ));
        // Block ohne zweck
        let ohne_zw = format!("{base}\n[[datei]]\npfad = \"x.rex\"\n");
        assert!(matches!(
            parse(&ohne_zw).unwrap_err(),
            ManifestError::MissingDateiField("zweck")
        ));
        // bad hash (kurz / Grossbuchstaben)
        let hash = format!(
            "{base}\n[[datei]]\npfad = \"x.rex\"\nzweck = \"einstieg\"\nsha256 = \"ABC\"\n"
        );
        assert!(matches!(
            parse(&hash).unwrap_err(),
            ManifestError::BadHash(_)
        ));
        // Pfad flieht aus dem Paket (..)
        let traversal = format!("{base}\n[[datei]]\npfad = \"../evil\"\nzweck = \"daten\"\n");
        assert!(matches!(
            parse(&traversal).unwrap_err(),
            ManifestError::BadPath(_)
        ));
        // doppelter Pfad
        let dup = format!(
            "{base}\n[[datei]]\npfad = \"x.rex\"\nzweck = \"einstieg\"\n\n[[datei]]\npfad = \"x.rex\"\nzweck = \"daten\"\n"
        );
        assert!(matches!(
            parse(&dup).unwrap_err(),
            ManifestError::DoppelterPfad(_)
        ));
    }

    #[test]
    fn zweckfelder_nur_in_ross2() {
        // Ein Grund-ABI (`ross/1`) darf keine Zweck-Felder tragen: was es nicht
        // interpretiert, laeuft nicht still mit.
        let v1_mit_einstieg =
            "name = \"a.b\"\nversion = \"1.0.0\"\nclass = \"optional\"\nabi = \"ross/1\"\neinstieg = \"x.rex\"\n";
        assert_eq!(
            parse(v1_mit_einstieg).unwrap_err(),
            ManifestError::FeldNichtInAbi("datei")
        );
        let v1_mit_datei = "name = \"a.b\"\nversion = \"1.0.0\"\nclass = \"optional\"\nabi = \"ross/1\"\n\n[[datei]]\npfad = \"x.rex\"\nzweck = \"einstieg\"\n";
        assert_eq!(
            parse(v1_mit_datei).unwrap_err(),
            ManifestError::FeldNichtInAbi("datei")
        );
    }

    #[test]
    fn top_level_nach_datei_ist_unbekannt() {
        // Nach dem ersten [[datei]]-Header sind nur Blockfelder erlaubt; ein
        // Top-Level-Feld waere ein unbekannter Block-Schluessel (TOML-Sitte).
        let m = "name = \"a.b\"\nversion = \"1.0.0\"\nclass = \"optional\"\nabi = \"ross/2\"\neinstieg = \"x.rex\"\n\n[[datei]]\npfad = \"x.rex\"\nzweck = \"einstieg\"\ncapabilities = []\n";
        assert!(matches!(
            parse(m).unwrap_err(),
            ManifestError::UnknownKey(_)
        ));
    }
}
