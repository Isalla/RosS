//! Goldproben der Anschlagtafel (M3-7c): Anmeldung gegen ein Kontentop,
//! Verriegelung nach Kappe, Rueckgabe-Pflicht der Klartexte. Die Maschine
//! sieht Zeichen wie der Kernel — keine Firmware, kein GOP, kein Zufall.

use alloc::string::String;
use alloc::vec::Vec;
use rossinstall::anmeldung::{Anmeldung, Ereignis, Feld, Grund, MAX_VERSUCHE, PW_KAPPE};
use rossinstall::kdf;
use rossinstall::nutzer::Kontentop;
use rossmod::identity::Role;

extern crate alloc;

fn top() -> Kontentop {
    let mut top = Kontentop::leer();
    top.fuege_hinzu(
        "anna",
        Role::Admin,
        &[7u8; 16],
        b"sicher-geheim",
        kdf::RUNDEN_DEFAULT,
    )
    .expect("anna");
    top.fuege_hinzu(
        "bob",
        Role::Standard,
        &[9u8; 16],
        b"klein-1234",
        kdf::RUNDEN_DEFAULT,
    )
    .expect("bob");
    top
}

fn tippe(m: &mut Anmeldung<'_>, s: &str) -> Vec<Ereignis> {
    s.chars().map(|c| m.gabe(c)).collect()
}

#[test]
fn anmeldung_findet_konto_und_rolle() {
    let top = top();
    let mut m = Anmeldung::neu(&top);
    assert_eq!(m.feld(), Feld::Nutzer);
    let erg = tippe(&mut m, "anna\r");
    assert_eq!(erg.last(), Some(&Ereignis::Weiter));
    assert_eq!(m.feld(), Feld::Kennwort);
    let erg = tippe(&mut m, "sicher-geheim\r");
    assert_eq!(
        erg.last(),
        Some(&Ereignis::Angekommen(String::from("anna"), Role::Admin))
    );
    assert_eq!(m.kennwort_anzahl(), 0, "das Kennwort bleibt nicht liegen");
}

#[test]
fn falsches_kennwort_daempft_und_verriegelt() {
    let top = top();
    let mut m = Anmeldung::neu(&top);
    tippe(&mut m, "bob\r");
    for i in 1..MAX_VERSUCHE {
        let erg = tippe(&mut m, "daneben!\r");
        assert_eq!(
            erg.last(),
            Some(&Ereignis::Abgewiesen(Grund::KennwortFalsch)),
            "Versuch {i}"
        );
        assert_eq!(m.versuche(), i);
        assert_eq!(m.kennwort_anzahl(), 0, "auch im Fehler fliessen zurueck");
    }
    // Der letzte Versuch verriegelt — und die Sperre gilt bis zum Naechstart.
    let erg = tippe(&mut m, "daneben!\r");
    assert_eq!(erg.last(), Some(&Ereignis::Abgewiesen(Grund::Gesperrt)));
    assert!(m.ist_gesperrt());
    assert_eq!(
        m.gabe('x'),
        Ereignis::Abgewiesen(Grund::Gesperrt),
        "nach der Sperre tippt nichts mehr"
    );
    assert_eq!(
        tippe(&mut m, "bob\rklein-1234\r").last(),
        Some(&Ereignis::Abgewiesen(Grund::Gesperrt)),
        "auch das richtige Kennwort kommt nicht mehr durch"
    );
}

#[test]
fn feldregeln_sind_eindeutig() {
    let top = top();
    let mut m = Anmeldung::neu(&top);
    // Leeres Feld absenden bringt nichts.
    assert_eq!(m.gabe('\r'), Ereignis::Abgewiesen(Grund::KeinNutzer));
    // Fremde Zeichen im Nutzerfeld werden nicht angenommen (kein Gross,
    // kein Leerzeichen) — der Name bleibt gueltig, die Kappe unsichtbar.
    tippe(&mut m, "Ann a");
    assert_eq!(m.nutzer_anzahl(), 3, "nur 'ann' kam an");
    // Ruecktaste wirkt im Nutzerfeld.
    m.gabe('\u{8}');
    assert_eq!(m.nutzer_anzahl(), 2);
    // Escape im Kennwortfeld: Kennwort weg, Feld zurueck, nie ein Erfolg.
    tippe(&mut m, "\rganz-viel-pw");
    assert_eq!(m.feld(), Feld::Kennwort);
    assert_eq!(m.kennwort_anzahl(), 12);
    assert_eq!(m.gabe('\u{1b}'), Ereignis::Abbruch);
    assert_eq!(m.feld(), Feld::Nutzer);
    assert_eq!(m.kennwort_anzahl(), 0);
    assert_eq!(
        m.nutzer_anzahl(),
        2,
        "der halbe Name bleibt zum Weiter tippen"
    );
}

#[test]
fn karten_und_konsolen_nennen_dasselbe_feld() {
    let top = top();
    let mut m = Anmeldung::neu(&top);
    assert_eq!(m.feld_name(), "Nutzerfeld");
    assert_eq!(m.nutzer_eingabe(), "", "leer ist leer");
    tippe(&mut m, "anna");
    assert_eq!(m.nutzer_eingabe(), "anna", "die Karte zeigt den Namen");
    tippe(&mut m, "\r");
    assert_eq!(m.feld_name(), "Kennwortfeld");
    assert_eq!(m.nutzer_eingabe(), "anna", "der Name bleibt lesbar");
    // Das Kennwortfeld hat keinen Text-Zugriff — nur die Punktezahl.
    tippe(&mut m, "klein-1234");
    assert_eq!(m.kennwort_anzahl(), 10);
    let bild = format!("{m:?}");
    assert!(bild.contains("pw: 10"), "Punktezahl: {bild}");
    assert!(
        !bild.contains("klein"),
        "der Klartext bleibt draussen: {bild}"
    );
}

#[test]
fn kappen_sind_hart_und_debug_zeigt_nichts() {
    let top = top();
    let mut m = Anmeldung::neu(&top);
    tippe(&mut m, "anna\r");
    let lang = "x".repeat(PW_KAPPE + 32);
    let erg = tippe(&mut m, &lang);
    assert!(erg.iter().all(|e| *e == Ereignis::Nichts));
    assert_eq!(m.kennwort_anzahl(), PW_KAPPE, "die Kappe haelt");
    // Debug: Zahlen ja, Klartext nie.
    let bild = format!("{m:?}");
    assert!(!bild.contains('x'), "{bild}");
    assert!(bild.contains("versuche"), "Struktur bleibt lesbar");
    // Verriegeln von aussen (Kernel: Budget abgelaufen).
    m.verriegeln();
    assert_eq!(m.kennwort_anzahl(), 0);
    assert!(m.ist_gesperrt());
}
