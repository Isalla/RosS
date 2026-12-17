//! Modul-Manifest (§15): strenger TOML-Ausschnitt, validiert VOR jeglicher
//! Aktivierung. Die Strenge ist Sicherheitsentscheidung: Unbekannte Schluessel
//! werden abgelehnt — ein Feld, das der Kernel nicht interpretiert, darf
//! niemals Vertrauen beeinflussen.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use rosslib::Class;

/// Das einzige ABI, das Ross M1 versteht (§15: Kompatibilitaet vor Aktivierung).
pub const SUPPORTED_ABI: &str = "ross/1";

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
    BadSyntax { line: usize },
    BadName,
    BadVersion,
    BadClass,
    BadAbi,
    BadCapability(String),
}

#[derive(PartialEq, Eq, Debug)]
pub struct Manifest {
    pub name: String,
    pub version: Version,
    pub class: Class,
    pub abi: String,
    pub capabilities: Vec<String>,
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
pub fn parse(input: &str) -> Result<Manifest, ManifestError> {
    let mut name: Option<String> = None;
    let mut version: Option<Version> = None;
    let mut class: Option<Class> = None;
    let mut abi: Option<String> = None;
    let mut capabilities: Option<Vec<String>> = None;

    for (i, raw) in input.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (k, v) = line
            .split_once('=')
            .ok_or(ManifestError::BadSyntax { line: i + 1 })?;
        let k = k.trim();
        let v = v.trim();
        let ln = i + 1;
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
                if s != SUPPORTED_ABI {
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
            other => return Err(ManifestError::UnknownKey(other.to_string())),
        }
    }

    Ok(Manifest {
        name: name.ok_or(ManifestError::MissingField("name"))?,
        version: version.ok_or(ManifestError::MissingField("version"))?,
        class: class.ok_or(ManifestError::MissingField("class"))?,
        abi: abi.ok_or(ManifestError::MissingField("abi"))?,
        capabilities: capabilities.unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str =
        "name = \"shell.ross\"\nversion = \"1.0.0\"\nclass = \"system\"\nabi = \"ross/1\"\n";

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
        let bad = "name = \"a.b\"\nversion = \"1.0.0\"\nclass = \"optional\"\nabi = \"ross/2\"\n";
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
}
