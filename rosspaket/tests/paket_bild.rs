//! Pin-Test des Plattenwegs (M3-9c): die von `scripts/mkbtrfs.py --pakete`
//! eingebetteten Modulpakete laufen durch dieselbe Kette, die der Kernel
//! unter `mod pakete` beschreitet — Btrfs-Leser, rosspaket-Aufnahme,
//! §10-Regeln. Das Bild ist Zweit-Implementierung (Python), der Leser
//! Erst-Implementierung (Rust): treffen sie an denselben Bytes zusammen,
//! sitzt der Plattenweg, bevor er 20 Minuten Boot-Zeit kostet.

use rossblk::BlockDevice;
use rossbtrfs::{Art, Btrfs};
use rosslib::{Class, Scope};
use rossmod::identity::{Role, User};
use rossmod::{Ed25519Verifier, Sha256Digester};
use rosspaket::verwaltung::{VerwaltFehler, Verwaltung};
use rossshell::{Fehler, Ziel};

// ---------------------------------------------------------------- RAM-Scheibe

/// RAM-Scheibe: liest das Bild aus dem Repository, zaehlt keine Taten —
/// derselbe Trager wie im Btrfs-Goldbild-Test.
struct Ram {
    daten: &'static [u8],
}

impl BlockDevice for Ram {
    fn block_size(&self) -> usize {
        512
    }
    fn block_count(&self) -> u64 {
        (self.daten.len() / 512) as u64
    }
    fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), rossblk::BlockError> {
        let anfang = first_lba as usize * 512;
        let ende = anfang
            .checked_add(out.len())
            .ok_or(rossblk::BlockError::OutOfRange)?;
        if ende > self.daten.len() {
            return Err(rossblk::BlockError::OutOfRange);
        }
        out.copy_from_slice(&self.daten[anfang..ende]);
        Ok(())
    }
}

/// Das Bild: `python3 scripts/mkbtrfs.py --pakete
/// rosspaket/testfixtures/pakete_gold.img`.
const BILD: &[u8] = include_bytes!("../testfixtures/pakete_gold.img");

// -------------------------------------------------------------- Echte Krypto

/// Der RosS-Verleger-Public-Key (Ed25519), mit dem `scripts/mkpaket.py` die
/// Fixtures signiert — derselbe Anker wie im Kernel. `mkbtrfs.py --pakete`
/// erzeugt die Pakete mit exakt diesem Schluessel.
const ROSS_VERLAG: [u8; 32] = [
    0xc5, 0x2a, 0x7d, 0x6f, 0x85, 0x05, 0x65, 0xf8, 0xc8, 0x2e, 0x17, 0xa4, 0xb7, 0x6c, 0xd4, 0xcd,
    0x0f, 0x59, 0x99, 0x2f, 0xc2, 0x24, 0x5d, 0x6d, 0x00, 0x81, 0xc9, 0x7a, 0x04, 0x2c, 0x68, 0xec,
];

// -------------------------------------------------------------------- Beweise

/// Die Ablage liegt, wo der Kernel-Leser sie sucht, und traegt genau die
/// zwei Pakete der Uebung — als Dateien, nicht als Verzeichnisse.
#[test]
fn ablage_ist_gelesen_wie_der_kernel_sie_liesst() {
    let scheibe = Ram { daten: BILD };
    let fs = Btrfs::oeffnen(&scheibe as &dyn BlockDevice, 0).expect("pakete_gold.img mounten");
    let eintraege = fs.liste("/Pakete").expect("/Pakete listbar");
    let namen: Vec<String> = eintraege
        .iter()
        .filter(|e| e.art == Art::Datei)
        .map(|e| String::from_utf8(e.name.clone()).expect("ASCII-Name"))
        .collect();
    assert!(
        namen.contains(&"spiele.raider.rpp".to_string()),
        "{namen:?}"
    );
    assert!(
        namen.contains(&"werkzeug.platte.rpp".to_string()),
        "{namen:?}"
    );
    for e in &eintraege {
        let name = String::from_utf8(e.name.clone()).expect("ASCII");
        if e.art == Art::Datei {
            assert!(
                (12..=1 << 20).contains(&e.groesse),
                "{name}: Groesse {} ausserhalb der Lesekappe",
                e.groesse
            );
        }
    }
}

/// Volle Kette am echten Bild: Bytes von der Scheibe, Aufnahme mit
/// Verlag, §10 durch die Huelle, Konsent nach §17 — Wort fuer Wort
/// dieselbe Ordnung wie im Kernel-Andock.
#[test]
fn platte_angebot_huelle_konsent_runderlauf() {
    let scheibe = Ram { daten: BILD };
    let fs = Btrfs::oeffnen(&scheibe as &dyn BlockDevice, 0).expect("mount");
    let lies = |pfad: &str| -> Vec<u8> {
        let info = fs.info(pfad).expect("info");
        let mut puffer = vec![0u8; info.groesse as usize];
        let n = fs.lies_datei(pfad, &mut puffer).expect("lesen");
        assert_eq!(n, info.groesse as usize);
        puffer
    };

    let mut v = Verwaltung::neu();
    v.verleger
        .aufnehmen(&ROSS_VERLAG, "Ross-Werkstatt")
        .expect("Verlag");
    v.huelle.anmelden(
        User::new("berta", Role::Standard).expect("Nutzer"),
        Ziel::Desktop,
    );

    let spiele = v
        .vorrat_hinlegen(
            &lies("/Pakete/spiele.raider.rpp"),
            &Ed25519Verifier,
            &Sha256Digester,
        )
        .expect("spiele.raider aufnehmen");
    assert_eq!(spiele.name, "spiele.raider");
    assert_eq!(spiele.klasse, Class::Optional);
    assert_eq!(spiele.nonce, 11);
    assert_eq!(
        spiele.faehigkeiten,
        vec!["display".to_string(), "audio".to_string()]
    );
    assert_eq!(
        spiele.hersteller, "Ross-Werkstatt",
        "Herausgeber aus dem Schluessel"
    );

    let werkzeug = v
        .vorrat_hinlegen(
            &lies("/Pakete/werkzeug.platte.rpp"),
            &Ed25519Verifier,
            &Sha256Digester,
        )
        .expect("werkzeug.platte aufnehmen");
    assert_eq!(werkzeug.klasse, Class::System);
    assert!(werkzeug.faehigkeiten.is_empty());

    // §10: Standard-Nutzer installiert eigenes, Systemweites nur Admin.
    v.installieren("spiele.raider")
        .expect("optional darf der Nutzer");
    assert_eq!(
        v.huelle.find_app("spiele.raider").expect("App").scope,
        Scope::User
    );
    assert!(matches!(
        v.installieren("werkzeug.platte"),
        Err(VerwaltFehler::Ross(Fehler::NurAdmin))
    ));
    // §17: Erststart zu, Konsent-Ja macht frei — und bindet an den Stand.
    assert!(!v.start_frei("spiele.raider"));
    v.konsent("spiele.raider", rosspaket::Antwort::Ja)
        .expect("Konsent");
    assert!(v.start_frei("spiele.raider"));
}
