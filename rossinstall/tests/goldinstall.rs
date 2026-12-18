//! Goldproben des Installers (M3-7a): eine RAM-Scheibe steht fur die
//! echte NVMe, das eingebaute Ross-Goldbild fur das Systembild. Bewiesen
//! wird der ganze Bogen — Installation, Nachpruefung, Mountbarkeit des
//! installierten Bildes, Boot-Zustand, Kontentop — und jede Ablehnung
//! (zu klein, zu gross, unbeweglich, kaputte Ruecklesung).

use rossblk::gpt;
use rossblk::zustand::Bootzustand;
use rossblk::{plan, BlockDevice, BlockError, Guid, LBA_BYTES};

use rossinstall::kdf;
use rossinstall::nutzer::{Kontentop, Konto, NutzerFehler, MAX_KONTEN, REKORD_B};
use rossinstall::scheibe::ScheibenFehler;
use rossinstall::sha256::sha256;
use rossinstall::{Fehler, DEPOT_ANFANG, ROOT_A_ANFANG, SCRATCH_ANFANG, STATE_ANFANG};
use rossmod::identity::Role;

/// Das Systembild, das der Installer auslegt: dasselbe Goldbild, das der
/// Boot-Pruefstand haengt (3 MiB, Vielfaches der LBA, mit ton.wav,
/// Filmrahmen und daten.bin).
const SYSTEM: &[u8] = include_bytes!("../../rossbtrfs/testfixtures/btrfs_gold.img");
const FILM0: &[u8] = include_bytes!("../../rossvideo/testfixtures/film-0.jpg");

// ---------------------------------------------------------------- Scheiben

/// Ehrliche RAM-Scheibe mit Schreibzugriff.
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

/// Scheibe, die nicht schreibt (read-only Systembild, §8).
struct NurLesen<'a>(&'a [u8]);
impl BlockDevice for NurLesen<'_> {
    fn block_size(&self) -> usize {
        LBA_BYTES
    }
    fn block_count(&self) -> u64 {
        (self.0.len() / LBA_BYTES) as u64
    }
    fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
        let a = first_lba as usize * LBA_BYTES;
        if out.is_empty() || a + out.len() > self.0.len() {
            return Err(BlockError::OutOfRange);
        }
        out.copy_from_slice(&self.0[a..a + out.len()]);
        Ok(())
    }
}

/// Scheibe, die beim Schreiben still jeden vierten LBA verdirbt — die
/// Ruecklese-Pflicht muss genau solche Geraete erwischen.
struct KaputteScheibe {
    daten: Vec<u8>,
}
impl BlockDevice for KaputteScheibe {
    fn block_size(&self) -> usize {
        LBA_BYTES
    }
    fn block_count(&self) -> u64 {
        (self.daten.len() / LBA_BYTES) as u64
    }
    fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
        let a = first_lba as usize * LBA_BYTES;
        if a + out.len() > self.daten.len() {
            return Err(BlockError::OutOfRange);
        }
        out.copy_from_slice(&self.daten[a..a + out.len()]);
        Ok(())
    }
    fn write_blocks(&mut self, first_lba: u64, data: &[u8]) -> Result<(), BlockError> {
        let a = first_lba as usize * LBA_BYTES;
        self.daten[a..a + data.len()].copy_from_slice(data);
        for lba in 0..(data.len() / LBA_BYTES) {
            if (first_lba + lba as u64) % 4 == 2 {
                self.daten[a + lba * LBA_BYTES] ^= 0xA5;
            }
        }
        Ok(())
    }
}

const GUID: Guid = Guid(*b"ROSS-test-scheib");

// ---------------------------------------------------------------- Proben

#[test]
fn installation_legt_layout_und_laesst_sich_mounten() {
    let mut scheibe = RamScheibe::leer(rossinstall::ROSS_MINDEST_LBAS);
    let bericht = rossinstall::installiere(&mut scheibe, GUID, SYSTEM, None).expect("installation");
    assert_eq!(bericht.system_b, SYSTEM.len());
    assert_eq!(bericht.depot_b, 0);

    // Nachpruefung von Hand: Tabelle, Plan, Geometrie.
    let gept = gpt::parse(&scheibe).expect("gpt lesbar");
    let layout = plan::resolve(&gept).expect("ross-plan");
    assert_eq!(layout.root_a.first_lba, ROOT_A_ANFANG);
    assert_eq!(layout.root_b.last_lba, 24_581);
    assert!(layout.state.is_some() && layout.depot.is_some());

    // Das installierte Systembild haelt, was der Boot von ihm erwartet:
    // Mount auf der Partition, Wurzel mit 9 Eintraegen, Filmbytegleich.
    let sicht: &dyn BlockDevice = &scheibe;
    let fs = rossbtrfs::Btrfs::oeffnen(sicht, layout.root_a.first_lba).expect("mount");
    let eintraege = fs.liste("/").expect("liste");
    assert_eq!(eintraege.len(), 10, "installierte wurzel");
    let mut puffer = [0u8; 4096];
    let n = fs.lies_datei("/film-0.jpg", &mut puffer).expect("film");
    assert_eq!(&puffer[..n], FILM0, "bytegleich verlegt");

    // Boot-Zustand: A bootet, A ist Rettungsstand.
    assert_eq!(
        Bootzustand::lies(&scheibe, STATE_ANFANG),
        Some(Bootzustand::anfang())
    );

    // Der GPT-Schreiber war ein Rand-Schreiber: die Scratch-Partition ist
    // noch die Leere, die die Scheibe mitbrachte.
    let mut lba = [0u8; LBA_BYTES];
    scheibe
        .read_blocks(SCRATCH_ANFANG, &mut lba)
        .expect("lesen");
    assert!(lba.iter().all(|b| *b == 0), "scratch unberiuehrt");
}

#[test]
fn depot_wandert_auf_seine_partition() {
    let mut scheibe = RamScheibe::leer(rossinstall::ROSS_MINDEST_LBAS);
    let depot = vec![0x5Au8; 4096];
    rossinstall::installiere(&mut scheibe, GUID, SYSTEM, Some(&depot)).expect("installation");
    let mut puffer = [0u8; 4096];
    scheibe
        .read_blocks(DEPOT_ANFANG, &mut puffer)
        .expect("depot lesen");
    assert!(puffer.iter().all(|b| *b == 0x5A), "depot liegt");
}

#[test]
fn lehnt_zu_kleine_scheibe_und_leere_bilder_ab() {
    let mut klein = RamScheibe::leer(40_000);
    assert_eq!(
        rossinstall::installiere(&mut klein, GUID, SYSTEM, None),
        Err(Fehler::ScheibeZuKlein)
    );
    let mut scheibe = RamScheibe::leer(rossinstall::ROSS_MINDEST_LBAS);
    assert_eq!(
        rossinstall::installiere(&mut scheibe, Guid::ZERO, SYSTEM, None),
        Err(Fehler::KeinGuid)
    );
    assert_eq!(
        rossinstall::installiere(&mut scheibe, GUID, &[], None),
        Err(Fehler::BildLaenge)
    );
    assert_eq!(
        rossinstall::installiere(&mut scheibe, GUID, &[0u8; 513], None),
        Err(Fehler::BildLaenge)
    );
}

#[test]
fn lehnt_bilder_ueber_der_partition_ab() {
    let mut scheibe = RamScheibe::leer(rossinstall::ROSS_MINDEST_LBAS);
    let dick = vec![0u8; 7 << 20]; // 7 MiB ueber die 6-MiB-Root
    assert_eq!(
        rossinstall::installiere(&mut scheibe, GUID, &dick, None),
        Err(Fehler::BildZuGross)
    );
    let fuell = vec![0u8; ROSS_DEPOT_UEBER];
    assert_eq!(
        rossinstall::installiere(&mut scheibe, GUID, SYSTEM, Some(&fuell)),
        Err(Fehler::DepotZuGross)
    );
}

const ROSS_DEPOT_UEBER: usize = (4 << 20) + 512;

#[test]
fn readonly_scheibe_bleibt_unberuehrt() {
    let hintergrund = vec![0u8; rossinstall::ROSS_MINDEST_LBAS as usize * LBA_BYTES];
    let mut lestnur = NurLesen(&hintergrund);
    let e =
        rossinstall::installiere(&mut lestnur, GUID, SYSTEM, None).expect_err("read-only wirft");
    assert!(
        matches!(e, Fehler::Scheibe(ScheibenFehler::ReadOnly)),
        "{e:?}"
    );
    assert!(hintergrund.iter().all(|b| *b == 0), "kein byte geschrieben");
}

#[test]
fn kaputte_ruecklese_verhindert_die_tabelle() {
    let mut kaputt = KaputteScheibe {
        daten: vec![0u8; rossinstall::ROSS_MINDEST_LBAS as usize * LBA_BYTES],
    };
    let e =
        rossinstall::installiere(&mut kaputt, GUID, SYSTEM, None).expect_err("korruption wirft");
    assert!(
        matches!(e, Fehler::Scheibe(ScheibenFehler::Ruecklese)),
        "{e:?}"
    );
    // Kein GPT auf einer halben Scheibe — der Inhalt allein ist kein Versprechen.
    assert!(gpt::parse(&kaputt).is_err(), "keine tabelle ohne erfolg");
}

// ------------------------------------------------------------ Nutzer-Konto

const SALZ: [u8; 16] = [7u8; 16];

#[test]
fn kontentop_lebt_auf_der_state_partition() {
    let mut scheibe = RamScheibe::leer(rossinstall::ROSS_MINDEST_LBAS);
    let mut top = Kontentop::leer();
    top.fuege_hinzu("anna", Role::Admin, &SALZ, b"geheim", kdf::RUNDEN_DEFAULT)
        .expect("admin");
    top.fuege_hinzu(
        "bob",
        Role::Standard,
        &[9u8; 16],
        b"andres",
        kdf::RUNDEN_DEFAULT,
    )
    .expect("benutzer");
    let konto_lba = STATE_ANFANG + rossinstall::nutzer::KONTO_LBA_ABSTAND;
    top.schreibe(&mut scheibe, konto_lba).expect("schreiben");

    let wieder = Kontentop::lies(&scheibe, konto_lba)
        .expect("lesbar")
        .expect("da");
    assert_eq!(wieder.anzahl(), 2);
    assert_eq!(wieder.konten()[0].name.als_str(), "anna");
    assert_eq!(wieder.konten()[0].rolle, Role::Admin);
    assert_eq!(
        wieder.pruefe(b"geheim"),
        Some((0, Role::Admin)),
        "anna trifft ihr passwort"
    );
    assert_eq!(
        wieder.pruefe(b"andres"),
        Some((1, Role::Standard)),
        "bob trifft seins"
    );
    assert_eq!(wieder.pruefe(b"falsch"), None, "falsch bleibt falsch");

    // Das Konto selbst haelt niemals Klartext: Hash != Passwort-Kette.
    let k: &Konto = &wieder.konten()[0];
    assert_ne!(kdf::haerten(b"geheim", &SALZ, k.runden), [0u8; 32]);
    assert_eq!(k.hash, kdf::haerten(b"geheim", &SALZ, k.runden));
}

#[test]
fn frische_lba_ist_leer_nicht_kaputt() {
    let scheibe = RamScheibe::leer(64);
    assert_eq!(
        Kontentop::lies(&scheibe, 1).expect("lesbar"),
        None,
        "alles Null heisst: noch kein Kontentop"
    );
}

#[test]
fn datensatz_prueft_str() {
    let mut top = Kontentop::leer();
    top.fuege_hinzu("anna", Role::Admin, &SALZ, b"geheim", kdf::RUNDEN_DEFAULT)
        .expect("anna");
    let mut block = top.in_bytes().to_vec();
    // Ganze Laenge, Magie, CRC, Fassung, Reservat — jede Biegung ist ein Grund.
    assert!(Kontentop::aus_bytes(&block).expect("erstmal gut").is_some());
    block[402] = 1;
    assert!(matches!(
        Kontentop::aus_bytes(&block),
        Err(NutzerFehler::Datensatz)
    ));
    block[402] = 0;
    block[30] ^= 0xFF; // Inhalt muellt den CRC um
    assert!(matches!(
        Kontentop::aus_bytes(&block),
        Err(NutzerFehler::Datensatz)
    ));
    // Geschmiedete Dauerkappe: Runden ueber der Obergrenze — mit frischem
    // CRC waere das sonst eine DoS-Falle am Login.
    let mut bose = top.in_bytes().to_vec();
    let runden_feld = 8 + 42;
    bose[runden_feld..runden_feld + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    let crc = rossblk::crc32(&bose[..8 + MAX_KONTEN * REKORD_B]);
    bose[8 + MAX_KONTEN * REKORD_B..8 + MAX_KONTEN * REKORD_B + 4]
        .copy_from_slice(&crc.to_le_bytes());
    assert!(matches!(
        Kontentop::aus_bytes(&bose),
        Err(NutzerFehler::Datensatz)
    ));
}

#[test]
fn namen_und_kappen() {
    let mut top = Kontentop::leer();
    for name in ["", "A", "anna m", "anna_m", "x", &"y".repeat(25)] {
        let gut = name == "x" || name == "anna_m";
        let e = top.fuege_hinzu(name, Role::Standard, &SALZ, b"pw", kdf::RUNDEN_DEFAULT);
        assert_eq!(e.is_ok(), gut, "name {name:?}");
    }
    // Doppelname bleibt abgewiesen, auch nach einem Fehlversuch.
    top.fuege_hinzu("zweit", Role::Standard, &SALZ, b"pw", kdf::RUNDEN_DEFAULT)
        .expect("zweit");
    assert!(matches!(
        top.fuege_hinzu("zweit", Role::Admin, &SALZ, b"pw", kdf::RUNDEN_DEFAULT),
        Err(NutzerFehler::NameVorhanden)
    ));
    // Downgrade der Haertung: unter der Kappe wird nichts angelegt.
    assert!(matches!(
        top.fuege_hinzu("dritt", Role::Standard, &SALZ, b"pw", kdf::RUNDEN_MIN - 1),
        Err(NutzerFehler::HaertungSchwach)
    ));
    // Kappe: MAX_KONTEN Konten, dann ist das Top voll.
    let mut voll = Kontentop::leer();
    for i in 0..MAX_KONTEN {
        voll.fuege_hinzu(
            &format!("nutzer{i}"),
            Role::Standard,
            &SALZ,
            b"pw",
            kdf::RUNDEN_DEFAULT,
        )
        .expect("bis zur kappe");
    }
    assert!(matches!(
        voll.fuege_hinzu(
            "sechster",
            Role::Standard,
            &SALZ,
            b"pw",
            kdf::RUNDEN_DEFAULT
        ),
        Err(NutzerFehler::KontenVoll)
    ));
}

// --------------------------------------------------------- SHA-256 und KDF

#[test]
fn sha256_traegt_die_norm_vektoren() {
    // FIPS 180-1 / NIST Known-Answer-Tests.
    assert_eq!(
        hex(&sha256(b"")),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        hex(&sha256(b"abc")),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        hex(&sha256(
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
        )),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
    // Eine Million a — ueber den Stuck-Weg, damit das Pufferwerk zittert.
    let mut s = rossinstall::sha256::Sha256::neu();
    for _ in 0..1000 {
        s.schiebe(&[b'a'; 1000]);
    }
    assert_eq!(
        hex(&s.daumen()),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
}

#[test]
fn kdf_kette_ist_scharf_und_gleich_kz() {
    let a = kdf::haerten(b"passwort", &SALZ, 1_000);
    let b = kdf::haerten(b"passwort", &SALZ, 1_000);
    assert!(kdf::gleich_kz(&a, &b), "gleiche eingaben, gleicher hash");
    assert!(!kdf::gleich_kz(&a, &kdf::haerten(b"anderes", &SALZ, 1_000)));
    assert!(!kdf::gleich_kz(
        &a,
        &kdf::haerten(b"passwort", &[8u8; 16], 1_000)
    ));
    assert!(!kdf::gleich_kz(
        &a,
        &kdf::haerten(b"passwort", &SALZ, 1_001)
    ));
}

fn hex(b: &[u8]) -> String {
    b.iter().fold(String::new(), |mut s, x| {
        use std::fmt::Write as _;
        let _ = write!(s, "{x:02x}");
        s
    })
}
