//! Goldbild-Test der Update-Bahn (M2-13, Krypto real seit M13): das von
//! `scripts/mkupdate.py` (unabhaengige Zweit-Implementierung) gebaute Depot
//! muss der Rust-Leser Paket fuer Paket verstehen — Kopf, Pruefsumme, echte
//! Ed25519-Signatur, Deskriptor. Treffen sich beide an denselben Bytes, sitzt
//! das Format; und kreuzen Python-Signatur und Rust-Pruefung dieselbe Kette,
//! sitzt die Vertrauenswurzel (Zweit-Implementierungstest ueber Sprachen).

use rossmod::container::Package;
use rossmod::depot;
use rossmod::manifest::Version;
use rossmod::update::{parse_descriptor, Target};
use rossmod::{Ed25519Verifier, Sha256Digester};

const DEPOT: &[u8] = include_bytes!("../testfixtures/depot_v2.bin");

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
    Package::verify_signature(paket, &Ed25519Verifier, &Sha256Digester).expect("Signatur");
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
            Package::verify_signature(paket, &Ed25519Verifier, &Sha256Digester).is_err()
        }
    );
}
