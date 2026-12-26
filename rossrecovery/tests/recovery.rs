//! Goldproben des Recovery-Werkzeugs (M3-8): RAM-Scheibe mit echtem
//! Installer-Layout, Boot-Zustand, Kontentop und Modulsperrliste. Bewiesen
//! werden Aufnahme, Rollback (mit unveraendertem Boden), strenge Parse,
//! Inventur iber dasselbe Btrfs wie der Boot — und die Paketpruefung in
//! der festen Reihenfolge Signatur → Struktur → Deskriptor.

use rossblk::zustand::Bootzustand;
use rossblk::{BlockDevice, BlockError, Guid, LBA_BYTES};
use rossinstall::nutzer::{Kontentop, KONTO_LBA_ABSTAND};
use rossinstall::{installiere, STATE_ANFANG};
use rosslib::Slot;
use rossmod::container::{Digester, Package, SignatureVerifier, Signer};
use rossmod::depot;
use rossmod::identity::Role;
use rossmod::update::Target;
use rossmod::{Ed25519Verifier, Sha256Digester};
use rossrecovery::paket;
use rossrecovery::sperren::{SperrFehler, Sperren, MAX_SPERREN, SPERR_LBA_ABSTAND};
use rossrecovery::{bericht, bestand, inventur, rollback, rollen_text};

const SYSTEM: &[u8] = include_bytes!("../../rossbtrfs/testfixtures/btrfs_gold.img");
const DEPOT: &[u8] = include_bytes!("../../rossmod/testfixtures/depot_v2.bin");

// ---------------------------------------------------------------- Scheiben

struct RamScheibe {
    daten: Vec<u8>,
}

impl RamScheibe {
    fn leer(lbas: u64) -> RamScheibe {
        RamScheibe {
            daten: vec![0u8; lbas as usize * LBA_BYTES],
        }
    }
}

impl BlockDevice for RamScheibe {
    fn block_size(&self) -> usize {
        LBA_BYTES
    }
    fn block_count(&self) -> u64 {
        (self.daten.len() / LBA_BYTES) as u64
    }
    fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
        let a = first_lba as usize * LBA_BYTES;
        if out.is_empty()
            || !out.len().is_multiple_of(LBA_BYTES)
            || a + out.len() > self.daten.len()
        {
            return Err(BlockError::OutOfRange);
        }
        out.copy_from_slice(&self.daten[a..a + out.len()]);
        Ok(())
    }
    fn write_blocks(&mut self, first_lba: u64, data: &[u8]) -> Result<(), BlockError> {
        let a = first_lba as usize * LBA_BYTES;
        if data.is_empty()
            || !data.len().is_multiple_of(LBA_BYTES)
            || a + data.len() > self.daten.len()
        {
            return Err(BlockError::OutOfRange);
        }
        self.daten[a..a + data.len()].copy_from_slice(data);
        Ok(())
    }
}

/// Eine frisch installierte Ross-Scheibe mit einem Admin-Konto.
fn installierte_scheibe() -> RamScheibe {
    let mut dev = RamScheibe::leer(65536);
    installiere(&mut dev, Guid(*b"ROSS-recovery\0\0\0"), SYSTEM, None).expect("Installation");
    let mut top = Kontentop::leer();
    top.fuege_hinzu(
        "anna",
        Role::Admin,
        &[7u8; 16],
        b"sicher-geheim",
        rossinstall::kdf::RUNDEN_DEFAULT,
    )
    .expect("Konto");
    top.schreibe(&mut dev, STATE_ANFANG + KONTO_LBA_ABSTAND)
        .expect("Kontentop");
    dev
}

// --------------------------------------------------------------- Sperrliste

#[test]
fn sperren_rundlauf_und_strenge_parse() {
    let mut dev = installierte_scheibe();
    let lba = STATE_ANFANG + SPERR_LBA_ABSTAND;

    // Null ist „keine Liste", kein Fehler und keine Behauptung.
    assert_eq!(Sperren::lies(&dev, lba).expect("lesbar"), None);

    let mut s = Sperren::leer();
    s.sperren("netz.e1000").expect("sperren");
    s.sperren("audio-hda").expect("sperren");
    s.sperren("netz.e1000").expect("idemponent: nichts doppelt");
    assert_eq!(s.anzahl(), 2);
    s.schreibe(&mut dev, lba).expect("schreiben");

    let mut z = Sperren::lies(&dev, lba).expect("lesbar").expect("Liste");
    assert_eq!(
        z.namen(),
        ["netz.e1000".to_string(), "audio-hda".to_string()]
    );
    assert!(z.ist_gesperrt("netz.e1000"));
    assert!(z.entsperren("audio-hda"));
    assert!(!z.entsperren("audio-hda"));

    // Ein gebogenes Byte kippt die CRC — „nichts gesperrt" waere die
    // gefaehrliche Luege, ein Fehler ist die ehrliche Antwort.
    let mut satz = s.in_bytes();
    satz[40] ^= 0xFF;
    dev.write_blocks(lba, &satz).expect("biegen");
    assert_eq!(
        Sperren::lies(&dev, lba),
        Err(SperrFehler::Datensatz),
        "CRC-Faelschung muss angezeigt werden"
    );
}

#[test]
fn sperren_capacity_und_zeichen_eingrenzung() {
    // Zeichengrenzen zuerst, auf leerer Liste — sonst meldet jede
    // ungueltige Anfrage nur die Kapazitaet und die Pruefung waere blind.
    let mut zeichen = Sperren::leer();
    assert_eq!(zeichen.sperren("leer"), Ok(()));
    assert_eq!(zeichen.sperren(""), Err(SperrFehler::NameUngueltig));
    assert_eq!(zeichen.sperren("GROSS"), Err(SperrFehler::NameUngueltig));
    let lang = "x".repeat(41);
    assert_eq!(zeichen.sperren(&lang), Err(SperrFehler::NameUngueltig));

    let mut s = Sperren::leer();
    for i in 0..MAX_SPERREN {
        s.sperren(&format!("modul.{i}")).expect("passt");
    }
    assert_eq!(s.sperren("eine-mehr"), Err(SperrFehler::ListeVoll));
}

#[test]
fn sperren_doppelter_name_im_rohsatz_wird_abgelehnt() {
    let mut s = Sperren::leer();
    s.sperren("netz.e1000").expect("sperren");
    let mut satz = s.in_bytes();
    // Zweiten Eintrag von Hand so schreiben, wie der erste lautet: ein
    // Reader, der Doppelnamen schluckt, raet, welche Zeile gemeint ist.
    satz[5] = 2;
    let a = 8 + 41; // zweiter Rekord
    satz[a] = 10;
    satz[a + 1..a + 11].copy_from_slice(b"netz.e1000");
    let crc_feld = 8 + MAX_SPERREN * 41;
    let crc = rossblk::crc32(&satz[..crc_feld]);
    satz[crc_feld..crc_feld + 4].copy_from_slice(&crc.to_le_bytes());
    assert_eq!(Sperren::aus_bytes(&satz), Err(SperrFehler::Datensatz));
}

// ------------------------------------------------------------------ Bestand

#[test]
fn bestand_nach_der_installation_liest_alle_drei_saetze() {
    let mut dev = installierte_scheibe();
    let s = Sperren::leer();
    let mut s2 = s;
    s2.sperren("audio-hda").expect("sperren");
    s2.schreibe(&mut dev, STATE_ANFANG + SPERR_LBA_ABSTAND)
        .expect("schreiben");

    let b = bestand(&dev).expect("Bestand");
    assert_eq!(b.state_erste_lba, STATE_ANFANG);
    let z = b.zustand.expect("Boot-Zustand geschrieben");
    assert_eq!((z.aktiv, z.gut, z.versuche), (Slot::A, Slot::A, 0));
    assert_eq!(b.konten, Some(1));
    assert_eq!(b.konten_schaden, None);
    assert_eq!(
        b.sperren.as_ref().expect("Liste gelesen").as_slice(),
        ["audio-hda".to_string()]
    );

    let t = bericht(&b);
    assert!(t.contains("aktiv A, gut A"), "{t}");
    assert!(t.contains("Konten: 1"), "{t}");
    assert!(t.contains("Gesperrte Module: audio-hda"), "{t}");
    assert!(rollen_text(&b).contains("aktiv ab LBA"), "rollen");
}

#[test]
fn bestand_zeigt_schaeden_statt_sie_zu_verbergen() {
    let dev = installierte_scheibe();
    // Kontentop-LBA mit Magie-Muell verbiegen: unlesbar muss im Bericht
    // stehen — „keine Konten" waere eine falsche Entwarnung.
    let mut bose = dev;
    let muell = [0xAAu8; LBA_BYTES];
    bose.write_blocks(STATE_ANFANG + KONTO_LBA_ABSTAND, &muell)
        .expect("verbiegen");
    let b = bestand(&bose).expect("Bestand");
    assert_eq!(b.konten, None);
    assert!(b.konten_schaden.is_some(), "Schaden muss benannt sein");
    assert!(bericht(&b).contains("Konten: unlesbar"));
}

#[test]
fn bestand_auf_leerer_scheibe_ist_kein_ross_layout() {
    let dev = RamScheibe::leer(65536);
    assert!(bestand(&dev).is_err(), "leere Scheibe ist kein Bestand");
}

// ----------------------------------------------------------------- Rollback

#[test]
fn rollback_setzt_aktiv_gut_und_laesst_die_boeden_unveraendert() {
    let mut dev = installierte_scheibe();
    // Lage wie nach zwei fehlgeschlagenen Anlaeufen auf Slot B:
    let haengend = Bootzustand {
        aktiv: Slot::B,
        gut: Slot::A,
        versuche: 2,
        boden_nonce: 7,
        anhaenge_nonce: 9,
        generation: 3,
    };
    haengend
        .schreibe(&mut dev, STATE_ANFANG)
        .expect("Lage bauen");

    let neu = rollback(&mut dev, STATE_ANFANG, Slot::A).expect("Rollback");
    assert_eq!(
        neu,
        Bootzustand {
            aktiv: Slot::A,
            gut: Slot::A,
            versuche: 0,
            boden_nonce: 7,
            anhaenge_nonce: 9,
            generation: 4,
        }
    );
    // Und die Scheibe sagt dasselbe — geglaubt wird erst der Ruecklesung.
    assert_eq!(Bootzustand::lies(&dev, STATE_ANFANG), Some(neu));
    let b = bestand(&dev).expect("Bestand danach");
    assert!(bericht(&b).contains("aktiv A, gut A"));
}

#[test]
fn rollback_auf_einen_nie_beschriebenen_stand_hebt_den_boeden_nicht() {
    let mut dev = RamScheibe::leer(65536);
    // State-LBA liegt auf leerer Scheibe — Bootzustand::anfang gilt.
    let neu = rollback(&mut dev, STATE_ANFANG, Slot::B).expect("Rollback");
    assert_eq!((neu.aktiv, neu.gut, neu.versuche), (Slot::B, Slot::B, 0));
    assert_eq!((neu.boden_nonce, neu.anhaenge_nonce), (0, 0));
}

// ------------------------------------------------------------------ Inventur

#[test]
fn inventur_liest_dasselbe_goldbild_wie_der_boot() {
    let dev = installierte_scheibe();
    let b = bestand(&dev).expect("Bestand");
    let i = inventur(&dev, b.root_a_erste_lba).expect("Wurzel A traegt das Bild");
    assert_eq!(
        i.eintrage.len(),
        10,
        "zehn Eintraege im Goldbild-Wurzelverzeichnis"
    );
    assert!(
        i.eintrage.iter().any(|e| e.contains("login.wav")),
        "{:?}",
        i.eintrage
    );
    assert_eq!(i.dateien + i.ordner, 10, "jede Zeile ist Datei oder Ordner");
    assert!(i.ordner >= 1, "das Goldbild kennt Verzeichnisse");
    // Slot B ist leer — Inventur muss scheitern, nicht erfinden.
    assert!(inventur(&dev, b.root_b_erste_lba).is_err());
}

// ------------------------------------------------------------- Paketpruefung

/// Derselbe Toy-Backend wie die Container-Goldproben (docs/08): bis zur
/// Krypto-Freigabe beweist er die MECHANIK, nicht die Staerke.
fn fnv1a(d: &[u8]) -> [u8; 32] {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in d {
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

struct SpielzeugZeichen;
impl Signer for SpielzeugZeichen {
    fn key_id(&self) -> Vec<u8> {
        b"verlag-1".to_vec()
    }
    fn sign(&self, digest: &[u8; 32]) -> Vec<u8> {
        digest.to_vec()
    }
}

fn depot_paket() -> &'static [u8] {
    let kopf = depot::kopf_lesen(&DEPOT[..depot::KOPF_GROESSE], DEPOT.len() as u64).expect("kopf");
    &DEPOT[depot::KOPF_GROESSE..depot::KOPF_GROESSE + kopf.paket_len as usize]
}

#[test]
fn paket_pruefung_ergibt_die_gold_freigabe() {
    // Das Depot-Gold ist seit M13 echt Ed25519-signiert — die Pruefung laeuft
    // auf dem echten Backend gegen den Verleger-Anker (Schluessel ist korrekt).
    let f = paket::pruefen(depot_paket(), "depot_v2", &Ed25519Verifier, &Sha256Digester)
        .expect("Freigabe");
    assert_eq!(f.name, "depot_v2");
    assert_eq!(f.ziel, Target::Kernel);
    assert_eq!(
        (f.version.major, f.version.minor, f.version.patch),
        (0, 2, 0)
    );
    assert!(f.nonce > 0);
}

#[test]
fn paket_pruefung_faelschung_zaehlt_bis_zur_stufe() {
    // Signatur zuerst: ein gebogenes Byte faellt an der Bindung, nicht
    // irgendwo spaeter (echtes Backend, M13).
    let mut verbogen = depot_paket().to_vec();
    let letzte = verbogen.len() - 1;
    verbogen[letzte] ^= 0x01;
    assert_eq!(
        paket::pruefen(&verbogen, "depot_v2", &Ed25519Verifier, &Sha256Digester)
            .map(|_| ())
            .unwrap_err(),
        paket::PaketFehler::Signatur
    );
    // Fremder Schluessel ist ebenfalls ein Abbruch, kein Hinweis.
    struct Anderer;
    impl SignatureVerifier for Anderer {
        fn verify(&self, key_id: &[u8], digest: &[u8; 32], sig: &[u8]) -> bool {
            key_id == b"andere" && sig == digest
        }
    }
    assert!(paket::pruefen(depot_paket(), "depot_v2", &Anderer, &Sha256Digester).is_err());
    // Muell hat weder Signatur noch Struktur.
    assert!(paket::pruefen(b"kein paket", "muell", &Ed25519Verifier, &Sha256Digester).is_err());
}

#[test]
fn paket_selbst_gepackt_wird_freigegeben() {
    // Eigener Packweg (wie die Container-Goldproben): Manifest + Eintrag,
    // signiert mit dem Spielzeug-Key — der Rescue-Weg muss es erkennen.
    let p = Package {
        manifest: b"target=\"kernel\"\nversion=\"0.3.0\"\nnonce=42\n",
        entries: vec![rossmod::container::Entry {
            path: b"kernel.efi".to_vec(),
            data: b"BILD".to_vec(),
        }],
    };
    let bytes = p.pack(&Spielzeug, &SpielzeugZeichen).expect("packen");
    let f = paket::pruefen(&bytes, "selbst", &SpielzeugPruefer, &Spielzeug).expect("Freigabe");
    assert_eq!(f.ziel, Target::Kernel);
    assert_eq!(
        (f.version.major, f.version.minor, f.version.patch),
        (0, 3, 0)
    );
    assert_eq!(f.nonce, 42);
}
