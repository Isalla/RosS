//! End-to-End über die ECHTE Krypto-Wurzel (M13-3): Ein Modulpaket wird mit
//! SHA-256 + Ed25519 verpackt, der Public-Key in die Verlegerliste
//! eingetragen und durch die ganze Pruefkette (`angebot::aufnehmen`)
//! geschleust. Bewiesen wird, dass die echte Wurzel die Toy-Mechanik ohne
//! Trait-/Layout-Aenderung ersezt — und dass Manipulation fail-closed
//! abgewiesen wird.

use rossmod::container::{Entry, Package};
use rossmod::krypto::{Ed25519Signer, Ed25519Verifier, Sha256Digester};
use rosspaket::angebot::{aufnehmen, AngebotFehler};
use rosspaket::verlag::Verlegerliste;

// RFC 8032 §7.1 Samen (aus M13-2) als echter Verleger-Samen.
const SAAMEN: [u8; 32] = [
    0x9d, 0x61, 0xb1, 0x9d, 0xef, 0xfd, 0x5a, 0x60, 0xba, 0x84, 0x4a, 0xf4, 0x92, 0xec, 0x2c, 0xc4,
    0x44, 0x49, 0xc5, 0x69, 0x7b, 0x32, 0x69, 0x19, 0x70, 0x3b, 0xac, 0x03, 0x1c, 0xae, 0x7f, 0x60,
];

/// Modulpaket wie der Verlag es baut, aber mit echter Krypto verpackt.
fn echt_paket(signer: &Ed25519Signer) -> Vec<u8> {
    let deskriptor = "target=\"spiele.raider\"\nversion=\"1.0.0\"\nnonce=1\n";
    let manifest =
        "name = \"spiele.raider\"\nversion = \"1.0.0\"\nclass = \"standard\"\nabi = \"ross/1\"\n";
    let p = Package {
        manifest: deskriptor.as_bytes(),
        entries: vec![
            Entry {
                path: b"manifest".to_vec(),
                data: manifest.as_bytes().to_vec(),
            },
            Entry {
                path: b"programm.rex".to_vec(),
                data: vec![0x7f, b'E', b'L', b'F'],
            },
        ],
    };
    p.pack(&Sha256Digester, signer).expect("packen")
}

fn verleger_mit(signer: &Ed25519Signer) -> Verlegerliste {
    let mut v = Verlegerliste::leer();
    v.aufnehmen(&signer.public_key(), "Ross-Werkstatt")
        .expect("Verlag");
    v
}

#[test]
fn echter_umlauf_von_pack_bis_angebot() {
    let signer = Ed25519Signer::from_seed(&SAAMEN);
    let buf = echt_paket(&signer);

    // Unterste Stufe: reine Krypto-Verifikation des Containers.
    assert_eq!(
        Package::verify_signature(&buf, &Ed25519Verifier, &Sha256Digester),
        Ok(())
    );

    // Ganze Kette: Verlag traegt den echten Public-Key ⇒ Angebot kommt durch.
    let verleger = verleger_mit(&signer);
    let angebot = aufnehmen(&buf, &Ed25519Verifier, &Sha256Digester, &verleger)
        .expect("echtes Paket muss als Angebot ankommen");
    assert_eq!(angebot.hersteller, "Ross-Werkstatt");
}

#[test]
fn manipuliertes_paket_wird_auf_jeder_stufe_abgewiesen() {
    let signer = Ed25519Signer::from_seed(&SAAMEN);
    let verleger = verleger_mit(&signer);
    let mut buf = echt_paket(&signer);

    // Ein Bit in der signierten Region (Manifest-Inhalt) drehen.
    buf[10] ^= 0x01;
    assert_eq!(
        aufnehmen(&buf, &Ed25519Verifier, &Sha256Digester, &verleger),
        Err(AngebotFehler::Signatur),
        "verielfaelschter Inhalt faellt an der Signatur"
    );
}

#[test]
fn fremder_schluessel_ohne_vertrauen_wird_abgewiesen() {
    let signer = Ed25519Signer::from_seed(&SAAMEN);
    let buf = echt_paket(&signer);
    // Leere Verlegerliste: kryptografisch gueltig, aber niemand vertraut dem
    // Schluessel ⇒ KeinVerlag (Zweck != Recht, Vertrauensanker §15).
    assert_eq!(
        aufnehmen(
            &buf,
            &Ed25519Verifier,
            &Sha256Digester,
            &Verlegerliste::leer()
        ),
        Err(AngebotFehler::KeinVerlag)
    );
}
