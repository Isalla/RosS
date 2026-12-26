//! Signierte A/B-Updates (§8/§15): ein Update-Paket ist ein normaler
//! `.rpp`-Container, dessen Manifest die Update-Felder traegt. Die Maschine
//! hier entscheidet ueber Staging (auf den inaktiven Slot), Aktivierung,
//! Bestaetigung nach erfolgreichem Start und automatischen Rueckfall —
//! plus Anti-Rollback: einmal bestaetigte Nonces kehren nie zurueck.
//!
//! Der gefaehrlichste Bug bei Update-Systemen ist der Zustand ohne Ausweg:
//! diese Maschine hat keinen. Aktivierung braucht einen bestaetigten guten
//! Slot; ein Absturz dreht zurueck; ein Bestaetigter Stand wird nie
//! unterschritten.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::container::{Digester, Package, SignatureVerifier};
use crate::manifest::Version;
use crate::update::Target::{Kernel, Module};
use rosslib::{deinstallierbar, Bootset, Deinstall, Slot};

#[derive(PartialEq, Eq, Debug, Clone)]
pub enum Target {
    Kernel,
    /// Modulname (reverse-dotted, Manifest-Regeln gelten).
    Module(String),
}

/// Update-Deskriptor: was, welche Fassung, welcher Anti-Rollback-Zaehler.
#[derive(PartialEq, Eq, Debug)]
pub struct UpdateManifest {
    pub target: Target,
    pub version: Version,
    /// Monoton steigend; ein zurueckgezogenes Update wird ueber eine hoehere
    /// Nonce ersetzt, je niedrigere wird nie wieder installiert.
    pub nonce: u64,
}

#[derive(PartialEq, Eq, Debug)]
pub enum UpdateError {
    MissingField(&'static str),
    UnknownKey(String),
    BadSyntax {
        line: usize,
    },
    BadTarget,
    BadVersion,
    BadNonce,
    /// Container nicht lesbar oder Signatur kaputt — kein Staging, kein Grund.
    Package(crate::container::ContainerError),
    /// Nonce <= bestaetigter Boden: Rollback-Angriff oder alter Abfall.
    AntiRollback,
    /// Gleiche Version wie die aktive — Staging waere sinnlos (und verdeckt
    /// Installfehler). Neue Fassung braucht neue Nonce, also echten Grund.
    Noop,
    /// Kein Platz/kein Ziel: z. B. Modul-Update ohne registriertes Modul.
    NoSuchTarget,
    /// Maschine laeuft schon (staged/aktiviert wartet auf Entscheid).
    Busy,
}

fn quoted(v: &str, line: usize) -> Result<&str, UpdateError> {
    let b = v.as_bytes();
    if b.len() >= 2 && b[0] == b'"' && b[b.len() - 1] == b'"' && !v[1..v.len() - 1].contains('"') {
        Ok(&v[1..v.len() - 1])
    } else {
        Err(UpdateError::BadSyntax { line })
    }
}

/// Strenger Parser wie beim Modul-Manifest: unbekannter Schluessel -> Fehler.
pub fn parse_descriptor(input: &str) -> Result<UpdateManifest, UpdateError> {
    let mut target: Option<Target> = None;
    let mut version: Option<Version> = None;
    let mut nonce: Option<u64> = None;
    for (i, raw) in input.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (k, v) = line
            .split_once('=')
            .ok_or(UpdateError::BadSyntax { line: i + 1 })?;
        let k = k.trim();
        let v = v.trim();
        let ln = i + 1;
        match k {
            "target" => {
                if target.is_some() {
                    return Err(UpdateError::UnknownKey("target".to_string()));
                }
                let s = quoted(v, ln)?;
                target = Some(if s == "kernel" {
                    Kernel
                } else if crate::manifest::valid_name(s) {
                    Module(s.to_string())
                } else {
                    return Err(UpdateError::BadTarget);
                });
            }
            "version" => {
                if version.is_some() {
                    return Err(UpdateError::UnknownKey("version".to_string()));
                }
                version =
                    Some(Version::parse(quoted(v, ln)?).map_err(|_| UpdateError::BadVersion)?);
            }
            "nonce" => {
                if nonce.is_some() {
                    return Err(UpdateError::UnknownKey("nonce".to_string()));
                }
                if v.is_empty() || v.len() > 20 || !v.bytes().all(|c| c.is_ascii_digit()) {
                    return Err(UpdateError::BadNonce);
                }
                nonce = Some(v.parse().map_err(|_| UpdateError::BadNonce)?);
            }
            other => return Err(UpdateError::UnknownKey(other.to_string())),
        }
    }
    Ok(UpdateManifest {
        target: target.ok_or(UpdateError::MissingField("target"))?,
        version: version.ok_or(UpdateError::MissingField("version"))?,
        nonce: nonce.ok_or(UpdateError::MissingField("nonce"))?,
    })
}

/// Was auf dem inaktiven Slot wartet.
#[derive(PartialEq, Eq, Debug)]
pub struct Staged {
    pub slot: Slot,
    pub manifest: UpdateManifest,
    /// Digest-Pruefung war bei Stage-Zeit gueltig; spaeter nur nochlesbar.
    pub digest: [u8; 32],
}

/// Die Maschine. Der Broker fuehrt eine davon (Target Kernel), Modul-Updates
/// nutzen dieselbe Regel pro Modul.
#[derive(Debug)]
pub struct Updater {
    pub boot: Bootset,
    /// Bestaetigte Nicht-Unterschreit-Bar pro Ziel (Anti-Rollback-Boden).
    floors: Vec<(Target, u64)>,
    staged: Option<Staged>,
    /// Aktiviert, aber noch nicht bestaetigt (Boot-Versuch laeuft).
    pending: Option<UpdateManifest>,
    /// Verbleibende Boot-Versuche fuer pending; 0 -> Rueckfall.
    attempts: u8,
    /// Aktive Fassung je Ziel — fuer Noop-Pruefung.
    current: Vec<(Target, Version)>,
}

const BOOT_ATTEMPTS: u8 = 3;

impl Updater {
    pub fn new(boot: Bootset) -> Updater {
        Updater {
            boot,
            floors: Vec::new(),
            staged: None,
            pending: None,
            attempts: 0,
            current: Vec::new(),
        }
    }

    /// Stand eines Moduls registrieren (Installation folgt derselben Regel).
    pub fn set_current(&mut self, target: Target, version: Version) {
        match self.current.iter_mut().find(|(t, _)| *t == target) {
            Some(slot) => slot.1 = version,
            None => self.current.push((target, version)),
        }
    }

    pub fn floor(&self, target: &Target) -> u64 {
        self.floors
            .iter()
            .find(|(t, _)| t == target)
            .map(|(_, n)| *n)
            .unwrap_or(0)
    }

    /// Signiertes Update-Paket auf den inaktiven Slot legen. Pruefreihenfolge
    /// ist Sicherheitsentscheidung: erst Signatur (teuer, aber bindend),
    /// dann Struktur, dann Anti-Rollback, dann Sinnhaftigkeit.
    pub fn stage(
        &mut self,
        pkg: &[u8],
        verifier: &dyn SignatureVerifier,
        digester: &dyn Digester,
    ) -> Result<(), UpdateError> {
        if self.staged.is_some() || self.pending.is_some() {
            return Err(UpdateError::Busy);
        }
        Package::verify_signature(pkg, verifier, digester).map_err(UpdateError::Package)?;
        let contents = Package::inspect(pkg).map_err(UpdateError::Package)?;
        let manifest_str = core::str::from_utf8(&contents.manifest).map_err(|_| {
            UpdateError::Package(crate::container::ContainerError::BadField("manifest_utf8"))
        })?;
        let m = parse_descriptor(manifest_str)?;
        if m.nonce <= self.floor(&m.target) {
            return Err(UpdateError::AntiRollback);
        }
        if let Some((_, v)) = self.current.iter().find(|(t, _)| *t == m.target) {
            if *v == m.version {
                return Err(UpdateError::Noop);
            }
        } else if matches!(m.target, Module(_)) {
            // Modul-Update ohne gemeldete aktive Fassung: Ziel unbekannt.
            return Err(UpdateError::NoSuchTarget);
        }
        let digest = digester.digest(pkg);
        self.staged = Some(Staged {
            slot: self.boot.inactive(),
            manifest: m,
            digest,
        });
        Ok(())
    }

    /// Atomarer Wechsel auf den gestageden Slot. Ab jetzt gilt: erst der
    /// erfolgreiche Start bestaetigt; biszaehlt der Rueckfall.
    pub fn activate(&mut self) -> Result<Slot, UpdateError> {
        let s = self.staged.take().ok_or(UpdateError::NoSuchTarget)?;
        self.boot.active = s.slot;
        self.pending = Some(s.manifest);
        self.attempts = BOOT_ATTEMPTS;
        Ok(s.slot)
    }

    /// Kernel (oder Modul) ist erfolgreich hochgekommen und wurde als gut
    /// befunden: Boden anheben, Rueckfall-Puffer entfaellen.
    pub fn confirm(&mut self) {
        if let Some(m) = self.pending.take() {
            self.attempts = 0;
            self.boot.good = self.boot.active;
            match self.floors.iter_mut().find(|(t, _)| *t == m.target) {
                Some(f) => f.1 = f.1.max(m.nonce),
                None => self.floors.push((m.target.clone(), m.nonce)),
            }
            if let Some((_, v)) = self.current.iter_mut().find(|(t, _)| *t == m.target) {
                v.clone_from(&m.version);
            } else {
                self.current.push((m.target, m.version));
            }
        }
    }

    /// Boot-Versuch auf der neuen Fassung ist fehlgeschlagen. Bei erschöpften
    /// Versuchen: zurueck auf den guten Slot — pending ohne Bestaetigung
    /// hebt den Anti-Rollback-Boden NIEMALS an (der Angreifer ist gebremst,
    /// das kaputte Update kann mit hoeherer Nonce nachgeschoben werden).
    pub fn boot_failed(&mut self) -> bool {
        if self.pending.is_none() {
            return false;
        }
        self.attempts = self.attempts.saturating_sub(1);
        if self.attempts == 0 {
            self.pending = None;
            self.boot.active = self.boot.good;
            true
        } else {
            false
        }
    }

    /// Der Boot-Pfad ruft das vor jedem Start auf: wenn ein unbeentaetigter
    /// Aktivierungsversuch offen ist und keine Versuche mehr bleiben, ist der
    /// gute Slot zu laden (Crash-Off-Simulation).
    pub fn force_fallback_if_exhausted(&mut self) -> bool {
        if self.pending.is_some() && self.attempts == 0 {
            self.pending = None;
            self.boot.active = self.boot.good;
            true
        } else {
            false
        }
    }

    /// Deinstallation nur fuer Module mit Klasse; Kernel bleibt geschuetzt.
    pub fn uninstall_module(
        &mut self,
        name: &str,
        class: rosslib::Class,
    ) -> Result<(), UpdateError> {
        match deinstallierbar(class, false) {
            Deinstall::RefusedProtected => Err(UpdateError::NoSuchTarget),
            _ => {
                let t = Target::Module(String::from(name));
                self.current.retain(|(x, _)| *x != t);
                // Floor bleibt: auch ein deinstalliertes Modul faellt nicht
                // hinter seine letzte bestaetigte Nonce zurueck.
                Ok(())
            }
        }
    }

    pub fn staged(&self) -> Option<&Staged> {
        self.staged.as_ref()
    }
    pub fn pending(&self) -> Option<&UpdateManifest> {
        self.pending.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::{ContainerError, Entry, Signer};

    // Toy-Krypto nur fuer Tests (wie im Container-Modul): FNV + Identitaet.
    struct Toy;
    fn fnv(data: &[u8]) -> [u8; 32] {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for &b in data {
            h ^= b as u64;
            h = h.wrapping_mul(0x1000_0000_01b3);
        }
        let mut out = [0u8; 32];
        out[..8].copy_from_slice(&h.to_le_bytes());
        out
    }
    impl Digester for Toy {
        fn digest(&self, data: &[u8]) -> [u8; 32] {
            fnv(data)
        }
    }
    struct ToySigner;
    impl Signer for ToySigner {
        fn key_id(&self) -> Vec<u8> {
            b"rossbuild".to_vec()
        }
        fn sign(&self, digest: &[u8; 32]) -> Vec<u8> {
            digest.to_vec()
        }
    }
    struct ToyVerifier;
    impl SignatureVerifier for ToyVerifier {
        fn verify(&self, key_id: &[u8], digest: &[u8; 32], sig: &[u8]) -> bool {
            key_id == b"rossbuild" && sig == digest
        }
    }

    fn kernel_pkg(version: &str, nonce: u64) -> Vec<u8> {
        let manifest =
            alloc::format!("target = \"kernel\"\nversion = \"{version}\"\nnonce = {nonce}\n");
        let p = Package {
            manifest: manifest.as_bytes(),
            entries: alloc::vec![Entry {
                path: b"kernel.efi".to_vec(),
                data: b"xyz".to_vec()
            }],
        };
        p.pack(&Toy, &ToySigner).expect("pack")
    }

    fn updater() -> Updater {
        Updater::new(Bootset {
            active: Slot::A,
            good: Slot::A,
        })
    }

    #[test]
    fn descriptor_strikt_wie_manifest() {
        let m = parse_descriptor("target = \"kernel\"\nversion = \"0.2.0\"\nnonce = 7\n").unwrap();
        assert_eq!(m.target, Kernel);
        assert_eq!(m.nonce, 7);
        let m =
            parse_descriptor("target = \"shell.ross\"\nversion = \"1.0.0\"\nnonce = 1\n").unwrap();
        assert_eq!(m.target, Module("shell.ross".into()));
        assert!(matches!(
            parse_descriptor("target = \"kernel\"\nversion = \"1.0\"\nnonce = 1\n"),
            Err(UpdateError::BadVersion)
        ));
        assert!(matches!(
            parse_descriptor("target = \"kernel\"\nversion = \"1.0.0\"\n"),
            Err(UpdateError::MissingField("nonce"))
        ));
        assert!(matches!(
            parse_descriptor(
                "target = \"kernel\"\nversion = \"1.0.0\"\nnonce = 1\nueberall_macht = 9\n"
            ),
            Err(UpdateError::UnknownKey(_))
        ));
        assert!(matches!(
            parse_descriptor("target = \"Kernel\"\nversion = \"1.0.0\"\nnonce = 1\n"),
            Err(UpdateError::BadTarget)
        ));
    }

    #[test]
    fn hauptpfad_stage_aktiviere_bestaetige() {
        let mut u = updater();
        u.set_current(
            Kernel,
            Version {
                major: 0,
                minor: 1,
                patch: 0,
            },
        );
        u.stage(&kernel_pkg("0.2.0", 1), &ToyVerifier, &Toy)
            .unwrap();
        assert_eq!(u.staged().unwrap().slot, Slot::B);
        assert_eq!(u.activate().unwrap(), Slot::B);
        assert_eq!(u.boot.active, Slot::B);
        u.confirm();
        assert_eq!(u.boot.good, Slot::B);
        assert_eq!(u.floor(&Kernel), 1);
    }

    #[test]
    fn crash_loop_faellt_selbst_zurueck_ohne_hilfe() {
        let mut u = updater();
        u.set_current(
            Kernel,
            Version {
                major: 0,
                minor: 1,
                patch: 0,
            },
        );
        u.stage(&kernel_pkg("0.2.0", 1), &ToyVerifier, &Toy)
            .unwrap();
        u.activate().unwrap();
        // Drei Versucheplatzen, erst dann Rueckfall — kein sofortiger Panic-Wechsel.
        assert!(!u.boot_failed());
        assert!(!u.boot_failed());
        assert!(u.boot_failed()); // Versuch 3: erschöpft
        assert_eq!(u.boot.active, Slot::A);
        assert!(u.pending().is_none());
        // Boden bleibt 0 — Nichts bestaetigt, Kaputtes darf mit neuer Nonce folgen.
        assert_eq!(u.floor(&Kernel), 0);
        u.stage(&kernel_pkg("0.3.0", 2), &ToyVerifier, &Toy)
            .unwrap();
    }

    #[test]
    fn anti_rollback_nach_bestaetigung() {
        let mut u = updater();
        u.set_current(
            Kernel,
            Version {
                major: 0,
                minor: 1,
                patch: 0,
            },
        );
        u.stage(&kernel_pkg("0.2.0", 5), &ToyVerifier, &Toy)
            .unwrap();
        u.activate().unwrap();
        u.confirm();
        // Angreifer schiebt die alte signierte 4 nach — gueltige Signatur!
        // (Neu verpackt, um einen beglaubigten aber zurueckgezogenen Stand
        // zu modellieren.)
        let manifest = "target = \"kernel\"\nversion = \"0.1.5\"\nnonce = 4\n";
        let p = Package {
            manifest: manifest.as_bytes(),
            entries: alloc::vec![Entry {
                path: b"kernel.efi".to_vec(),
                data: b"alt".to_vec()
            }],
        };
        let alt = p.pack(&Toy, &ToySigner).unwrap();
        assert_eq!(
            u.stage(&alt, &ToyVerifier, &Toy),
            Err(UpdateError::AntiRollback)
        );
        assert_eq!(
            u.stage(&kernel_pkg("0.9.0", 5), &ToyVerifier, &Toy),
            Err(UpdateError::AntiRollback)
        );
    }

    #[test]
    fn unsigned_und_kaputte_pakete_kommen_nicht_in_die_maschine() {
        let mut u = updater();
        let pkg = kernel_pkg("0.2.0", 1);
        let mut kaputt = pkg.clone();
        let pos = kaputt.windows(3).position(|w| w == b"xyz").unwrap();
        kaputt[pos] = b'X';
        assert!(matches!(
            u.stage(&kaputt, &ToyVerifier, &Toy),
            Err(UpdateError::Package(ContainerError::SignatureInvalid))
        ));
        assert!(u.stage(&pkg[..10], &ToyVerifier, &Toy).is_err());
        assert!(u.staged().is_none());
    }

    #[test]
    fn noop_und_fremdmodul_abgelehnt() {
        let mut u = updater();
        u.set_current(
            Kernel,
            Version {
                major: 0,
                minor: 2,
                patch: 0,
            },
        );
        let manifest = "target = \"kernel\"\nversion = \"0.2.0\"\nnonce = 3\n";
        let p = Package {
            manifest: manifest.as_bytes(),
            entries: alloc::vec![Entry {
                path: b"k".to_vec(),
                data: Vec::new()
            }],
        };
        assert_eq!(
            u.stage(&p.pack(&Toy, &ToySigner).unwrap(), &ToyVerifier, &Toy),
            Err(UpdateError::Noop)
        );
        // Modul-Update ohne gemeldetes Ziel: NoSuchTarget, kein Geister-Staging
        let m = "target = \"fremd.app\"\nversion = \"1.0.0\"\nnonce = 1\n";
        let p = Package {
            manifest: m.as_bytes(),
            entries: alloc::vec![Entry {
                path: b"k".to_vec(),
                data: Vec::new()
            }],
        };
        assert_eq!(
            u.stage(&p.pack(&Toy, &ToySigner).unwrap(), &ToyVerifier, &Toy),
            Err(UpdateError::NoSuchTarget)
        );
    }

    #[test]
    fn busy_waehrend_offener_activierung() {
        let mut u = updater();
        u.set_current(
            Kernel,
            Version {
                major: 0,
                minor: 1,
                patch: 0,
            },
        );
        u.stage(&kernel_pkg("0.2.0", 1), &ToyVerifier, &Toy)
            .unwrap();
        u.activate().unwrap();
        assert_eq!(
            u.stage(&kernel_pkg("0.3.0", 2), &ToyVerifier, &Toy),
            Err(UpdateError::Busy)
        );
    }

    #[test]
    fn kernel_nicht_deinstallierbar_modul_floor_bleibt() {
        let mut u = updater();
        assert_eq!(
            u.uninstall_module("x", rosslib::Class::Core),
            Err(UpdateError::NoSuchTarget)
        );
        u.set_current(
            Module("alt.app".into()),
            Version {
                major: 0,
                minor: 9,
                patch: 0,
            },
        );
        let manifest = "target = \"alt.app\"\nversion = \"1.0.0\"\nnonce = 9\n";
        let p = Package {
            manifest: manifest.as_bytes(),
            entries: alloc::vec![Entry {
                path: b"k".to_vec(),
                data: Vec::new()
            }],
        };
        u.stage(&p.pack(&Toy, &ToySigner).unwrap(), &ToyVerifier, &Toy)
            .unwrap();
        u.activate().unwrap();
        u.confirm();
        u.uninstall_module("alt.app", rosslib::Class::Optional)
            .unwrap();
        // Deinstalliert, aber der Boden bleibt: Wiedergeburt mit nonce 8 ist raus.
        let p = Package {
            manifest: b"target = \"alt.app\"\nversion = \"0.9.0\"\nnonce = 8\n",
            entries: alloc::vec![Entry {
                path: b"k".to_vec(),
                data: Vec::new()
            }],
        };
        u.set_current(
            Module("alt.app".into()),
            Version {
                major: 0,
                minor: 9,
                patch: 0,
            },
        );
        assert_eq!(
            u.stage(&p.pack(&Toy, &ToySigner).unwrap(), &ToyVerifier, &Toy),
            Err(UpdateError::AntiRollback)
        );
    }
}

// Abnahme M13-4: der A/B-Update-Pfad mit der ECHTEN Krypto-Wurzel. Die
// Toy-Tests oben bleiben als Fixture (Backend ist austauschbar); dieser
// Beweis zeigt, dass ein Kernel-Update nur mit echter Ed25519-Signatur durch
// `stage` kommt und Manipulation/Unbekannt-Schluessel fail-closed abfallen.
#[cfg(test)]
mod echter_krypto {
    use super::*;
    use crate::container::{ContainerError, Entry};
    use crate::krypto::{BeglaubigterVerifizierer, Ed25519Signer, Sha256Digester};

    // RFC 8032 §7.1 Samen.
    const SAAMEN: [u8; 32] = [
        0x9d, 0x61, 0xb1, 0x9d, 0xef, 0xfd, 0x5a, 0x60, 0xba, 0x84, 0x4a, 0xf4, 0x92, 0xec, 0x2c,
        0xc4, 0x44, 0x49, 0xc5, 0x69, 0x7b, 0x32, 0x69, 0x19, 0x70, 0x3b, 0xac, 0x03, 0x1c, 0xae,
        0x7f, 0x60,
    ];
    const SAAMEN_FREMD: [u8; 32] = [
        0x4c, 0xcd, 0x08, 0x9b, 0x28, 0xff, 0x96, 0xda, 0x9d, 0xb6, 0xc3, 0x46, 0xec, 0x11, 0x4e,
        0x0f, 0x5b, 0x8a, 0x31, 0x9f, 0x35, 0xab, 0xa6, 0x24, 0xda, 0x8c, 0xf6, 0xed, 0x4f, 0xb8,
        0xa6, 0xfb,
    ];

    fn echt_kernel_pkg(version: &str, nonce: u64, signer: &Ed25519Signer) -> Vec<u8> {
        let manifest =
            alloc::format!("target = \"kernel\"\nversion = \"{version}\"\nnonce = {nonce}\n");
        let p = Package {
            manifest: manifest.as_bytes(),
            entries: alloc::vec![Entry {
                path: b"kernel.efi".to_vec(),
                data: b"kernel-bytes".to_vec(),
            }],
        };
        p.pack(&Sha256Digester, signer).expect("pack")
    }

    #[test]
    fn kernel_update_nur_mit_echter_signatur() {
        let signer = Ed25519Signer::from_seed(&SAAMEN);
        let anker = BeglaubigterVerifizierer::ein_verleger(signer.public_key());
        let mut u = Updater::new(Bootset {
            active: Slot::A,
            good: Slot::A,
        });
        let pkg = echt_kernel_pkg("0.2.0", 1, &signer);
        u.stage(&pkg, &anker, &Sha256Digester)
            .expect("echtes Update staged");
        u.activate().expect("aktiviert");
    }

    #[test]
    fn manipulierte_bytes_fallen_fail_closed() {
        let signer = Ed25519Signer::from_seed(&SAAMEN);
        let anker = BeglaubigterVerifizierer::ein_verleger(signer.public_key());
        let mut u = Updater::new(Bootset {
            active: Slot::A,
            good: Slot::A,
        });
        let mut pkg = echt_kernel_pkg("0.2.0", 1, &signer);
        pkg[8] ^= 0x01; // Bit in der signierten Region
        assert!(matches!(
            u.stage(&pkg, &anker, &Sha256Digester),
            Err(UpdateError::Package(ContainerError::SignatureInvalid))
        ));
    }

    #[test]
    fn unknown_schluessel_trotz_gueltiger_signatur_abgelehnt() {
        // Signatur ist kryptografisch einwandfrei, aber vom fremden Samen —
        // der Anker kennt nur SAAMEN ⇒ Beglaubigung fehlt ⇒ Abweisung (§13 Pkt 5).
        let fremder = Ed25519Signer::from_seed(&SAAMEN_FREMD);
        let anker =
            BeglaubigterVerifizierer::ein_verleger(Ed25519Signer::from_seed(&SAAMEN).public_key());
        let mut u = Updater::new(Bootset {
            active: Slot::A,
            good: Slot::A,
        });
        let pkg = echt_kernel_pkg("0.2.0", 1, &fremder);
        assert!(matches!(
            u.stage(&pkg, &anker, &Sha256Digester),
            Err(UpdateError::Package(ContainerError::SignatureInvalid))
        ));
    }
}
