//! `.rpp`-Container (§15): Header + Manifest + Dateien + Signaturblock.
//!
//! Signatur über alles Vorherige — Manipulation an Manifest ODER Datei bricht
//! sie. Krypto ist über Traits gekapselt: Der Produktions-Backend (ed25519 +
//! BLAKE3) kommt, sobald die Crates freigegeben sind; die Format-Logik hier ist
//! backend-frei testbar. Vertrauensanker ist die Verleger-Signatur (§5/§15),
//! nie der Dateipfad.
//!
//! Layout (alles little-endian):
//! ```text
//! "RPP1" | manifest_len u32 | manifest | n_files u32 |
//!   [ path_len u16 | path | data_len u32 | data ]* |
//!   sig_block_len u32 | sig_block
//! sig_block = key_id_len u16 | key_id | sig
//! ```
//! Signiert wird der Bereich vom Anfang bis (ausschließlich) `sig_block_len`.

use alloc::vec::Vec;

/// Magie + Formatversion am Containeranfang.
pub const MAGIC: &[u8; 4] = b"RPP1";

/// Grenzen gegen böswillige Header (jeder Wert wird gegen die Pufferlänge
/// geprüft, diese Kappen nur gegen Wahnsinnige mit riesigen Bildern).
const MAX_MANIFEST: usize = 1 << 20; // 1 MiB
const MAX_FILES: usize = 10_000;
const MAX_SIG_BLOCK: usize = 4096;

#[derive(PartialEq, Eq, Debug)]
pub enum ContainerError {
    TooShort,
    BadMagic,
    BadField(&'static str),
    BadPath,
    TrailingBytes,
    NoSignature,
    SignatureInvalid,
}

/// Dateieintrag im Container: relativer, sicherer Pfad + Inhalt.
#[derive(PartialEq, Eq, Debug, Clone)]
pub struct Entry {
    pub path: Vec<u8>,
    pub data: Vec<u8>,
}

/// Pfadregeln (§5 read-only-Binary-Baum): nur relativ, nur druckbar ASCII,
/// kein `..`, kein `.`, kein führendes `/`, keine leeren Segmente,
/// höchstens 255 Byte.
fn path_ok(p: &[u8]) -> bool {
    if p.is_empty() || p.len() > 255 || p[0] == b'/' {
        return false;
    }
    p.iter().all(|c| c.is_ascii_graphic() || *c == b' ')
        && p.split(|c| *c == b'/')
            .all(|seg| seg != b".." && seg != b"." && !seg.is_empty())
}

fn take_u32(buf: &[u8], at: &mut usize) -> Result<usize, ContainerError> {
    let raw = buf
        .get(*at..at.checked_add(4).ok_or(ContainerError::TooShort)?)
        .ok_or(ContainerError::TooShort)?;
    *at += 4;
    Ok(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize)
}

fn take_bytes<'a>(buf: &'a [u8], at: &mut usize, n: usize) -> Result<&'a [u8], ContainerError> {
    let end = at.checked_add(n).ok_or(ContainerError::TooShort)?;
    let s = buf.get(*at..end).ok_or(ContainerError::TooShort)?;
    *at = end;
    Ok(s)
}

/// Wandert über den Header bis zum Anfang des sig_block_len-Felds.
/// Das ist der signierte Bereich — pack() und verify() nutzen dieselbe Stelle.
fn content_end(buf: &[u8]) -> Result<usize, ContainerError> {
    if buf.len() < 12 || &buf[..4] != MAGIC {
        return Err(ContainerError::BadMagic);
    }
    let mut at = 4usize;
    let mlen = take_u32(buf, &mut at)?;
    take_bytes(buf, &mut at, mlen)?;
    let n = take_u32(buf, &mut at)?;
    if n > MAX_FILES {
        return Err(ContainerError::BadField("n_files"));
    }
    for _ in 0..n {
        let praw = take_bytes(buf, &mut at, 2)?;
        let plen = u16::from_le_bytes([praw[0], praw[1]]) as usize;
        take_bytes(buf, &mut at, plen)?;
        let dlen = take_u32(buf, &mut at)?;
        take_bytes(buf, &mut at, dlen)?;
    }
    Ok(at)
}

/// Der austauschbare Krypto-Haken: Hash über beliebige Bytes.
pub trait Digester {
    fn digest(&self, data: &[u8]) -> [u8; 32];
}

/// Erzeugt Signaturen (nur im Verleger-Werkzeuglauf nötig).
pub trait Signer {
    fn key_id(&self) -> Vec<u8>;
    fn sign(&self, digest: &[u8; 32]) -> Vec<u8>;
}

/// Prüft eine Signatur gegen den Vertrauensanker (Verlegerliste §15).
pub trait SignatureVerifier {
    /// true nur, wenn `sig` zu `digest` passt UND `key_id` beglaubigt ist.
    fn verify(&self, key_id: &[u8], digest: &[u8; 32], sig: &[u8]) -> bool;
}

/// Geprüfter Inhalt eines Containers (von `inspect` zurückgegeben).
#[derive(PartialEq, Eq, Debug)]
pub struct Contents {
    pub manifest: Vec<u8>,
    pub entries: Vec<Entry>,
    pub sig_block: Vec<u8>,
}

/// Paketinhalt vor dem Verpacken.
pub struct Package<'a> {
    pub manifest: &'a [u8],
    pub entries: Vec<Entry>,
}

impl Package<'_> {
    /// Serialisiert, hasht die Inhaltsregion und signiert in einem Zug.
    /// Fehler statt stiller Header-Abschneidung: ein Bild, das die eigenen
    /// Grenzen nicht einhält, wird nie geschrieben.
    pub fn pack(
        &self,
        digester: &dyn Digester,
        signer: &dyn Signer,
    ) -> Result<Vec<u8>, ContainerError> {
        if self.manifest.is_empty() || self.manifest.len() > MAX_MANIFEST {
            return Err(ContainerError::BadField("manifest_len"));
        }
        if self.entries.is_empty() || self.entries.len() > MAX_FILES {
            return Err(ContainerError::BadField("n_files"));
        }
        let mut body = Vec::new();
        body.extend_from_slice(MAGIC);
        body.extend_from_slice(&(self.manifest.len() as u32).to_le_bytes());
        body.extend_from_slice(self.manifest);
        body.extend_from_slice(&(self.entries.len() as u32).to_le_bytes());
        for e in &self.entries {
            if !path_ok(&e.path) {
                return Err(ContainerError::BadPath);
            }
            body.extend_from_slice(&(e.path.len() as u16).to_le_bytes());
            body.extend_from_slice(&e.path);
            body.extend_from_slice(&(e.data.len() as u32).to_le_bytes());
            body.extend_from_slice(&e.data);
        }
        let digest = digester.digest(&body);
        let sig = signer.sign(&digest);
        let id = signer.key_id();
        if id.is_empty() {
            return Err(ContainerError::BadField("key_id"));
        }
        let mut block = Vec::new();
        if id.len() > u16::MAX as usize {
            return Err(ContainerError::BadField("key_id"));
        }
        block.extend_from_slice(&(id.len() as u16).to_le_bytes());
        block.extend_from_slice(&id);
        block.extend_from_slice(&sig);
        if block.len() > MAX_SIG_BLOCK {
            return Err(ContainerError::BadField("sig_block"));
        }
        body.extend_from_slice(&(block.len() as u32).to_le_bytes());
        body.extend_from_slice(&block);
        Ok(body)
    }

    /// Streng parsen: Struktur, Pfade, Längen — ohne Krypto.
    pub fn inspect(buf: &[u8]) -> Result<Contents, ContainerError> {
        if buf.len() < 12 || &buf[..4] != MAGIC {
            return Err(ContainerError::BadMagic);
        }
        let mut at = 4usize;
        let mlen = take_u32(buf, &mut at)?;
        if mlen == 0 || mlen > MAX_MANIFEST {
            return Err(ContainerError::BadField("manifest_len"));
        }
        let manifest = take_bytes(buf, &mut at, mlen)?.to_vec();
        let n = take_u32(buf, &mut at)?;
        if n == 0 || n > MAX_FILES {
            return Err(ContainerError::BadField("n_files"));
        }
        let mut entries = Vec::new();
        for _ in 0..n {
            let praw = take_bytes(buf, &mut at, 2)?;
            let plen = u16::from_le_bytes([praw[0], praw[1]]) as usize;
            let path = take_bytes(buf, &mut at, plen)?.to_vec();
            if !path_ok(&path) {
                return Err(ContainerError::BadPath);
            }
            let dlen = take_u32(buf, &mut at)?;
            let data = take_bytes(buf, &mut at, dlen)?.to_vec();
            entries.push(Entry { path, data });
        }
        // Doppelte Pfade verboten: sonst entscheidet die Entpack-Reihenfolge,
        // welche Fassung gilt — ein Sicherheitsfaktor darf keine Reihenfolge
        // brauchen. (n ist durch MAX_FILES begrenzt; Sortieren ist linear-ish.)
        {
            let mut pfade: Vec<&[u8]> = entries.iter().map(|e| e.path.as_slice()).collect();
            pfade.sort_unstable();
            if pfade.windows(2).any(|w| w[0] == w[1]) {
                return Err(ContainerError::BadField("duplicate_path"));
            }
        }
        let slen = take_u32(buf, &mut at)?;
        if slen == 0 || slen > MAX_SIG_BLOCK {
            return Err(ContainerError::NoSignature);
        }
        let block = take_bytes(buf, &mut at, slen)?.to_vec();
        if at != buf.len() {
            return Err(ContainerError::TrailingBytes);
        }
        Ok(Contents {
            manifest,
            entries,
            sig_block: block,
        })
    }

    /// Signatur prüfen: Digest über den Inhalt neu berechnen, Verifier fragen.
    /// Prüft ZUERST die Signatur — erst danach darf jemand inspect() auswerten.
    pub fn verify_signature(
        buf: &[u8],
        verifier: &dyn SignatureVerifier,
        digester: &dyn Digester,
    ) -> Result<(), ContainerError> {
        let end = content_end(buf)?;
        let contents = Self::inspect(buf)?; // prüft Struktur + Pfade + Grenzen
        let block = &contents.sig_block;
        if block.len() < 2 {
            return Err(ContainerError::SignatureInvalid);
        }
        let idlen = u16::from_le_bytes([block[0], block[1]]) as usize;
        if 2 + idlen > block.len() {
            return Err(ContainerError::SignatureInvalid);
        }
        let key_id = &block[2..2 + idlen];
        let sig = &block[2 + idlen..];
        let d = digester.digest(&buf[..end]);
        if verifier.verify(key_id, &d, sig) {
            Ok(())
        } else {
            Err(ContainerError::SignatureInvalid)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Toy-Backend NUR für Tests: FNV-1a über alle Bytes, Signatur = Digest.
    /// Kein Ernst — Prüfstoff sind Format und Fehlerpfade; Krypto-Stärke
    /// kommt mit dem echten Backend (ed25519 + BLAKE3).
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
            b"verlag-1".to_vec()
        }
        fn sign(&self, digest: &[u8; 32]) -> Vec<u8> {
            digest.to_vec()
        }
    }
    struct ToyVerifier;
    impl SignatureVerifier for ToyVerifier {
        fn verify(&self, key_id: &[u8], digest: &[u8; 32], sig: &[u8]) -> bool {
            key_id == b"verlag-1" && sig == digest
        }
    }

    fn pack_test(manifest: &[u8], paths: &[(&[u8], &[u8])]) -> Vec<u8> {
        let mut entries: Vec<Entry> = paths
            .iter()
            .map(|(p, d)| Entry {
                path: p.to_vec(),
                data: d.to_vec(),
            })
            .collect();
        if entries.is_empty() {
            entries.push(Entry {
                path: b"bin/main".to_vec(),
                data: Vec::new(),
            });
        }
        Package { manifest, entries }
            .pack(&Toy, &ToySigner)
            .expect("pack")
    }

    #[test]
    fn pack_verweigert_eigene_grenzen_statt_sie_still_abszuschneiden() {
        let lang = vec![b'a'; 300]; // > 255: das u16-Feld wuerfe still ab
        let p = Package {
            manifest: b"name",
            entries: alloc::vec![Entry {
                path: lang,
                data: Vec::new()
            }],
        };
        assert_eq!(p.pack(&Toy, &ToySigner), Err(ContainerError::BadPath));
        // leeres Manifest und keine Dateien sind ebenfalls harte Fehler
        let p = Package {
            manifest: b"",
            entries: alloc::vec![Entry {
                path: b"x".to_vec(),
                data: Vec::new()
            }],
        };
        assert!(p.pack(&Toy, &ToySigner).is_err());
        let p = Package {
            manifest: b"m",
            entries: Vec::new(),
        };
        assert!(p.pack(&Toy, &ToySigner).is_err());
    }

    #[test]
    fn doppelte_pfade_und_punktsegmente_verboten() {
        // handgebaut, damit die Signatur nicht im Weg steht
        let buf = handcrafted(b"name = \"a.b\"", &[(b"a/b", b"1"), (b"a/b", b"2")]);
        assert!(matches!(
            Package::inspect(&buf),
            Err(ContainerError::BadField("duplicate_path"))
        ));
        for p in [&b"./x"[..], b"a/./b", b"."] {
            let buf = handcrafted(b"name = \"a.b\"", &[(p, b"1")]);
            assert_eq!(
                Package::inspect(&buf),
                Err(ContainerError::BadPath),
                "{p:?}"
            );
        }
    }

    #[test]
    fn runder_lauf_gueltig() {
        let buf = pack_test(b"name = \"a.b\"", &[(b"bin/main", b"xyz")]);
        let c = Package::inspect(&buf).expect("inspect");
        assert_eq!(c.manifest, b"name = \"a.b\"");
        assert_eq!(c.entries[0].data, b"xyz");
        Package::verify_signature(&buf, &ToyVerifier, &Toy).expect("Signatur");
    }

    #[test]
    fn manipulation_an_datei_bricht_signatur() {
        let mut buf = pack_test(b"name = \"a.b\"", &[(b"bin/main", b"xyz")]);
        let pos = buf.windows(3).position(|w| w == b"xyz").unwrap();
        buf[pos] = b'X';
        assert_eq!(
            Package::verify_signature(&buf, &ToyVerifier, &Toy),
            Err(ContainerError::SignatureInvalid)
        );
    }

    #[test]
    fn manipulation_am_manifest_bricht_signatur() {
        let mut buf = pack_test(b"name = \"a.b\"", &[]);
        let pos = buf.windows(3).position(|w| w == b"a.b").unwrap();
        buf[pos] = b'z';
        assert!(Package::verify_signature(&buf, &ToyVerifier, &Toy).is_err());
    }

    #[test]
    fn unsichere_pfade_abgelehnt() {
        // Ein manipuliertes Bild mit bösem Pfad muss INSPECT ablehnen, selbst
        // wenn die Signatur zufällig stimmen würde (Build direkt, ohne pack()).
        for p in [&b"../evil"[..], b"/abs", b"a/../b", b"a//b", b""] {
            let buf = handcrafted(b"name = \"a.b\"", &[(p, b"x")]);
            assert!(Package::inspect(&buf).is_err(), "Pfad {p:?} akzeptiert");
        }
    }

    /// Baut ein Bild direkt (ohne pack()) — für Edge-Cases wie leeren Pfad.
    fn handcrafted(manifest: &[u8], paths: &[(&[u8], &[u8])]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(MAGIC);
        body.extend_from_slice(&(manifest.len() as u32).to_le_bytes());
        body.extend_from_slice(manifest);
        body.extend_from_slice(&(paths.len() as u32).to_le_bytes());
        for (p, d) in paths {
            body.extend_from_slice(&(p.len() as u16).to_le_bytes());
            body.extend_from_slice(p);
            body.extend_from_slice(&(d.len() as u32).to_le_bytes());
            body.extend_from_slice(d);
        }
        let sig = ToySigner.sign(&Toy.digest(&body));
        let id: Vec<u8> = b"verlag-1".to_vec();
        let mut block = Vec::new();
        block.extend_from_slice(&(id.len() as u16).to_le_bytes());
        block.extend_from_slice(&id);
        block.extend_from_slice(&sig);
        body.extend_from_slice(&(block.len() as u32).to_le_bytes());
        body.extend_from_slice(&block);
        body
    }

    #[test]
    fn truncation_und_trailing() {
        let buf = pack_test(b"name = \"a.b\"", &[(b"a", b"b")]);
        assert!(Package::inspect(&buf[..buf.len() - 1]).is_err());
        let mut t = buf.clone();
        t.push(0);
        assert_eq!(Package::inspect(&t), Err(ContainerError::TrailingBytes));
    }

    #[test]
    fn unbekannter_signierer_und_bad_magic() {
        struct Stranger;
        impl SignatureVerifier for Stranger {
            fn verify(&self, _k: &[u8], _d: &[u8; 32], _s: &[u8]) -> bool {
                false
            }
        }
        let buf = pack_test(b"name = \"a.b\"", &[]);
        assert!(Package::verify_signature(&buf, &Stranger, &Toy).is_err());
        let mut bad = buf.clone();
        bad[..4].copy_from_slice(b"NOPE");
        assert_eq!(Package::inspect(&bad), Err(ContainerError::BadMagic));
    }

    #[test]
    fn riesige_laengen_verworfen() {
        let mut buf = Vec::new();
        buf.extend_from_slice(MAGIC);
        buf.extend_from_slice(&u32::MAX.to_le_bytes()); // manifest_len = 4 GiB
        assert!(Package::inspect(&buf).is_err());

        // u16-Überlaufversuch im Pfadfeld: 0xFFFF Pfad in einem kleinen Puffer
        let mut buf = Vec::new();
        buf.extend_from_slice(MAGIC);
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(b"m");
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&0xFFFFu16.to_le_bytes());
        assert!(content_end(&buf).is_err());
    }

    #[test]
    fn signaturblock_ohne_keyid_nimmt_kein_service() {
        // key_id_len zeigt ueber den Block hinaus -> SignatureInvalid, kein panic
        let mut buf = pack_test(b"name = \"a.b\"", &[]);
        let slen_at = content_end(&buf).unwrap();
        let block_len = u32::from_le_bytes(buf[slen_at..slen_at + 4].try_into().unwrap()) as usize;
        let block_start = slen_at + 4;
        // key_id_len auf 60000 setzen (block bleibt klein)
        buf[block_start] = 0x60;
        buf[block_start + 1] = 0xEA;
        let _ = block_len;
        assert_eq!(
            Package::verify_signature(&buf, &ToyVerifier, &Toy),
            Err(ContainerError::SignatureInvalid)
        );
    }
}
