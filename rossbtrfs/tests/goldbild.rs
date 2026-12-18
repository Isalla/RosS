//! End-to-End gegen das goldene Btrfs-Bild aus `scripts/mkbtrfs.py`.
//!
//! Das Bild baut eine unabhaengige Zweit-Implementierung (Python); dieser
//! Test laesst es durch den Rust-Leser gehen. Treffen beide an denselben
//! Bytes zusammen, ist das Format bestaetigt — nicht selbstbehauptet.
//! Derselbe Stein liegt fest eingeplant im Repository
//! (`testfixtures/btrfs_gold.img`); der Kernel bettet ihn fuers
//! Selbsttest-Banner ein.

use rossblk::BlockDevice;
use rossbtrfs::{Art, BlockError, Btrfs, BtrfsError};

/// RAM-Scheibe: liest das Bild aus der Datei, zaehlt keine Taten.
struct Ram {
    daten: Vec<u8>,
}

impl Ram {
    fn gold() -> Self {
        let daten = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/testfixtures/btrfs_gold.img"
        ))
        .expect("Goldbild im Repository");
        assert_eq!(daten.len() % 512, 0);
        Ram { daten }
    }

    /// LBA einer logischen Byte-Adresse.
    fn lba(log: usize) -> u64 {
        (log / 512) as u64
    }
}

impl BlockDevice for Ram {
    fn block_size(&self) -> usize {
        512
    }
    fn block_count(&self) -> u64 {
        (self.daten.len() / 512) as u64
    }
    fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
        let start = first_lba as usize * 512;
        let ende = start.checked_add(out.len()).ok_or(BlockError::OutOfRange)?;
        if ende > self.daten.len() {
            return Err(BlockError::OutOfRange);
        }
        out.copy_from_slice(&self.daten[start..ende]);
        Ok(())
    }
}

fn gold() -> Btrfs<Ram> {
    Btrfs::oeffnen(Ram::gold(), 0).expect("Goldbild mountet")
}

#[test]
fn mount_liest_superblock_und_karten() {
    let fs = gold();
    let sb = fs.superblock();
    assert_eq!(sb.label, b"ROSS-TEST");
    assert_eq!(sb.generation, 1);
    assert_eq!(sb.sectorsize, 4096);
    assert_eq!(sb.nodesize, 16384);
    assert_eq!(fs.chunk_anzahl(), 3);
}

#[test]
fn wurzel_verzeichnis_zeigt_alle_eingaenge() {
    let fs = gold();
    let eintraege = fs.liste("/").expect("Wurzel listbar");
    let namen: Vec<&[u8]> = eintraege.iter().map(|e| e.name.as_slice()).collect();
    assert_eq!(
        namen,
        vec![
            b".".as_slice(),
            b"..".as_slice(),
            b"unter".as_slice(),
            b"hallo.txt".as_slice(),
            b"daten.bin".as_slice(),
            b"ton.wav".as_slice(),
            b"film-0.jpg".as_slice(),
            b"film-1.jpg".as_slice(),
            b"film-2.jpg".as_slice(),
            b"login.wav".as_slice(),
        ],
        "DIR_INDEX-Reihenfolge"
    );
    for e in &eintraege {
        match e.name.as_slice() {
            b"unter" => assert_eq!(e.art, Art::Verzeichnis),
            b"hallo.txt" => {
                assert_eq!(e.art, Art::Datei);
                assert_eq!(e.groesse, 12);
            }
            b"daten.bin" => {
                assert_eq!(e.art, Art::Datei);
                assert_eq!(e.groesse, 4096);
            }
            b"film-0.jpg" | b"film-2.jpg" => {
                assert_eq!(e.art, Art::Datei);
                assert_eq!(e.groesse, 720);
            }
            b"film-1.jpg" => {
                assert_eq!(e.art, Art::Datei);
                assert_eq!(e.groesse, 723);
            }
            b"login.wav" => {
                assert_eq!(e.art, Art::Datei);
                assert_eq!(e.groesse, 1_843_244);
            }
            _ => {}
        }
    }
}

#[test]
fn inline_datei_und_tiefes_verzeichnis() {
    let fs = gold();
    let mut puffer = [0u8; 64];
    let n = fs.lies_datei("/hallo.txt", &mut puffer).expect("inline");
    assert_eq!(&puffer[..n], b"Hallo Ross!\n");
    let n = fs
        .lies_datei("unter/tief.txt", &mut puffer)
        .expect("tief inline");
    assert_eq!(&puffer[..n], b"tief\n");
}

#[test]
fn reg_datei_mit_pruefsumme_gegen_dem_csum_baum() {
    let fs = gold();
    let mut puffer = vec![0u8; 8192];
    let n = fs.lies_datei("/daten.bin", &mut puffer).expect("REG lesen");
    assert_eq!(n, 4096);
    let erwartet: Vec<u8> = (0..4096).map(|i| ((i * 7 + 13) % 251) as u8).collect();
    assert_eq!(
        &puffer[..n],
        &erwartet[..],
        "Inhalt hinter gepruefter Pruefsumme"
    );

    // Boesewicht: ein Byte im Daten-Sektor (logisch 2 MiB) kippen. Die
    // Metadaten bleiben heil — nur die Datenpruefsumme muss schlagen.
    struct DatenKipper {
        grund: Ram,
    }
    impl BlockDevice for DatenKipper {
        fn block_size(&self) -> usize {
            self.grund.block_size()
        }
        fn block_count(&self) -> u64 {
            self.grund.block_count()
        }
        fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
            self.grund.read_blocks(first_lba, out)?;
            if first_lba == Ram::lba(2 << 20) && !out.is_empty() {
                out[100] ^= 0xFF;
            }
            Ok(())
        }
    }
    let fs = Btrfs::oeffnen(DatenKipper { grund: Ram::gold() }, 0).expect("Mount bleibt sauber");
    let mut puffer = vec![0u8; 8192];
    assert_eq!(
        fs.lies_datei("/daten.bin", &mut puffer),
        Err(BtrfsError::Pruefsumme)
    );
}

#[test]
fn kaputter_baumkopf_scheitert_an_der_pruefsumme() {
    // Ein Bit im Root-Baum-Block (logisch 1 MiB + 16 KiB) — der Mount
    // muss am ersten Baumlesvorgang umfallen, ehe ein Feldwort geglaubt wird.
    struct KopfKipper {
        grund: Ram,
    }
    impl BlockDevice for KopfKipper {
        fn block_size(&self) -> usize {
            self.grund.block_size()
        }
        fn block_count(&self) -> u64 {
            self.grund.block_count()
        }
        fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
            self.grund.read_blocks(first_lba, out)?;
            // Der Baumleser holt einen ganzen Nodesize-Block je Aufruf.
            if first_lba == Ram::lba((1 << 20) + 16384) && out.len() > 5000 {
                out[5000] ^= 0x01;
            }
            Ok(())
        }
    }
    let fs = Btrfs::oeffnen(KopfKipper { grund: Ram::gold() }, 0);
    assert_eq!(fs.err(), Some(BtrfsError::Pruefsumme));
}

#[test]
fn pfad_fehlt_und_puffer_zu_klein_sind_fehler_keine_panik() {
    let fs = gold();
    let mut puffer = vec![0u8; 64];
    assert_eq!(
        fs.lies_datei("/gibt-es-nicht", &mut puffer),
        Err(BtrfsError::PfadNichtGefunden)
    );
    assert_eq!(
        fs.lies_datei("/daten.bin", &mut [0u8; 10]),
        Err(BtrfsError::ZuGross)
    );
    assert_eq!(
        fs.liste("/hallo.txt").err(),
        Some(BtrfsError::KeinVerzeichnis)
    );
    assert_eq!(
        fs.liste("/unter/gibt-es-nicht").err(),
        Some(BtrfsError::PfadNichtGefunden)
    );
}

#[test]
fn info_und_normierte_pfade() {
    let fs = gold();
    let i = fs.info("/daten.bin").expect("info");
    assert_eq!(
        (i.ino, i.art, i.groesse, i.nlink),
        (259, Art::Datei, 4096, 1)
    );
    // Fuehrender Slash, Doppelslash, Punkte: alles neutrale Teile.
    let i2 = fs.info("//unter/../daten.bin").expect("info normiert");
    assert_eq!(i2.ino, 259);
    let wurzel = fs.info("/..").expect("ueber die Wurzel lacht man");
    assert_eq!((wurzel.ino, wurzel.art), (256, Art::Verzeichnis));
}

/// M3-5: Der Ton auf der Goldplatte — Leser und Decoder treffen sich an
/// denselben Bytes. Was rossbtrfs aus `/ton.wav` holt, muss rossmedia
/// rahmenlos lesen koennen; Spieler-Zahl und Spitze sind benannt.
#[test]
fn ton_wav_liest_und_rossmedia_dekodiert_ihn() {
    let fs = gold();
    let i = fs.info("/ton.wav").expect("ton.wav ist da");
    assert_eq!(i.art, Art::Datei);
    let mut puffer = vec![0u8; 8192];
    let n = fs.lies_datei("/ton.wav", &mut puffer).expect("inline-Ton");
    assert_eq!(n, i.groesse as usize, "vollstaendig gelesen");
    let w = rossmedia::dekodieren(&puffer[..n]).expect("Ross-dekodiert-seinen-eigenen-Ton");
    assert_eq!((w.rate, w.kanale), (8000, 1));
    assert_eq!(w.rahmen_zahl(), 2000, "0,25 s bei 8000 Hz");
    assert!(w.spitze() > 7000, "der Sinus hat wirkliche Amplitude");
    // Der Spieler zahlt alle Rahmen und wird fertig.
    let mut sp = rossmedia::Spieler::neu(&w);
    let mut gesamt = 0usize;
    let mut summe_quadrat: i64 = 0;
    while let Some([l, _]) = sp.naechster() {
        gesamt += 1;
        summe_quadrat += i64::from(l) * i64::from(l);
    }
    assert_eq!(gesamt, 2000);
    assert!(sp.ist_fertig());
    // Ein 440-Hz-Sinus ueber exakt 2000 Samples: mittlere Leistung > 0.
    assert!(summe_quadrat / (gesamt as i64) > 1_000_000);
}

/// M3-6: Die Filmrahmen auf der Goldplatte — derselbe Treffpunkt wie bei
/// ton.wav, nur für Bilder: rossbtrfs liest die Bytes, rossvideo malt die
/// Pixel, und zwei Rahmen zeigen Bewegung an der benannten Sonde.
#[test]
fn film_liest_und_rossvideo_dekodiert_ihn() {
    let fs = gold();
    let mut bilder = Vec::new();
    for (name, groesse) in [
        ("/film-0.jpg", 720usize),
        ("/film-1.jpg", 723),
        ("/film-2.jpg", 720),
    ] {
        let i = fs.info(name).expect("film ist da");
        assert_eq!(i.art, Art::Datei);
        assert_eq!(i.groesse as usize, groesse, "{name} groesse");
        let mut puffer = vec![0u8; 4096];
        let n = fs.lies_datei(name, &mut puffer).expect("inline-jpeg");
        assert_eq!(n, groesse, "{name} vollstaendig");
        bilder
            .push(rossvideo::dekodieren(&puffer[..n]).expect("ross-dekodiert-seinen-eigenen-film"));
    }
    for b in &bilder {
        assert_eq!((b.breite, b.hoehe), (64, 48));
    }
    // Bewegung: dieselbe Sonde (2,6) ist in Rahmen 0 rot, in Rahmen 2
    // gruen — die Baender wandern, der Decoder sieht es.
    let (r0, g0, b0) = bilder[0].pixel(2, 6);
    assert!(
        r0 > 150 && g0 < 90 && b0 < 90,
        "0 oben nicht rot: {r0},{g0},{b0}"
    );
    let (r2, g2, b2) = bilder[2].pixel(2, 6);
    assert!(g2 > 120 && r2 < 90, "2 oben nicht gruen: {r2},{g2},{b2}");
    assert!(
        bilder[0].unterschied(&bilder[2]).unwrap() > 20,
        "kein unterschied"
    );
}

/// M3-7: Der Greeting-Klang — erstes mehrsektriges REG-Extent im Goldbild.
/// Bewiesen wird beides: dass alle 451 Sektor-Pruefsummen durchgehen und
/// dass eine einzige gebogene Datenbyte davon erwischt wird.
#[test]
fn login_wav_liest_bytegleich_und_csum_eroescht_faelschung() {
    let vorlage = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../scripts/fixtures/login.wav"
    ))
    .expect("login.wav-Vorlage im Repository");
    assert_eq!(vorlage.len(), 1_843_244);

    let fs = gold();
    let i = fs.info("/login.wav").expect("login.wav ist da");
    assert_eq!(i.art, Art::Datei);
    assert_eq!(i.groesse as usize, vorlage.len());
    let mut puffer = vec![0u8; vorlage.len()];
    let n = fs
        .lies_datei("/login.wav", &mut puffer)
        .expect("REG-Extent gelesen");
    assert_eq!(n, vorlage.len(), "vollstaendig");
    assert_eq!(puffer, vorlage, "bytegleich durch 451 Csum-Sektoren");

    // Fälschung: ein Byte tief in Sektor 200 des Extents (physikalisch
    // identisch zur logischen Adresse — das Bild bildet identity).
    let mut daten = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/testfixtures/btrfs_gold.img"
    ))
    .expect("Goldbild");
    daten[3 * 1024 * 1024 + 200 * 4096 + 17] ^= 0xFF;
    let fs = Btrfs::oeffnen(Ram { daten }, 0).expect("mountet weiter");
    let mut puffer = vec![0u8; vorlage.len()];
    assert_eq!(
        fs.lies_datei("/login.wav", &mut puffer),
        Err(BtrfsError::Pruefsumme),
        "ein gebogenes Byte muss an der Pruefsumme scheitern"
    );
}
