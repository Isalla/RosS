//! Goldproben der Desktop-Domäne (M3-1): jede Regel aus §5/§6/§10/§18/§19
//! hat genau einen Test, der sie bricht, wenn sie bricht.

use rosslib::{Class, Deinstall, Scope};
use rossmod::{Role, User};
use rossshell::{fallback_farbe, Ablage, App, Entdecker, Fehler, Huelle, Raster, Ziel};

fn app(name: &str, klasse: Class, scope: Scope) -> App {
    App {
        name: name.into(),
        hersteller: "Ross".into(),
        klasse,
        scope,
        faehigkeiten: alloc_faehigkeiten(),
        icon_dabei: false,
        bereit: true,
    }
}

fn alloc_faehigkeiten() -> Vec<String> {
    vec![String::from("datei.lesen")]
}

fn huelle_mit_admin() -> Huelle {
    let mut h = Huelle::neu(Raster::neu(), Entdecker::neu(&["anna", "berta"]));
    h.anmelden(User::new("anna", Role::Admin).unwrap(), Ziel::Desktop);
    h
}

#[test]
fn anmeldung_und_zielwechsel() {
    let mut h = huelle_mit_admin();
    assert_eq!(h.ziel().unwrap(), Ziel::Desktop);
    h.ziel_wechseln(Ziel::Headless).unwrap();
    assert_eq!(h.ziel().unwrap(), Ziel::Headless);
    h.abmelden();
    assert_eq!(h.sitzung().err(), Some(Fehler::NichtAngemeldet));
}

#[test]
fn kopflos_kein_desktop() {
    let mut h = huelle_mit_admin();
    h.installieren(
        app("spiele.raider", Class::Optional, Scope::User),
        Role::Admin,
    )
    .unwrap();
    h.ziel_wechseln(Ziel::Headless).unwrap();
    assert_eq!(h.startmenue().err(), Some(Fehler::ZielIstKopflos));
    assert_eq!(
        h.ablegen("spiele.raider", "Raiden", Ablage::Desktop),
        Err(Fehler::ZielIstKopflos)
    );
    assert_eq!(
        h.ablage(Ablage::Desktop).err(),
        Some(Fehler::ZielIstKopflos)
    );
}

#[test]
fn sperre_haelt_des_und_entsperrt_nur_mit_pruefung() {
    let mut h = huelle_mit_admin();
    h.sperren().unwrap();
    assert_eq!(h.startmenue().err(), Some(Fehler::Gesperrt));
    assert_eq!(h.entsperren(false).err(), Some(Fehler::EntsperrenAbgelehnt));
    h.entsperren(true).unwrap();
    assert!(h.startmenue().is_ok());
}

#[test]
fn core_und_system_unverletzlich_standard_sofort() {
    let mut h = huelle_mit_admin();
    for (name, klasse) in [
        ("kernel.ross", Class::Core),
        ("treiber.ross", Class::System),
        ("werk.ross", Class::Standard),
        ("spiele.raider", Class::Optional),
    ] {
        h.installieren(app(name, klasse, Scope::System), Role::Admin)
            .unwrap();
    }
    assert_eq!(
        h.deinstallieren("kernel.ross").err(),
        Some(Fehler::KlasseGeschuetzt(Class::Core))
    );
    assert_eq!(
        h.deinstallieren("treiber.ross").err(),
        Some(Fehler::KlasseGeschuetzt(Class::System))
    );
    assert_eq!(h.deinstallieren("werk.ross").unwrap(), Deinstall::Allowed);
    assert_eq!(
        h.deinstallieren("unbekannt.ding").err(),
        Some(Fehler::AppUnbekannt)
    );
}

#[test]
fn user_installiert_sich_selbst_systemweit_nur_admin() {
    let mut h = Huelle::neu(Raster::neu(), Entdecker::neu(&["berta"]));
    h.anmelden(User::new("berta", Role::Standard).unwrap(), Ziel::Desktop);
    assert_eq!(
        h.installieren(
            app("werk.ross", Class::Standard, Scope::System),
            Role::Standard
        ),
        Err(Fehler::NurAdmin)
    );
    h.installieren(
        app("spiele.raider", Class::Optional, Scope::User),
        Role::Standard,
    )
    .unwrap();
    assert_eq!(
        h.installieren(
            app("spiele.raider", Class::Optional, Scope::User),
            Role::Standard
        ),
        Err(Fehler::AppVorhanden)
    );
}

#[test]
fn systemweite_app_entfernt_nur_admin() {
    let mut h = huelle_mit_admin();
    h.installieren(
        app("werk.ross", Class::Standard, Scope::System),
        Role::Admin,
    )
    .unwrap();
    // Admin darf; ein Standard-Nutzer derselben Huelle nicht.
    h.anmelden(User::new("berta", Role::Standard).unwrap(), Ziel::Desktop);
    assert_eq!(h.deinstallieren("werk.ross").err(), Some(Fehler::NurAdmin));
    h.anmelden(User::new("anna", Role::Admin).unwrap(), Ziel::Desktop);
    assert_eq!(h.deinstallieren("werk.ross").unwrap(), Deinstall::Allowed);
}

#[test]
fn verknuepfungen_des_eigenen_ordners() {
    let mut h = huelle_mit_admin();
    h.installieren(
        app("spiele.raider", Class::Optional, Scope::User),
        Role::Admin,
    )
    .unwrap();
    h.ablegen("spiele.raider", "Raiden", Ablage::Desktop)
        .unwrap();
    assert_eq!(
        h.ablegen("spiele.raider", "Raiden", Ablage::Desktop),
        Err(Fehler::VerknuepfungVorhanden)
    );
    assert_eq!(
        h.ablegen("spiele.raider", "", Ablage::Desktop),
        Err(Fehler::BeschriftungUngueltig)
    );
    assert_eq!(
        h.ablegen("falsche.app", "X", Ablage::Desktop),
        Err(Fehler::AppUnbekannt)
    );
    let zeuge = h.ablage(Ablage::Desktop).unwrap();
    assert_eq!(zeuge.len(), 1);
    assert_eq!(zeuge[0].besitzer, "anna");
    h.abnehmen(Ablage::Desktop, "Raiden").unwrap();
    assert_eq!(h.ablage(Ablage::Desktop).unwrap().len(), 0);
    assert_eq!(
        h.abnehmen(Ablage::Desktop, "Raiden").err(),
        Some(Fehler::VerknuepfungFehlt)
    );
}

#[test]
fn nutzer_weg_verknuepfungen_weg() {
    let mut h = huelle_mit_admin();
    h.installieren(
        app("spiele.raider", Class::Optional, Scope::User),
        Role::Admin,
    )
    .unwrap();
    h.ablegen("spiele.raider", "Raiden", Ablage::Startmenue)
        .unwrap();
    // Berta bekommt denselben Link — eigener Ordner, gleiche Welt.
    h.anmelden(User::new("berta", Role::Standard).unwrap(), Ziel::Desktop);
    h.ablegen("spiele.raider", "Raiden", Ablage::Startmenue)
        .unwrap();
    assert_eq!(h.ablage(Ablage::Startmenue).unwrap().len(), 1); // nur Bertas
    assert_eq!(h.nutzer_entfernen("anna"), 1);
    assert_eq!(h.nutzer_entfernen("berta"), 1);
    assert_eq!(h.sitzung().err(), Some(Fehler::NichtAngemeldet));
}

#[test]
fn angeheftetes_zuerst_app_weg_heftet_ab() {
    let mut h = huelle_mit_admin();
    h.installieren(app("a.ross", Class::Optional, Scope::User), Role::Admin)
        .unwrap();
    h.installieren(app("b.ross", Class::Optional, Scope::User), Role::Admin)
        .unwrap();
    h.ablegen("b.ross", "B", Ablage::Startmenue).unwrap();
    let namen: Vec<&str> = h
        .startmenue()
        .unwrap()
        .iter()
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(namen, vec!["b.ross", "a.ross"]);
    h.deinstallieren("b.ross").unwrap();
    let namen: Vec<&str> = h
        .startmenue()
        .unwrap()
        .iter()
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(namen, vec!["a.ross"]);
    assert_eq!(h.ablage(Ablage::Startmenue).unwrap().len(), 0);
}

#[test]
fn explorer_rollen_regeln_die_sicht() {
    let mut h = huelle_mit_admin();
    let wurzel = h.betrachten("/").unwrap();
    assert_eq!(wurzel.kinder.len(), 2);
    assert!(!wurzel.beschreibbar);
    // Admin sieht beide Nutzerordner.
    let baum = h.betrachten("/Nutzer").unwrap();
    assert_eq!(
        baum.kinder,
        vec!["/Nutzer/anna".to_string(), "/Nutzer/berta".to_string()]
    );
    let eigener = h.betrachten("/Nutzer/anna").unwrap();
    assert!(eigener.beschreibbar);
    assert_eq!(
        h.betrachten("/Nutzer/dichter").err(),
        Some(Fehler::KnotenFehlt)
    );
    // Standard sieht nur den eigenen.
    h.anmelden(User::new("berta", Role::Standard).unwrap(), Ziel::Desktop);
    let baum = h.betrachten("/Nutzer").unwrap();
    assert_eq!(baum.kinder, vec!["/Nutzer/berta".to_string()]);
    assert_eq!(
        h.betrachten("/Nutzer/anna").err(),
        Some(Fehler::ZugriffVerweigert)
    );
    assert!(h.betrachten("/Nutzer/berta").unwrap().beschreibbar);
}

#[test]
fn schema_ist_die_api() {
    let mut h = huelle_mit_admin();
    assert_eq!(h.einstellung("lautstaerke").unwrap(), "50");
    h.einstellen("zeitzone", "Europe/Berlin").unwrap();
    assert_eq!(h.einstellung("zeitzone").unwrap(), "Europe/Berlin");
    assert_eq!(
        h.einstellen("ton", "laut").err(),
        Some(Fehler::UnbekannterSchluessel)
    );
    assert_eq!(
        h.einstellen("zeitzone", "eu/berlin").err(),
        Some(Fehler::WertUngueltig("zeitzone"))
    );
    h.einstellen("land", "de").unwrap();
    assert_eq!(
        h.einstellen("land", "D1").err(),
        Some(Fehler::WertUngueltig("land"))
    );
    assert_eq!(
        h.einstellen("lautstaerke", "101").err(),
        Some(Fehler::WertUngueltig("lautstaerke"))
    );
    h.einstellen("lautstaerke", "0").unwrap();
}

#[test]
fn ziel_umschalten_ist_ein_wort_in_zwei_haeusern() {
    let mut h = huelle_mit_admin();
    h.einstellen("ziel", "headless").unwrap();
    assert_eq!(h.ziel().unwrap(), Ziel::Headless);
    assert_eq!(h.einstellung("ziel").unwrap(), "headless");
    assert_eq!(h.startmenue().err(), Some(Fehler::ZielIstKopflos));
    h.einstellen("ziel", "desktop").unwrap();
    assert!(h.startmenue().is_ok());
    // Standard darf am Schema nicht drehen (§6).
    h.anmelden(User::new("berta", Role::Standard).unwrap(), Ziel::Desktop);
    assert_eq!(h.einstellen("land", "at").err(), Some(Fehler::NurAdmin));
}

#[test]
fn faelle_deterministisch_lesbar_und_verteilt() {
    // Gleicher Name -> gleiche Flaeche (§19).
    assert_eq!(
        fallback_farbe("spiele.raider"),
        fallback_farbe("spiele.raider")
    );
    // Verschiedene Namen verziehen sich nicht auf dieselbe Flaeche.
    let farben = [
        fallback_farbe("a.ross"),
        fallback_farbe("b.ross"),
        fallback_farbe("spiele.raider"),
        fallback_farbe("werk.ross"),
        fallback_farbe("browser.ross"),
    ];
    for i in 0..farben.len() {
        for j in i + 1..farben.len() {
            assert_ne!(farben[i], farben[j], "Farbklau bei {i}={j}");
        }
        for kanal in farben[i] {
            // Weisser Buchstabe bleibt auf jeder Flaeche lesbar.
            assert!(
                (92..=204).contains(&kanal),
                "Tonwert {kanal} zu grell oder truebe"
            );
        }
    }
}

// ——— Wolke-Ordnermount (M6-4) ———

use rossshell::{Wolke, WolkenFehler};

fn sitzung_standard() -> rossshell::Sitzung {
    rossshell::Sitzung::neu(User::new("anna", Role::Standard).unwrap(), Ziel::Desktop)
}

#[test]
fn wolke_liste_lesen_haerten_mounten() {
    let w = Wolke::aus_liste(b"probe.jpg 1024\nmein bild.png 2048\n").expect("mountet");
    assert_eq!(w.eintraege.len(), 2);
    assert_eq!(w.eintraege[0].name, "probe.jpg");
    assert_eq!(w.eintraege[1].groesse, 2048);
    assert!(w.datei("probe.jpg").is_some());
    assert!(w.datei("fehitlt").is_none());
    // Leerzeilen sind Ballast.
    assert_eq!(
        Wolke::aus_liste(b"a 1\n\n\nb 2\n").unwrap().eintraege.len(),
        2
    );
}

#[test]
fn wolke_widersprueche_sind_benannt() {
    // Ohne Groesse.
    assert_eq!(
        Wolke::aus_liste(b"ohnewert\n"),
        Err(WolkenFehler::ZeileOhneGroesse(1))
    );
    // Groesse keine Zahl / ueber der Kappe.
    assert_eq!(
        Wolke::aus_liste(b"bild.jpg vier\n"),
        Err(WolkenFehler::GroesseUngueltig(1))
    );
    assert_eq!(
        Wolke::aus_liste(b"riesig.bin 4194305\n"),
        Err(WolkenFehler::GroesseUngueltig(1))
    );
    // Namen: Pfadtrenner, fuehrender Punkt, Steuerzeichen, Leerlauf am Ende.
    for stoff in [
        &b"unten/x.jpg 1\n"[..],
        &b".versteckt 1\n"[..],
        &b" 1\n"[..],
        &b"steuer\tzeichen.jpg 1\n"[..],
        // Leerlauf am Ende des Namens (die Groesse ist das letzte Feld).
        &b"x   1\n"[..],
    ] {
        assert!(
            matches!(Wolke::aus_liste(stoff), Err(WolkenFehler::NameUngueltig(_))),
            "{:?}",
            String::from_utf8_lossy(stoff)
        );
    }
    // Doppelname.
    assert_eq!(
        Wolke::aus_liste(b"a 1\na 2\n"),
        Err(WolkenFehler::NameWiederholt(2))
    );
    // Ueber die Eintragskappe.
    let viel: Vec<u8> = (0..65)
        .flat_map(|i| format!("datei{i} 1\n").into_bytes())
        .collect();
    assert_eq!(Wolke::aus_liste(&viel), Err(WolkenFehler::ZuVieleEintraege));
    // Ueber die Listenkappe.
    let lang = vec![b'a'; 64 * 1024 + 1];
    assert_eq!(Wolke::aus_liste(&lang), Err(WolkenFehler::ListeZuLang));
}

#[test]
fn explorer_mount_zeigt_kinder_und_bleibt_lesbar() {
    let sitzung = sitzung_standard();
    let mut e = Entdecker::neu(&["anna"]);
    // Ohne Mount gibt es den Knoten nicht.
    assert_eq!(e.zeige(&sitzung, "/Wolke"), Err(Fehler::KnotenFehlt));
    assert!(!e
        .zeige(&sitzung, "/")
        .unwrap()
        .kinder
        .iter()
        .any(|k| k == "/Wolke"));
    // Mit Mount: Wurzel nennt ihn, er nennt die Dateien, alles read-only.
    e.wolke_anklemmen(Some(
        Wolke::aus_liste(b"probe.jpg 1024\nzwei.txt 7\n").unwrap(),
    ));
    assert!(e
        .zeige(&sitzung, "/")
        .unwrap()
        .kinder
        .iter()
        .any(|k| k == "/Wolke"));
    let ansicht = e.zeige(&sitzung, "/Wolke").unwrap();
    assert_eq!(
        ansicht.kinder,
        vec![
            String::from("/Wolke/probe.jpg"),
            String::from("/Wolke/zwei.txt")
        ]
    );
    assert!(!ansicht.beschreibbar, "das Mount ist nur lesbar");
    // Eine Datei ist kein Ordner — der Explorer zeigt keinen Kinderknoten.
    assert_eq!(
        e.zeige(&sitzung, "/Wolke/probe.jpg"),
        Err(Fehler::KnotenFehlt)
    );
    // Abklemmen laesst den Knoten wieder verschwinden.
    e.wolke_anklemmen(None);
    assert_eq!(e.zeige(&sitzung, "/Wolke"), Err(Fehler::KnotenFehlt));
}
