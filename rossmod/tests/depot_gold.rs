//! Goldbild-Test der Update-Bahn (M2-13): das von `scripts/mkupdate.py`
//! (unabhaengige Zweit-Implementierung) gebaute Depot muss der Rust-Leser
//! Paket fuer Paket verstehen — Kopf, Pruefsumme, Signatur, Deskriptor.
//! Treffen sich beide an denselben Bytes, sitzt das Format.

use rossmod::container::{Digester, Package, SignatureVerifier};
use rossmod::depot;
use rossmod::manifest::Version;
use rossmod::update::{parse_descriptor, Target};

const DEPOT: &[u8] = include_bytes!("../testfixtures/depot_v2.bin");

/// Derselbe dokumentierte Platzhalter-Backend wie die Container-Tests:
/// FNV-1a-64 als Digest, Signatur = Digest, Schluessel „verlag-1".
fn fnv1a(data: &[u8]) -> [u8; 32] {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    let mut out = [0u8; 32];
    out[..8].copy_from_slice(&h.to_le_bytes());
    out
}

struct Spielzeug;
impl Digester for Spielzeug {
    fn digest(&self, data: &[u8]) -> [u8; 32] {
        fnv1a(data)
    }
}

struct SpielzeugPruefer;
impl SignatureVerifier for SpielzeugPruefer {
    fn verify(&self, key_id: &[u8], digest: &[u8; 32], sig: &[u8]) -> bool {
        key_id == b"verlag-1" && sig == digest
    }
}

#[test]
fn depot_goldbild_kopf_an_kopf() {
    let kapazitaet = DEPOT.len() as u64;
    let kopf = depot::kopf_lesen(&DEPOT[..depot::KOPF_GROESSE], kapazitaet).expect("kopf");
    let paket = &DEPOT[depot::KOPF_GROESSE..depot::KOPF_GROESSE + kopf.paket_len as usize];
    assert!(depot::paket_passt(&kopf, paket));
    // Rust-Kopfbauer und Python-Kopfbauer erzeugen dieselben 512 Byte.
    assert_eq!(&DEPOT[..depot::KOPF_GROESSE], &depot::kopf_bauen(paket)[..]);
}

#[test]
fn depot_paket_ist_signiertes_kernel_update() {
    let kopf = depot::kopf_lesen(&DEPOT[..depot::KOPF_GROESSE], DEPOT.len() as u64).expect("kopf");
    let paket = &DEPOT[depot::KOPF_GROESSE..depot::KOPF_GROESSE + kopf.paket_len as usize];
    // Reihenfolge wie im Kernel: erst Signatur, dann Struktur, dann Sinn.
    Package::verify_signature(paket, &SpielzeugPruefer, &Spielzeug).expect("Signatur");
    let inhalt = Package::inspect(paket).expect("Struktur");
    let m = parse_descriptor(core::str::from_utf8(&inhalt.manifest).expect("utf8"))
        .expect("deskriptor");
    assert_eq!(m.target, Target::Kernel);
    assert_eq!(
        m.version,
        Version {
            major: 0,
            minor: 2,
            patch: 0
        }
    );
    assert_eq!(m.nonce, 7);
    assert_eq!(inhalt.entries.len(), 1);
    assert_eq!(inhalt.entries[0].path, b"root.bin");
    assert_eq!(inhalt.entries[0].data.len(), 3_145_728); // 3 MiB btrfs-Bild
}

#[test]
fn manipulation_am_goldbild_bricht_die_pruefung() {
    // Ein Byte mitten im Payload: CRC oder Signatur muss es erwischen.
    let mut entstellt = DEPOT.to_vec();
    entstellt[depot::KOPF_GROESSE + 4096] ^= 0x01;
    let kopf =
        depot::kopf_lesen(&entstellt[..depot::KOPF_GROESSE], entstellt.len() as u64).unwrap();
    let paket = &entstellt[depot::KOPF_GROESSE..depot::KOPF_GROESSE + kopf.paket_len as usize];
    assert!(
        !depot::paket_passt(&kopf, paket) || {
            Package::verify_signature(paket, &SpielzeugPruefer, &Spielzeug).is_err()
        }
    );
}
