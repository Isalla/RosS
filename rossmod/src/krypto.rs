//! Die echten Krypto-Erfüller (M13-3, S-1): SHA-256 als `Digester`, Ed25519
//! als `Signer`/`SignatureVerifier` — auf den austauschbaren Traits aus
//! [`crate::container`].
//!
//! Bis hierhin lief das Paketwesen gegen ein Toy-Backend, das *nur* in Tests
//! existierte. Dieses Modul tauscht **ausschließlich die Krypto-Wurzel** aus:
//! die Trait-Grenze, das Container-Layout und die Signaturkette bleiben
//! unverändert. Die Implementierungen dunstet nach [`rosslib::sha`] und
//! [`rosslib::ed25519`] (M13-1/M13-2) — handimplementiert, `no_std`, kein
//! `unsafe`.
//!
//! # hash-then-sign
//!
//! Der Container-Fluss übergibt dem Signer einen 32-Byte-**Digest** (`sign`),
//! nicht die nackten Bytes. Ed25519 behandelt genau diese 32 Bytes als
//! Nachricht — das ist gültiges RFC-8032-Signieren über einer vorgegebenen
//! Nachricht, kein Doppel-Hashing. Der Prüfer rekonstruiert denselben Digest
//! und prüft die Signatur gegen ihn.

use crate::container::{Digester, SignatureVerifier, Signer};
use alloc::vec::Vec;
use rosslib::ed25519;

/// SHA-256 als Digest-Funktion des Containers ([`crate::container::Digester`]).
#[derive(Copy, Clone, Default, Debug)]
pub struct Sha256Digester;

impl Digester for Sha256Digester {
    fn digest(&self, data: &[u8]) -> [u8; 32] {
        rosslib::sha256(data)
    }
}

/// Ed25519-Signer: trägt den geheimen Samen, liefert den Public-Key als
/// `key_id` und signiert den übergebenen Digest (hash-then-sign).
#[derive(Clone, Debug)]
pub struct Ed25519Signer {
    secret: ed25519::SecretKey,
    public: ed25519::PublicKey,
}

impl Ed25519Signer {
    /// Leitet den Public-Key einmalig aus dem Samen ab.
    pub fn from_seed(secret: &ed25519::SecretKey) -> Ed25519Signer {
        Ed25519Signer {
            secret: *secret,
            public: ed25519::public_key(secret),
        }
    }

    /// Der 32-Byte-Public-Key (identisch zu `key_id`).
    pub fn public_key(&self) -> ed25519::PublicKey {
        self.public
    }
}

impl Signer for Ed25519Signer {
    fn key_id(&self) -> Vec<u8> {
        self.public.to_vec()
    }

    fn sign(&self, digest: &[u8; 32]) -> Vec<u8> {
        ed25519::sign(&self.secret, digest).to_vec()
    }
}

/// Ed25519-Prüfer. Prüft *rein kryptografisch*: Signatur, Public-Key
/// (`key_id`) und Digest müssen zusammenpassen. Ob dem Public-Key überhaupt
/// vertraut wird, entscheidet die Verlegerliste (§15) — nicht dieses Backend.
#[derive(Copy, Clone, Default, Debug)]
pub struct Ed25519Verifier;

impl SignatureVerifier for Ed25519Verifier {
    fn verify(&self, key_id: &[u8], digest: &[u8; 32], sig: &[u8]) -> bool {
        // fail-closed: Public-Key muss genau 32 Byte, Signatur genau 64 Byte
        // sein — sonst ist nichts zu prüfen.
        let Ok(public): Result<ed25519::PublicKey, _> = key_id.try_into() else {
            return false;
        };
        let Ok(signature): Result<ed25519::Signature, _> = sig.try_into() else {
            return false;
        };
        ed25519::verify(&public, digest, &signature)
    }
}

/// Produktions-Vertrauensanker: prüft **zwei** Dinge — der `key_id` muss in
/// der Liste beglaubigter Public Keys stehen, **und** die Signatur muss echte
/// Ed25519-Krypto bestehen. Ein kryptografisch gültiges Paar eines
/// Unbekannt-Schlüssels wird trotzdem verworfen (§13-Tor M13 Punkt 5:
/// Prüfung ≠ Beglaubigung). Für Pfade, die die `Verlegerliste` von
/// `rosspaket` nicht durchlaufen (z. B. A/B-Depot im Kernel).
#[derive(Clone, Debug)]
pub struct BeglaubigterVerifizierer {
    vertrauenswuerdig: Vec<ed25519::PublicKey>,
}

impl BeglaubigterVerifizierer {
    /// Anker aus einer Liste beglaubigter Public Keys.
    pub fn neu(schluessel: Vec<ed25519::PublicKey>) -> BeglaubigterVerifizierer {
        BeglaubigterVerifizierer {
            vertrauenswuerdig: schluessel,
        }
    }

    /// Ein einzelner beglaubigter Verleger (der häufigste Fall).
    pub fn ein_verleger(schluessel: ed25519::PublicKey) -> BeglaubigterVerifizierer {
        BeglaubigterVerifizierer {
            vertrauenswuerdig: alloc::vec![schluessel],
        }
    }
}

impl SignatureVerifier for BeglaubigterVerifizierer {
    fn verify(&self, key_id: &[u8], digest: &[u8; 32], sig: &[u8]) -> bool {
        // Erst Beglaubigung (Ist der Schluessel uns bekannt?), dann Krypto.
        if !self
            .vertrauenswuerdig
            .iter()
            .any(|k| k.as_slice() == key_id)
        {
            return false;
        }
        Ed25519Verifier.verify(key_id, digest, sig)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::{ContainerError, Entry, Package};

    // RFC 8032 §7.1 Seeds (aus M13-2) — hier als echte Verleger-Samen.
    const SAAMEN_A: [u8; 32] = [
        0x9d, 0x61, 0xb1, 0x9d, 0xef, 0xfd, 0x5a, 0x60, 0xba, 0x84, 0x4a, 0xf4, 0x92, 0xec, 0x2c,
        0xc4, 0x44, 0x49, 0xc5, 0x69, 0x7b, 0x32, 0x69, 0x19, 0x70, 0x3b, 0xac, 0x03, 0x1c, 0xae,
        0x7f, 0x60,
    ];
    const SAAMEN_B: [u8; 32] = [
        0x4c, 0xcd, 0x08, 0x9b, 0x28, 0xff, 0x96, 0xda, 0x9d, 0xb6, 0xc3, 0x46, 0xec, 0x11, 0x4e,
        0x0f, 0x5b, 0x8a, 0x31, 0x9f, 0x35, 0xab, 0xa6, 0x24, 0xda, 0x8c, 0xf6, 0xed, 0x4f, 0xb8,
        0xa6, 0xfb,
    ];

    fn packen(signer: &Ed25519Signer) -> Vec<u8> {
        let entries = vec![Entry {
            path: b"bin/main".to_vec(),
            data: b"halde wos".to_vec(),
        }];
        Package {
            manifest: b"demo-paket",
            entries,
        }
        .pack(&Sha256Digester, signer)
        .expect("pack")
    }

    #[test]
    fn echter_umlauf_pack_und_verifikation() {
        let signer = Ed25519Signer::from_seed(&SAAMEN_A);
        let buf = packen(&signer);
        assert_eq!(
            Package::verify_signature(&buf, &Ed25519Verifier, &Sha256Digester),
            Ok(())
        );
    }

    #[test]
    fn bitflip_im_signierten_bereich_wird_verworfen() {
        let signer = Ed25519Signer::from_seed(&SAAMEN_A);
        let mut buf = packen(&signer);
        // Ein Bit im Manifest-Inhalt drehen (Struktur bleibt gültig, nur der
        // Digest über den signierten Bereich kippt).
        buf[8] ^= 0x01;
        assert_eq!(
            Package::verify_signature(&buf, &Ed25519Verifier, &Sha256Digester),
            Err(ContainerError::SignatureInvalid)
        );
    }

    #[test]
    fn signierte_daten_passen_nicht_zum_fremden_schluessel() {
        let signer_a = Ed25519Signer::from_seed(&SAAMEN_A);
        let buf = packen(&signer_a);
        // Ed25519: key_id = 32 Byte, sig = 64 Byte. Der Block ist
        // [u16 idlen][id(32)][sig(64)], also id_start = len - 64 - 32.
        let signer_b = Ed25519Signer::from_seed(&SAAMEN_B);
        let mut tampered = buf.clone();
        let id_start = tampered.len() - 64 - 32;
        tampered[id_start..id_start + 32].copy_from_slice(&signer_b.public_key());
        assert_eq!(
            Package::verify_signature(&tampered, &Ed25519Verifier, &Sha256Digester),
            Err(ContainerError::SignatureInvalid)
        );
    }

    #[test]
    fn unformige_key_id_oder_sig_ist_fail_closed() {
        let d = [0u8; 32];
        // Public-Key != 32 Byte ⇒ false, egal was drin steht.
        assert!(!Ed25519Verifier.verify(b"kurz", &d, &[0u8; 64]));
        // Signatur != 64 Byte ⇒ false.
        let signer = Ed25519Signer::from_seed(&SAAMEN_A);
        assert!(!Ed25519Verifier.verify(&signer.public_key(), &d, &[0u8; 63]));
    }

    #[test]
    fn beglaubigter_verifizierer_trennt_pruefung_von_beglaubigung() {
        let signer = Ed25519Signer::from_seed(&SAAMEN_A);
        let fremder = Ed25519Signer::from_seed(&SAAMEN_B);
        let digest = rosslib::sha256(b"kernel");
        let sig = signer.sign(&digest);

        // Beglaubigt (Schluessel A in der Liste) UND kryptografisch gueltig.
        let anker = BeglaubigterVerifizierer::ein_verleger(signer.public_key());
        assert!(anker.verify(&signer.public_key(), &digest, &sig));

        // Punkt 5: kryptografisch gueltige Signatur, aber Schluessel B steht
        // nicht auf der Liste ⇒ Beglaubigung fehlt ⇒ ablehnen.
        let sig_b = fremder.sign(&digest);
        assert!(
            !anker.verify(&fremder.public_key(), &digest, &sig_b),
            "gueltige Signatur eines Unbekannt-Schluessels muss abgewiesen werden"
        );

        // Leerer Anker vertraut niemandem, auch A nicht.
        let leer = BeglaubigterVerifizierer::neu(Vec::new());
        assert!(!leer.verify(&signer.public_key(), &digest, &sig));
    }
}
