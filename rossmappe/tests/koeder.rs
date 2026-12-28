//! Wirt-Integrationstests für das Köderfeld (M16-2/S-6, docs/34 §13-Tor 4):
//! Lockvögel sind benannte Attrappen, ihr Antreffen ist ein Ereignis, die
//! Tarpit bremst und meldet — und kein legitimer Pfad läuft in eine Hemmung.

use rossblk::{BlockDevice, BlockError};
use rossmappe::mappe::{LBA_BYTES, VERZ_A_ABSTAND, VERZ_B_ABSTAND};
use rossmappe::waechter::{HEMM_GRUND_MS, HEMM_KAPPE_MS, KAPPE, MAX_VERURSACHER};
use rossmappe::{Fehler, Mappe, Waechter};

const LBA: usize = LBA_BYTES;

/// Attrappen-Kennung — §13-Tor 4 verlangt: der Inhalt sagt selbst, dass er
/// kein Wert ist.
const ATTRAPPE: &[u8] = b"Attrappe: Ross-Koederfeld (docs/34). Kein Wert. Antreffen meldet.";

struct Ram {
    b: Vec<u8>,
}

impl Ram {
    fn neu(lbas: u64) -> Ram {
        Ram {
            b: vec![0u8; lbas as usize * LBA],
        }
    }
    /// kippt ein Bit im Verzeichnisblock `lba` (CRC-Schutz prüfen).
    fn riss(&mut self, lba: u64, byte: usize) {
        self.b[lba as usize * LBA + byte] ^= 0x80;
    }
}

impl BlockDevice for Ram {
    fn block_size(&self) -> usize {
        LBA
    }
    fn block_count(&self) -> u64 {
        (self.b.len() / LBA) as u64
    }
    fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
        if out.is_empty() || !out.len().is_multiple_of(LBA) {
            return Err(BlockError::BadLength);
        }
        let a = first_lba as usize * LBA;
        let e = match a.checked_add(out.len()) {
            Some(x) => x,
            None => return Err(BlockError::OutOfRange),
        };
        if e > self.b.len() {
            return Err(BlockError::OutOfRange);
        }
        out.copy_from_slice(&self.b[a..e]);
        Ok(())
    }
    fn write_blocks(&mut self, first_lba: u64, data: &[u8]) -> Result<(), BlockError> {
        if data.is_empty() || !data.len().is_multiple_of(LBA) {
            return Err(BlockError::BadLength);
        }
        let a = first_lba as usize * LBA;
        let e = match a.checked_add(data.len()) {
            Some(x) => x,
            None => return Err(BlockError::OutOfRange),
        };
        if e > self.b.len() {
            return Err(BlockError::OutOfRange);
        }
        self.b[a..e].copy_from_slice(data);
        Ok(())
    }
}

fn frische_mappe() -> Mappe<'static, Ram> {
    let ram: &'static mut Ram = Box::leak(Box::new(Ram::neu(4096)));
    Mappe::formatieren(ram, 0).expect("frisches Medium formatoert sich")
}

#[test]
fn koeder_wird_sichtbar_und_kennt_sich_selbst() {
    let mut m = frische_mappe();
    m.lege_an("ross-nutzer", "notizen.txt", b"echt", 10)
        .unwrap();
    m.lege_koeder("ross-verwaltung", ".steuererkennungen.txt", ATTRAPPE, 10)
        .unwrap();
    // Sichtbar wie jede Datei — der Angreifer sieht keinen Unterschied ...
    let liste = m.liste();
    let namen: Vec<&str> = liste.iter().map(|i| i.name.as_str()).collect();
    assert!(namen.contains(&".steuererkennungen.txt"));
    assert!(namen.contains(&"notizen.txt"));
    // ... aber die Kennzeichnung sitzt im Satz und meldet sich Ross-seitig.
    assert!(m.tritt_bei(".steuererkennungen.txt"));
    assert!(!m.tritt_bei("notizen.txt"));
    assert_eq!(m.zehle_koeder(), 1);
    assert!(m.info(".steuererkennungen.txt").unwrap().koeder);
    assert!(!m.info("notizen.txt").unwrap().koeder);
}

#[test]
fn trefferserie_bremst_stufenweise_und_endet_bei_der_kappe() {
    let mut m = frische_mappe();
    m.lege_koeder("ross-verwaltung", ".lockvogel", ATTRAPPE, 10)
        .unwrap();
    let mut erwartet = 0u64;
    for i in 0..30u32 {
        let t = u64::from(i) * 100;
        let (_, daten, trip) = m.lies_als("ki-rolle", ".lockvogel", t).unwrap();
        assert!(trip, "Treffer {i} muss melden — der Köder liegt noch");
        assert_eq!(daten, ATTRAPPE, "der Leser bekommt die Bytes, kein Streich");
        erwartet = if erwartet == 0 {
            HEMM_GRUND_MS
        } else {
            erwartet.saturating_mul(2).min(HEMM_KAPPE_MS)
        };
        assert_eq!(m.waechter().hemmzeit("ki-rolle"), erwartet);
    }
    // Nach vielen Treffern gilt weiter exakt die Kappe — nie Überlauf, nie mehr.
    assert_eq!(m.waechter().hemmzeit("ki-rolle"), HEMM_KAPPE_MS);
}

#[test]
fn normaler_nutzer_laeuft_nicht_in_die_tarpit() {
    // docs/34-Abnahme: „kein legitimer Nutzerpfad läuft in eine Tarpit".
    let mut m = frische_mappe();
    for i in 0..20u32 {
        let name = format!("akte-{i:02}.txt");
        m.lege_an("ross-nutzer", &name, b"zeile", u64::from(i) * 50)
            .unwrap();
    }
    m.lege_koeder("ross-verwaltung", ".lockvogel", ATTRAPPE, 10)
        .unwrap();
    for i in 0..20u32 {
        let name = format!("akte-{i:02}.txt");
        let (_, _, trip) = m
            .lies_als("ross-nutzer", &name, 5_000 + u64::from(i))
            .unwrap();
        assert!(!trip, "eigene Dateien sind kein Köder");
    }
    assert_eq!(m.waechter().hemmzeit("ross-nutzer"), 0);
}

#[test]
fn koeder_treffer_zaehlt_nicht_als_tat() {
    // S-2 zählt Änderungen; Lesen ist keine. Wer den Köder 100-mal anfasst,
    // darf danach trotzdem noch bis zur Kappe schreiben.
    let mut m = frische_mappe();
    m.lege_koeder("ross-verwaltung", ".lockvogel", ATTRAPPE, 10)
        .unwrap();
    for i in 0..100u32 {
        m.lies_als("ki-rolle", ".lockvogel", u64::from(i)).unwrap();
    }
    for i in 0..KAPPE {
        let name = format!("arbeit-{i:03}.txt");
        m.lege_an("ki-rolle", &name, b"x", 10_000 + u64::from(i))
            .expect("Lesetreffer dürfen die Schreibrate nicht vorbelasten");
    }
}

#[test]
fn entlastung_hebt_sturm_und_hemmung_gemeinsam() {
    let mut m = frische_mappe();
    m.lege_koeder("ross-verwaltung", ".lockvogel", ATTRAPPE, 10)
        .unwrap();
    m.lies_als("ki-rolle", ".lockvogel", 10).unwrap();
    assert_eq!(m.waechter().hemmzeit("ki-rolle"), HEMM_GRUND_MS);
    assert!(m.waechter_mut().entschaerfen("ki-rolle"));
    // §13-Tor 2: die Verwaltungsentlassung ist die eine Bewegung, die beides
    // löst — Sperre wie Tarpit.
    assert_eq!(m.waechter().hemmzeit("ki-rolle"), 0);
    let (_, _, trip) = m.lies_als("ki-rolle", ".lockvogel", 20).unwrap();
    assert!(
        trip,
        "der Köder liegt weiter — die Entlassung endet die Hemmung"
    );
    assert_eq!(
        m.waechter().hemmzeit("ki-rolle"),
        HEMM_GRUND_MS,
        "und wächst neu von der Grundstufe"
    );
}

#[test]
fn kennzeichnung_sitzt_hinter_der_crc_beider_kopien() {
    // Ein gekipptes Flag-Bit ist Müll, kein „Köder wird Wert" und kein Raten.
    let ram: &'static mut Ram = Box::leak(Box::new(Ram::neu(4096)));
    {
        let mut m = Mappe::formatieren(ram, 0).unwrap();
        m.lege_koeder("ross-verwaltung", ".lockvogel", ATTRAPPE, 10)
            .unwrap();
    }
    // Erst die Rückkehr über dieselbe Scheibe: Kennzeichnung bleibt.
    {
        let m = Mappe::oeffnen(ram, 0).unwrap();
        assert!(m.tritt_bei(".lockvogel"));
        assert_eq!(m.lies(".lockvogel").unwrap().1, ATTRAPPE);
    }
    // Dann der Riss durch beide Kopien: unlesbar, benannt — nie ein Bild ohne
    // Kennzeichnung erfinden.
    // Byte 16 = Flag-Byte des ersten Satzes: genau die Köder-Kennzeichnung.
    ram.riss(VERZ_A_ABSTAND, 16);
    ram.riss(VERZ_B_ABSTAND, 16);
    let f = Mappe::oeffnen(ram, 0)
        .err()
        .expect("beide Kopien müll sind benannt");
    assert_eq!(f, Fehler::Unlesbar);
}

#[test]
fn uberschreiben_nimmt_den_koeder_aus_dem_dienst() {
    // §13-Tor 4: die Kennzeichnung muss zur Wahrheit passen — echte Bytes
    // unter Köder-Flag wären ein Wort-Fehler, also endet der Köder mit ihnen.
    let mut m = frische_mappe();
    m.lege_koeder("ross-verwaltung", ".lockvogel", ATTRAPPE, 10)
        .unwrap();
    m.ersetze("ross-verwaltung", ".lockvogel", b"echter inhalt", 20)
        .unwrap();
    assert!(!m.tritt_bei(".lockvogel"));
    assert_eq!(m.zehle_koeder(), 0);
    let (_, daten, trip) = m.lies_als("ki-rolle", ".lockvogel", 30).unwrap();
    assert!(!trip);
    assert_eq!(daten, b"echter inhalt");
}

#[test]
fn fremde_ruehren_den_koeder_nicht_an() {
    let mut m = frische_mappe();
    m.lege_koeder("ross-verwaltung", ".lockvogel", ATTRAPPE, 10)
        .unwrap();
    assert_eq!(
        m.ersetze("ki-rolle", ".lockvogel", b"x", 20).err(),
        Some(Fehler::FremdesEigentum)
    );
    assert_eq!(
        m.benenne_um("ki-rolle", ".lockvogel", "umbenannt", 20)
            .err(),
        Some(Fehler::FremdesEigentum)
    );
    assert_eq!(
        m.loesche("ki-rolle", ".lockvogel", 20).err(),
        Some(Fehler::FremdesEigentum)
    );
    assert!(m.tritt_bei(".lockvogel"), "der Köder liegt unverändert");
}

#[test]
fn unnennter_leser_hat_keinen_beobachteten_weg() {
    let mut m = frische_mappe();
    m.lege_koeder("ross-verwaltung", ".lockvogel", ATTRAPPE, 10)
        .unwrap();
    // Großbuchstaben, Schrägstrich, Leere — alle außerhalb des Nennungsraums.
    for leser in ["KI-Rolle", "pfad/leser", ""] {
        assert_eq!(
            m.lies_als(leser, ".lockvogel", 10).err(),
            Some(Fehler::KeinLeser),
            "Leser {leser:?} ist nicht nennbar"
        );
    }
    // Der unbenannte Weg bleibt offen (Rescue, Werkzeuge) — meldet nur nie.
    assert!(m.lies(".lockvogel").is_ok());
}

#[test]
fn volle_akteurtafel_versteckt_keinen_treffer() {
    // Fail-offen gebremst: ist kein Akteurplatz mehr frei, kann die Hemmung
    // nicht zählen — der Fund wird trotzdem gemeldet (S-3).
    let mut w = Waechter::neu();
    for i in 0..MAX_VERURSACHER {
        assert!(w.koeder_treffer(&format!("leser-{i}"), 10).is_some());
    }
    assert_eq!(
        w.koeder_treffer("leser-dazu", 10),
        None,
        "der 17. Leser findet keinen Platz"
    );
    let mut m = frische_mappe();
    m.lege_koeder("ross-verwaltung", ".lockvogel", ATTRAPPE, 10)
        .unwrap();
    for i in 0..MAX_VERURSACHER {
        m.lies_als(&format!("leser-{i}"), ".lockvogel", 10).unwrap();
    }
    let (_, _, trip) = m.lies_als("leser-dazu", ".lockvogel", 10).unwrap();
    assert!(trip, "voller Wächter darf den Fund nicht unsichtbar machen");
    assert_eq!(
        m.waechter().hemmzeit("leser-dazu"),
        0,
        "und zählt ihn nicht"
    );
}

#[test]
fn grabmal_trifft_nicht_und_bleibt_grab() {
    // Ein gelöschter Lockvogel ist ein Grabmal: kein Antreffen, kein Lesen
    // über den Namensweg — die Bytes bleiben dem Rescue.
    let mut m = frische_mappe();
    m.lege_koeder("ross-verwaltung", ".lockvogel", ATTRAPPE, 10)
        .unwrap();
    m.loesche("ross-verwaltung", ".lockvogel", 20).unwrap();
    assert!(!m.tritt_bei(".lockvogel"));
    assert_eq!(m.zehle_koeder(), 0);
    assert_eq!(
        m.lies_als("ki-rolle", ".lockvogel", 30).err(),
        Some(Fehler::NichtGefunden)
    );
}

#[test]
fn koeder_legen_zaehlt_als_verwaltungstat() {
    // Das Legen ist eine Tat: es läuft durch den Wächter wie jede Änderung.
    let mut m = frische_mappe();
    for i in 0..KAPPE {
        m.lege_koeder(
            "ross-verwaltung",
            &format!(".vogel-{i:03}"),
            ATTRAPPE,
            10 + u64::from(i),
        )
        .unwrap();
    }
    let f = m
        .lege_koeder("ross-verwaltung", ".vogel-64", ATTRAPPE, 20)
        .expect_err("Kappe + 1 legt nicht mehr");
    match f {
        Fehler::Sturm(s) => assert_eq!(s.zaehler, KAPPE + 1),
        other => panic!("Sturm erwartet, kam: {other:?}"),
    }
    // Und die Absage schrieb nichts: 64 Vögel, nicht 65.
    assert_eq!(m.zehle_koeder(), KAPPE as usize);
}
