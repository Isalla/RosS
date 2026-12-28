//! Wirt-Integrationstests für die Mappe (M16-0): echter Blockzugriff auf ein
//! RAM-Medium, wahre Krypto-arme Strukturprüfung — inklusive des aus docs/23
//! überlieferten Beweises: **ein Ross-Skript feuert 1000 Schreibvorgänge und
//! der Wächter nennt es beim Namen.**

use rossblk::{BlockDevice, BlockError};
use rossmappe::mappe::{DATEN_ABSTAND, LBA_BYTES, MAX_DATEIEN, VERZ_A_ABSTAND, VERZ_B_ABSTAND};
use rossmappe::waechter::{FENSTER_MS, KAPPE};
use rossmappe::{Aenderung, Aktion, Fehler, Mappe, Waechter};

const LBA: usize = LBA_BYTES;

/// RAM-Medium mit Schreibrecht (wie `rossbtrfs/tests/goldbild.rs`, nur eben
/// beschreibbar — die State-Partition ist schreibbar, §8).
struct Ram {
    b: Vec<u8>,
}

impl Ram {
    fn neu(lbas: u64) -> Ram {
        Ram {
            b: vec![0u8; lbas as usize * LBA],
        }
    }
    fn schreib_roh(&mut self, lba: u64, daten: &[u8]) {
        let a = lba as usize * LBA;
        self.b[a..a + daten.len()].copy_from_slice(daten);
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

/// 1 MiB State-Partition am Anfang eines 2 MiB-Mediums (wie die echte Geometrie:
/// 2048 LBAs, Mappe braucht 1184 davon).
fn state_medien() -> Ram {
    Ram::neu(4096)
}

fn frische_mappe() -> Mappe<'static, Ram> {
    // Tests dürfen leaking: die Mappe leiht das Medium, der Test hält es fest.
    let ram: &'static mut Ram = Box::leak(Box::new(state_medien()));
    Mappe::formatieren(ram, 0).expect("frisches Medium formatoert sich")
}

/// Frisches Medium, das der **Test** in Händen behält (für Riss-Proben).
fn frisches_medien() -> Ram {
    state_medien()
}

fn name_nummer(basis: &str, i: usize) -> String {
    let mut s = String::from(basis);
    let z = i.to_string();
    for _ in z.len()..4 {
        s.push('0');
    }
    s.push_str(&z);
    s.push_str(".rp");
    s
}

// ---- Grundbetrieb ---------------------------------------------------------

#[test]
fn frisches_medium_sagt_unformatiert_nicht_leer() {
    // Das Null-Reservat einer frischen Scheibe ist kein leeres Regal — es ist
    // eine benannte Aussage: hier liegt (noch) keine Mappe.
    let mut ram = frisches_medien();
    let e = Mappe::oeffnen(&mut ram, 0)
        .err()
        .expect("frisch ist nicht geöffnet");
    assert_eq!(e, Fehler::Unformatiert);
}

#[test]
fn formatieren_und_wieder_oefnen() {
    let mut ram = frisches_medien();
    {
        let mut m = Mappe::formatieren(&mut ram, 0).unwrap();
        assert_eq!(m.stand(), (0, 0, 0));
        assert_eq!(m.liste().len(), 0);
        assert_eq!(m.lege_an("anna", "notiz.rp", b"hallo mappe", 10), Ok(1));
    }
    let m = Mappe::oeffnen(&mut ram, 0).expect("angelegte Mappe oeffnet wieder");
    let (info, daten) = m.lies("notiz.rp").expect("notiz liegt noch");
    assert_eq!(daten, b"hallo mappe");
    assert_eq!(info.urheber, "anna");
    assert_eq!(info.laenge, 11);
    assert_eq!(m.stand().2, 1);
    drop(m);
    // Doppel-Formatieren ist kein Nebenprodukt: es wird benannt abgewiesen.
    assert_eq!(
        Mappe::formatieren(&mut ram, 0).err(),
        Some(Fehler::Formatiert)
    );
}

#[test]
fn umschreiben_umbenennen_loeschen_und_grab() {
    let mut m = frische_mappe();
    m.lege_an("anna", "a.txt", b"eins", 0).unwrap();
    m.ersetze("anna", "a.txt", b"zwei!", 100).unwrap();
    assert_eq!(m.lies("a.txt").unwrap().1, b"zwei!");
    m.benenne_um("anna", "a.txt", "b.txt", 200).unwrap();
    assert_eq!(m.lies("a.txt").err(), Some(Fehler::NichtGefunden));
    assert_eq!(m.lies("b.txt").unwrap().1, b"zwei!");
    // Umbenennen auf einen vergebenen Name: benannte Absage.
    m.lege_an("anna", "c.txt", b"drei", 300).unwrap();
    assert_eq!(
        m.benenne_um("anna", "b.txt", "c.txt", 400).err(),
        Some(Fehler::Existiert)
    );
    m.loesche("anna", "b.txt", 500).unwrap();
    assert_eq!(m.lies("b.txt").err(), Some(Fehler::NichtGefunden));
    assert_eq!(m.liste().len(), 1);
    // Grab mal: Name wieder frei, Tafelplatz bleibt belegt (kein Wachsen durch Loesch-Sturm).
    m.lege_an("anna", "b.txt", b"neu", 600).unwrap();
    assert_eq!(m.liste().len(), 2);
}

#[test]
fn fremdes_eigentum_bleibt_unangetastet() {
    let mut m = frische_mappe();
    m.lege_an("anna", "geheim.txt", b"anns", 0).unwrap();
    assert_eq!(
        m.ersetze("boris", "geheim.txt", b"boris!", 10).err(),
        Some(Fehler::FremdesEigentum)
    );
    assert_eq!(
        m.benenne_um("boris", "geheim.txt", "meins.txt", 20).err(),
        Some(Fehler::FremdesEigentum)
    );
    assert_eq!(
        m.loesche("boris", "geheim.txt", 30).err(),
        Some(Fehler::FremdesEigentum)
    );
    // Und Annas Datei ist byte-genau die alte.
    assert_eq!(m.lies("geheim.txt").unwrap().1, b"anns");
    // Doppelname ueber alle Urheber: zweiter Besitzer bekommt Existiert.
    assert_eq!(
        m.lege_an("boris", "geheim.txt", b"x", 40).err(),
        Some(Fehler::Existiert)
    );
}

// ---- Feste Kappen ---------------------------------------------------------

#[test]
fn datei_kappe_und_tafel_kappe_und_platzetat() {
    let mut m = frische_mappe();
    let dick = vec![7u8; 16 * 1024 + 1];
    assert_eq!(
        m.lege_an("anna", "dick.rp", &dick, 0).err(),
        Some(Fehler::ZuGross)
    );
    // Tafel fuellen (64 Saetze): Zeiten ueber Fenster hinweg, damit nicht der
    // Waechter vorher anspringt — hier geht es um die Tafelkappe selbst.
    for i in 0..MAX_DATEIEN {
        let zeit = (i as u64) * (FENSTER_MS + 1);
        m.lege_an("anna", &name_nummer("datei-", i), b"x", zeit)
            .expect("bis zur Tafelgroesse geht alles durch");
    }
    assert_eq!(m.liste().len(), MAX_DATEIEN);
    assert_eq!(
        m.lege_an("anna", "eine.zu.viel", b"x", 0).err(),
        Some(Fehler::Voll)
    );
    // Platzetat: 32 Dateien a 16 KiB fuellen die 512 KiB; die 33. findet keinen
    // zusammenhaengenden Rest — benannt, nicht mysterioes.
    let mut m2 = frische_mappe();
    let voll = vec![9u8; 16 * 1024];
    for i in 0..32 {
        let zeit = (i as u64) * (FENSTER_MS + 1);
        m2.lege_an("anna", &name_nummer("full-", i), &voll, zeit)
            .unwrap();
    }
    assert_eq!(
        m2.lege_an("anna", "full-9999.rp", &voll, 999 * (FENSTER_MS + 1))
            .err(),
        Some(Fehler::Voll)
    );
}

#[test]
fn namen_ohne_nennungsraum_werden_abgewiesen() {
    let mut m = frische_mappe();
    for bad in [
        "",
        "GROSS.rp",
        "mit leer.rp",
        "pfad/x",
        "punkt.',.rp",
        &"a".repeat(49),
    ] {
        assert_eq!(
            m.lege_an("anna", bad, b"x", 0).err(),
            Some(Fehler::NameUngueltig),
            "Name {bad:?} haette abgewiesen werden muessen"
        );
    }
    assert_eq!(
        m.lege_an("Annas", "ok.rp", b"x", 0).err(),
        Some(Fehler::NameUngueltig)
    );
    // Der versteckte Lockvogel-Punkt am Anfang ist ausdruecklich erlaubt.
    m.lege_an("anna", ".lockvogel", b"attrappe", 0).unwrap();
    assert_eq!(m.lies(".lockvogel").unwrap().1, b"attrappe");
}

// ---- Strenge beim Lesen: kein Rat, nie stilles „leer" ----------------------

#[test]
fn gerissenes_verzeichnis_a_lebt_aus_kopie_b_weiter() {
    let mut ram = frisches_medien();
    {
        let mut m = Mappe::formatieren(&mut ram, 0).unwrap();
        m.lege_an("anna", "fest.rp", b"halten", 0).unwrap();
    }
    // Kopie A mitten zerreissen (wie ein Riss beim Schreiben).
    ram.schreib_roh(VERZ_A_ABSTAND, b"MUUU");
    let mut m = Mappe::oeffnen(&mut ram, 0).expect("B traegt noch");
    assert_eq!(m.lies("fest.rp").unwrap().1, b"halten");
    // Nach der naechsten Transaktion holt B wieder auf.
    m.lege_an("anna", "frisch.rp", b"neu", 10).unwrap();
    drop(m);
    let _ = Mappe::oeffnen(&mut ram, 0).expect("beide Kopien wieder sync");
}

#[test]
fn beide_verzeichnisse_muell_ist_unlesbar() {
    let mut ram = frisches_medien();
    {
        let mut m = Mappe::formatieren(&mut ram, 0).unwrap();
        m.lege_an("anna", "wert.rp", b"beweis", 0).unwrap();
    }
    ram.schreib_roh(VERZ_A_ABSTAND + 1, b"Muell");
    ram.schreib_roh(VERZ_B_ABSTAND + 2, b"Muell");
    assert_eq!(
        Mappe::oeffnen(&mut ram, 0).err(),
        Some(Fehler::Unlesbar),
        "Rescue ist am Zug, nie Raten"
    );
}

#[test]
fn geaenderte_datei_bytes_fliegen_auf_pruefsumme_raus() {
    let mut ram = frisches_medien();
    {
        let mut m = Mappe::formatieren(&mut ram, 0).unwrap();
        m.lege_an("anna", "beleg.rp", b"unveraenderlich", 0)
            .unwrap();
    }
    // Erste Datei beginnt bei LBA 0 des Datenraums — dort faelschen.
    ram.schreib_roh(DATEN_ABSTAND, b"gefaelscht, noch langer");
    let m = Mappe::oeffnen(&mut ram, 0).unwrap();
    assert_eq!(m.lies("beleg.rp").err(), Some(Fehler::Beschadigt));
}

#[test]
fn halb_gueltiges_crc_feld_liest_nicht() {
    // Ein Byte im CRC-tragenden Teil kappt die Pruefsumme — das Verzeichnis
    // ist Muell, egal wie gueltig alles andere wirkt. RAM schreibt nur
    // LBA-weise, also lesen-aendern-schreiben.
    let mut ram = frisches_medien();
    {
        let mut m = Mappe::formatieren(&mut ram, 0).unwrap();
        m.lege_an("anna", "r.rp", b"x", 0).unwrap();
    }
    let mut block = [0u8; LBA];
    ram.read_blocks(VERZ_A_ABSTAND, &mut block).unwrap();
    block[7] ^= 0xFF; // liegt im Feld der Verzeichnisfolge, vor dem CRC
    ram.write_blocks(VERZ_A_ABSTAND, &block).unwrap();
    // A ist damit ungueltig — B traegt (die Mappe laeuft weiter, ehrlich).
    {
        let m = Mappe::oeffnen(&mut ram, 0).expect("B traegt");
        assert_eq!(m.lies("r.rp").unwrap().1, b"x");
    }
    // Und beide Kopien erwischt: Unlesbar, Rescue ist am Zug.
    ram.read_blocks(VERZ_B_ABSTAND, &mut block).unwrap();
    block[7] ^= 0xFF;
    ram.write_blocks(VERZ_B_ABSTAND, &block).unwrap();
    assert_eq!(
        Mappe::oeffnen(&mut ram, 0).err(),
        Some(Fehler::Unlesbar),
        "beide Kopien gleich kaputt ist kein Grund zum Raten"
    );
}

// ---- Der Wächter im zentralen Haken ---------------------------------------

#[test]
fn waechter_erkent_den_sturm_und_nennt_den_akteur() {
    let mut m = frische_mappe();
    let mut sturm_bei = None;
    for i in 0..(KAPPE as usize + 1) {
        match m.lege_an("skript.sturm", &name_nummer("beute-", i), b"x", 1_000) {
            Ok(_) => {}
            Err(Fehler::Sturm(s)) => {
                sturm_bei = Some((i, s.verursacher().to_string(), s.grund().to_string()));
                break;
            }
            Err(f) => panic!("unerwartete Absage: {f:?}"),
        }
    }
    let (i, ursprung, grund) = sturm_bei.expect("bei Kappe+1 muss Sturm kommen");
    assert_eq!(i, KAPPE as usize);
    assert_eq!(ursprung, "skript.sturm");
    assert_eq!(grund, "Aenderungsrate ueber der Kappe");
    // S-5: die Absage selbst hat nichts geschrieben — Datei 65 existiert nicht.
    assert_eq!(m.liste().len(), KAPPE as usize);
    assert_eq!(m.info(&name_nummer("beute-", KAPPE as usize)), None);
    // Sturm bleibt stehen: auch nach Fristablauf schreibt der Akteur nicht.
    assert!(matches!(
        m.lege_an("skript.sturm", "spaeter.rp", b"x", FENSTER_MS * 9),
        Err(Fehler::Sturm(_))
    ));
    // Ein anderer Akteur schreibt unbehelligt (legitimer Schub unter der Kappe).
    m.lege_an("anna", "ruhig.rp", b"x", 1_001).unwrap();
    // Und die Verwaltung kann entlasten — Sperre ist umkehrbar (§13-Tor 2).
    assert!(m.waechter_mut().entschaerfen("skript.sturm"));
    m.lege_an("skript.sturm", "danach.rp", b"x", 2_000).unwrap();
}

#[test]
fn fenster_zaehlt_neu_und_mischt_taten() {
    let mut m = frische_mappe();
    // 64 Taten im Fenster 0, die 65. im Fenster 1: kein Sturm (Reset).
    for i in 0..KAPPE as usize {
        m.lege_an("fleissig", &name_nummer("t-", i), b"x", 0)
            .unwrap();
    }
    m.lege_an("fleissig", "t-9999.rp", b"x", FENSTER_MS + 1)
        .unwrap();
    // Gemischte Taten zaehlen in denselben Topf: 30 anlegen + 20 loeschen
    // + 10 anlegen sind 60 — die ersten vier Umbenennen gehen noch (64),
    // die fuenfte (65.) reisst, ohne je eine Endung gelesen zu haben.
    let mut m2 = frische_mappe();
    for i in 0..30 {
        m2.lege_an("mischer", &name_nummer("m-", i), b"x", 0)
            .unwrap();
    }
    for i in 0..20 {
        m2.loesche("mischer", &name_nummer("m-", i), 10).unwrap();
    }
    for i in 0..10 {
        m2.lege_an("mischer", &name_nummer("u-", i), b"x", 20)
            .unwrap();
    }
    let mut antwort = None;
    for i in 0..10 {
        match m2.benenne_um("mischer", &name_nummer("u-", i), &name_nummer("v-", i), 30) {
            Ok(_) => {}
            Err(f) => {
                antwort = Some(f);
                break;
            }
        }
    }
    match antwort.expect("bei der 65. gemischten Tat muss der Waechter anspringen") {
        Fehler::Sturm(s) => {
            assert_eq!(s.zaehler, KAPPE + 1);
            assert_eq!(s.angelegt, 40);
            assert_eq!(s.geloescht, 20);
            assert_eq!(s.umbenannt, 5);
            assert_eq!(s.umgeschrieben, 0);
        }
        f => panic!("Sturm erwartet, kam: {f:?}"),
    }
}

#[test]
fn waechter_plaetze_sind_kappiert_fail_closed() {
    let mut m = frische_mappe();
    for i in 0..16 {
        m.lege_an(&name_nummer("akteur", i), &name_nummer("beleg", i), b"x", 0)
            .unwrap();
    }
    // Der 17. Akteur findet keinen Beobachtungsplatz — abgewiesen, nicht
    // ungeprueft durchgewinkt.
    assert_eq!(
        m.lege_an(&name_nummer("akteur", 16), "zwei.rp", b"x", 0)
            .err(),
        Some(Fehler::WaechterVoll)
    );
    // Wer schon einen Platz hat, schreibt weiter.
    m.lege_an(&name_nummer("akteur", 0), "zwei.rp", b"x", 5)
        .unwrap();
}

#[test]
fn ablehnungen_zaehlen_mit_und_schreiben_nichts() {
    // Ein Name ausserhalb des Nennungsraums wird abgewiesen — aber die Tat
    // des Akteurs ist gezaehlt (Vorfilter, keine Schonung), und geschrieben
    // ist nichts.
    let mut m = frische_mappe();
    assert_eq!(
        m.lege_an("anna", "GROSS.rp", b"x", 0).err(),
        Some(Fehler::NameUngueltig)
    );
    let stand = m.waechter().stand("anna").expect("anna ist beobachtet");
    assert_eq!(stand.0, 1);
    assert_eq!(m.liste().len(), 0);
}

#[test]
fn waechter_rein_ohne_mappe_gruendet_sturm() {
    // Der reine Kern allein: Umbenennen-Sturm (Verschluesselungsmuster
    // „gleiches Wort, neue Endung") zaehlt — ohne je eine Endung zu lesen.
    let mut w = Waechter::neu();
    for _ in 0..KAPPE {
        assert_eq!(w.melde("erpresser", Aenderung::Umbenennen, 0), Aktion::Okay);
    }
    match w.melde("erpresser", Aenderung::Umbenennen, 5) {
        Aktion::Sturm(s) => {
            assert_eq!(s.verursacher(), "erpresser");
            assert_eq!(s.umbenannt, KAPPE + 1);
        }
        a => panic!("Sturm erwartet, kam {a:?}"),
    }
    assert!(w.steht_gesperrt("erpresser"));
    assert!(!w.steht_gesperrt("anna"));
}

// ---- Der Beweis aus docs/23 -----------------------------------------------

#[test]
fn sperre_von_der_scheibe_haelt_bei_wiederboot() {
    // Boot-2-Fall: der Kernel vorbelegt den Wächter aus der Sperrliste —
    // wer einmal gesperrt wurde, schreibt erst nach Verwaltungstat wieder.
    let mut m = frische_mappe();
    m.waechter_mut().sperre_verursacher("skript.sturm");
    assert!(m.waechter().steht_gesperrt("skript.sturm"));
    // Die Vorbelegung wirkt sofort: jede ändernde Tat des Akteurs wird
    // benannt abgesagt und schreibt nichts (S-3/S-5).
    let tat1 = m.lege_an("skript.sturm", "a.rp", b"x", 0).err();
    let tat2 = m.loesche("skript.sturm", "a.rp", 1).err();
    assert!(
        matches!(tat1, Some(Fehler::Sturm(_))),
        "Anlegen haette unter der Scheibensperre stehen müssen"
    );
    assert!(
        matches!(tat2, Some(Fehler::Sturm(_))),
        "Loeschen haette unter der Scheibensperre stehen müssen"
    );
    assert_eq!(m.liste().len(), 0);
    // Andere Akteure bleiben unberührt; die Entlastung ist ein Verwaltungsakt.
    m.lege_an("anna", "ruhig.rp", b"x", 0).unwrap();
    assert!(m.waechter_mut().entschaerfen("skript.sturm"));
    m.lege_an("skript.sturm", "danach.rp", b"x", 5).unwrap();
}

#[test]
fn ross_skript_feuert_1000_schreibvorgaenge_und_wird_genannt() {
    // docs/23 S-2: „ein Ross-Skript feuert 1000 Schreibvorgaenge und der
    // Waechter nennt es beim Namen". Das Skript ist dieses Ross-eigene Muster:
    // hundert Versuche, dieselbe Tat, dasselbe Fenster — gegen Ross' eigenen
    // Speicher, nie gegen ein fremdes Bild.
    let mut ram = frisches_medien();
    let mut m = Mappe::formatieren(&mut ram, 0).unwrap();
    let mut ergangen = 0usize;
    let mut verschont = 0usize;
    let mut sturm_nennung = String::new();
    for i in 0..1000 {
        match m.lege_an("skript.sturm", &name_nummer("beute-", i), b"x", 500) {
            Ok(_) => ergangen += 1,
            Err(Fehler::Sturm(s)) => {
                verschont += 1;
                if sturm_nennung.is_empty() {
                    sturm_nennung = s.verursacher().to_string();
                }
            }
            Err(f) => panic!("unerwartete Absage beim Versuch {i}: {f:?}"),
        }
    }
    // Das Regal nimmt nur die Kappe auf — die letzten 936 Versuche erreichen
    // die Scheibe nie (S-5: die Absage schreibt nichts).
    assert_eq!(ergangen, KAPPE as usize);
    assert_eq!(verschont, 1000 - KAPPE as usize);
    assert_eq!(sturm_nennung, "skript.sturm");
    assert_eq!(m.liste().len(), KAPPE as usize);
    assert!(m.info(&name_nummer("beute-", 999)).is_none());
    // Ein legitimer Schub desselben legitim bleibenden Akteurs bleibt moeglich.
    for i in 0..3 {
        m.lege_an("anna", &name_nummer("arbeit-", i), b"echt", 600)
            .unwrap();
    }
    assert_eq!(m.liste().len(), KAPPE as usize + 3);
    // Boot-laeuft-weiter-Invariante: lesen geht immer noch, nichts ist kaputt.
    let (_, daten) = m.lies(&name_nummer("beute-", 0)).unwrap();
    assert_eq!(daten, b"x");
    drop(m);
    let m = Mappe::oeffnen(&mut ram, 0).expect("nach dem Sturm oeffnet die Mappe wieder");
    assert_eq!(m.liste().len(), KAPPE as usize + 3);
}
