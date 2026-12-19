//! Pin-Test des Plattenwegs (M4-6/M4-8): das von `scripts/mkbtrfs.py
//! --modelle` eingebettete Mini-GGUF (Kopf **und** Tensor-Tafel) laeuft
//! durch dieselbe Kette, die der Kernel unter `mod modelle` beschreitet
//! — Btrfs-Leser, rossmodell-Lager, Auswahl, CLI-Wort. Und seit M4-8
//! darueber hinaus bis zum echten Redner: das Python-Bild spricht mit
//! Ross' eigenem Vorwaertspfad. Das Bild ist Zweit-Implementierung
//! (Python), der Leser Erst-Implementierung (Rust): treffen sie an
//! denselben Bytes zusammen, sitzt der Plattenweg, bevor er Boot-Zeit
//! kostet.

use rossblk::BlockDevice;
use rossbtrfs::{Art, Btrfs};
use rossmodell::lager::{Auswahl, BAUART, KOPF_MIN};
use rossmodell::{ausfuehren, Lager};

/// RAM-Scheibe: liest das Bild aus dem Repository — derselbe Trager wie
/// im Paket-Bild-Test.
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

/// Das Bild: `python3 scripts/mkbtrfs.py --modelle
/// rossmodell/testfixtures/modelle_gold.img`.
const BILD: &[u8] = include_bytes!("../testfixtures/modelle_gold.img");

/// Die Ablage liegt, wo der Kernel-Leser sie sucht, und traegt genau ein
/// GGUF — als Datei, nicht als Verzeichnis.
#[test]
fn ablage_ist_gelesen_wie_der_kernel_sie_liesst() {
    let scheibe = Ram { daten: BILD };
    let fs = Btrfs::oeffnen(&scheibe as &dyn BlockDevice, 0).expect("modelle_gold.img mounten");
    let eintraege = fs.liste("/Modelle").expect("/Modelle listbar");
    let dateien: Vec<(String, u64)> = eintraege
        .iter()
        .filter(|e| e.art == Art::Datei)
        .map(|e| {
            (
                String::from_utf8(e.name.clone()).expect("ASCII-Name"),
                e.groesse,
            )
        })
        .collect();
    assert_eq!(dateien.len(), 1, "{dateien:?}");
    let (name, groesse) = &dateien[0];
    assert_eq!(name, "mini.gguf");
    assert!(
        *groesse >= KOPF_MIN,
        "mini.gguf ist zu kurz fuer einen Kopf"
    );
    assert!(
        *groesse < 1 << 16,
        "Kopf-Bild bleibt klein: {groesse} Bytes"
    );
}

/// Volle Kette am echten Bild: Bytes von der Scheibe, Lager, Auswahl,
/// CLI — Wort fuer Wort dieselbe Ordnung wie im Kernel-Andock.
#[test]
fn platte_lager_auswahl_runderlauf() {
    let scheibe = Ram { daten: BILD };
    let fs = Btrfs::oeffnen(&scheibe as &dyn BlockDevice, 0).expect("mount");
    let mut puffer = vec![0u8; 1 << 16];
    let n = fs
        .lies_datei("/Modelle/mini.gguf", &mut puffer)
        .expect("mini.gguf lesen");
    puffer.truncate(n);

    let lager = Lager::lesen(&[(String::from("/Modelle/mini.gguf"), puffer)], 1 << 24);
    assert!(lager.abgelehnt().is_empty(), "{:?}", lager.abgelehnt());
    assert_eq!(lager.inventar().len(), 1);
    let sicht = &lager.inventar()[0];
    assert_eq!(sicht.name, "mini", "Stamm ohne Pfad und Endung");
    assert_eq!(sicht.baumuster, BAUART);
    assert_eq!(sicht.umfang, Some(11));
    assert_eq!(sicht.groesse, n as u64);

    // Auswahl und Paritaet: das CLI-Wort ist das Kartenwort.
    let mut wahl = Auswahl::neu();
    assert_eq!(wahl.wort(&lager), "kein Modell gewaehlt.");
    let antwort = ausfuehren(&lager, &mut wahl, "modell setzen mini");
    assert_eq!(
        wort_gleich_karte(&antwort, &lager, &wahl),
        Some(()),
        "{antwort}"
    );
}

/// Das „gesetzt:"-Wort der Konsole traegt genau die Karten-Anzeige —
/// ein String, zwei Medien (§18).
fn wort_gleich_karte(antwort: &str, lager: &Lager, wahl: &Auswahl) -> Option<()> {
    let anzeige = lager.sicht("mini")?.anzeige();
    let w = wahl.gewaehlt()?;
    if w == "mini"
        && antwort == format!("gesetzt: {anzeige}.\n")
        && wahl.wort(lager) == format!("gewaehlt: {anzeige}")
    {
        Some(())
    } else {
        None
    }
}

/// Der Boot-Beweis in Kleinformat auf dem Wirt (M4-8): das Python-Bild
/// von der Scheibe durch Ross' eigenen Stapel — Vorwaertspfad, Vokabel
/// und Schlauch richten den Sprecher auf, und eine echte Bitte spricht.
/// Trifft die Zweit-Implementierung (Python-Gewichte) nicht exakt auf
/// die Erst-Implementierung (Rust-Lader) auf, scheitert diese Probe —
/// lange bevor QEMU anlaeuft.
#[test]
fn python_bild_spricht_mit_echtem_redner() {
    use rossai::dienst::Redner;
    use rossai::sprecher::Sprecher;
    let scheibe = Ram { daten: BILD };
    let fs = Btrfs::oeffnen(&scheibe as &dyn BlockDevice, 0).expect("mount");
    let mut puffer = vec![0u8; 1 << 20];
    let n = fs
        .lies_datei("/Modelle/mini.gguf", &mut puffer)
        .expect("mini.gguf lesen");
    puffer.truncate(n);
    let mut rot = Sprecher::neu(&puffer, 21).expect("Python-Bild spricht");
    let (text, token) = rot.rede(1, "ab cd ef", 4).expect("Rede gelingt");
    assert_eq!(token, 4, "das Schrittbudget zahlt aus");
    assert!(!text.is_empty(), "die Rede hat Worte");
    // Festgelegtheit: dasselbe Bild, derselbe Redner-Pfad — dieselbe Rede.
    let mut zweiter = Sprecher::neu(&puffer, 21).expect("Bild spricht erneut");
    assert_eq!(
        zweiter.rede(1, "ab cd ef", 4).expect("Rede gelingt"),
        (text, token),
        "zwei Sprecher, eine Rede"
    );
}
