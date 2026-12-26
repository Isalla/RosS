//! Goldproben der Paketverwaltung (M3-9a): Packages werden auf dem Host
//! echt verpackt (toy-Backend wie in den Container-Goldproben, docs/08)
//! und durchlaufen die ganze Kette — Verlag, Angebot, §10-Regeln,
//! §17-Konsent, CLI-Gegenstueck. Bewiesen wird die MECHANIK: Stufen,
//! Regeln, Bindungen und wo Ablehnungen ihren lesbaren Grund nennen.

use rosslib::{Class, Deinstall, Scope};
use rossmod::container::{Digester, Entry, Package, SignatureVerifier, Signer};
use rossmod::identity::{Role, User};
use rosspaket::angebot::{aufnehmen, AngebotFehler};
use rosspaket::befehle::ausfuehren;
use rosspaket::konsent::{Antwort, Konsentliste};
use rosspaket::verlag::Verlegerliste;
use rosspaket::verwaltung::{VerwaltFehler, Verwaltung};
use rossshell::{Fehler, Ziel};

// ---------------------------------------------------------------- Backend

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

// ---------------------------------------------------------------- Pakete

/// Ein Modulpaket wie der Verlag es baut: Deskriptor im Container-
/// Manifest, Modul-Manifest als Eintrag `manifest`, Binary als Eintrag.
fn rpp(name: &str, version: &str, nonce: u64, class: &str, caps: &[&str]) -> Vec<u8> {
    let deskriptor = format!("target=\"{name}\"\nversion=\"{version}\"\nnonce={nonce}\n");
    let mut manifest = format!(
        "name = \"{name}\"\nversion = \"{version}\"\nclass = \"{class}\"\nabi = \"ross/1\"\n"
    );
    if !caps.is_empty() {
        let liste: Vec<String> = caps.iter().map(|c| format!("\"{c}\"")).collect();
        manifest.push_str(&format!("capabilities = [{}]\n", liste.join(", ")));
    }
    let p = Package {
        manifest: deskriptor.as_bytes(),
        entries: vec![
            Entry {
                path: b"manifest".to_vec(),
                data: manifest.into_bytes(),
            },
            Entry {
                path: b"programm.rex".to_vec(),
                data: vec![0x7f, b'E', b'L', b'F'],
            },
        ],
    };
    p.pack(&Spielzeug, &SpielzeugZeichen).expect("packen")
}

/// Verwaltung mit eingetragenem Verlag und angemeldeter Sitzung.
fn werkstatt(rolle: Role) -> Verwaltung {
    let mut v = Verwaltung::neu();
    v.verleger
        .aufnehmen(b"verlag-1", "Ross-Werkstatt")
        .expect("Verlag");
    v.huelle
        .anmelden(User::new("anna", rolle).expect("Nutzer"), Ziel::Desktop);
    v
}

// ------------------------------------------------------------------ Verlag

#[test]
fn verlaege_sind_streng_und_nur_einmal() {
    let mut liste = Verlegerliste::leer();
    assert!(liste.aufnehmen(b"verlag-1", "Ross-Werkstatt").is_ok());
    assert_eq!(
        liste.aufnehmen(b"verlag-1", "gaenzlich anderer"),
        Err(rosspaket::verlag::VerlagFehler::Doppelung)
    );
    assert_eq!(
        liste.aufnehmen(b"", "leer"),
        Err(rosspaket::verlag::VerlagFehler::Schluessel)
    );
    // Ein echter Public-Key ist 32 rohe Bytes — nicht druckbar und trotzdem
    // gueltig (M13: der Schluessel wird verglichen, nie angezeigt).
    let echter_schluessel: Vec<u8> = (0u8..32).collect();
    assert!(
        liste
            .aufnehmen(&echter_schluessel, "Ross-Werkstatt")
            .is_ok(),
        "roher 32-Byte-Public-Key muss aufnehmbar sein"
    );
    // Ueber den Rahmen (33 Byte) ⇒ abgelehnt.
    let zu_lang: Vec<u8> = (0u8..33).collect();
    assert_eq!(
        liste.aufnehmen(&zu_lang, "lang"),
        Err(rosspaket::verlag::VerlagFehler::Schluessel)
    );
    assert_eq!(liste.vertrauen(b"verlag-1"), Some("Ross-Werkstatt"));
    assert_eq!(
        liste.vertrauen(b"fremd"),
        None,
        "unbeglaubigt bleibt dunkel"
    );
}

// ----------------------------------------------------------------- Angebot

#[test]
fn angebot_nennt_wer_was_welcher_fassung() {
    let liste = {
        let mut l = Verlegerliste::leer();
        l.aufnehmen(b"verlag-1", "Ross-Werkstatt").expect("Verlag");
        l
    };
    let paket = rpp(
        "spiele.raider",
        "0.2.1",
        7,
        "optional",
        &["display", "audio"],
    );
    let a = rosspaket::angebot::aufnehmen(&paket, &SpielzeugPruefer, &Spielzeug, &liste)
        .expect("Angebot");
    assert_eq!(a.name, "spiele.raider");
    assert_eq!(a.hersteller, "Ross-Werkstatt");
    assert_eq!(a.klasse, Class::Optional);
    assert_eq!(a.nonce, 7);
    assert_eq!(
        a.faehigkeiten,
        vec!["display".to_string(), "audio".to_string()]
    );
    assert!(!a.ist_kernel);
    let zeile = a.anzeige();
    assert!(
        zeile.starts_with("spiele.raider 0.2.1 von Ross-Werkstatt"),
        "{zeile}"
    );
    assert!(zeile.contains("Klasse optional"), "{zeile}");
    assert!(zeile.contains("display, audio"), "{zeile}");
}

#[test]
fn jede_stufe_weist_sich_selbst() {
    let liste = {
        let mut l = Verlegerliste::leer();
        l.aufnehmen(b"verlag-1", "Ross-Werkstatt").expect("Verlag");
        l
    };
    // Stufe 1: Signatur.
    let mut verbogen = rpp("spiele.raider", "0.2.1", 7, "optional", &[]);
    let letzte = verbogen.len() - 1;
    verbogen[letzte] ^= 0x01;
    assert_eq!(
        rosspaket::angebot::aufnehmen(&verbogen, &SpielzeugPruefer, &Spielzeug, &liste)
            .map(|_| ())
            .unwrap_err(),
        AngebotFehler::Signatur
    );
    // Verlag fehlt: derselbe Schluessel, leere Liste — niemand buergt.
    assert_eq!(
        rosspaket::angebot::aufnehmen(
            &rpp("spiele.raider", "0.2.1", 7, "optional", &[]),
            &SpielzeugPruefer,
            &Spielzeug,
            &Verlegerliste::leer()
        )
        .map(|_| ())
        .unwrap_err(),
        AngebotFehler::KeinVerlag
    );
    // Manifest fehlt: Deskriptor allein traegt keine Klasse.
    let ohne = {
        let deskriptor = "target=\"spiele.raider\"\nversion=\"0.2.1\"\nnonce=7\n";
        let p = Package {
            manifest: deskriptor.as_bytes(),
            entries: vec![Entry {
                path: b"programm.rex".to_vec(),
                data: vec![1u8],
            }],
        };
        p.pack(&Spielzeug, &SpielzeugZeichen).expect("packen")
    };
    assert_eq!(
        rosspaket::angebot::aufnehmen(&ohne, &SpielzeugPruefer, &Spielzeug, &liste)
            .map(|_| ())
            .unwrap_err(),
        AngebotFehler::ManifestFehlt
    );
    // Zwei Muender: Deskriptor nennt ein anderes Modul als das Manifest.
    let zwist = {
        let deskriptor = "target=\"andere.sache\"\nversion=\"0.2.1\"\nnonce=7\n";
        let manifest = "name = \"spiele.raider\"\nversion = \"0.2.1\"\nclass = \"optional\"\nabi = \"ross/1\"\n";
        let p = Package {
            manifest: deskriptor.as_bytes(),
            entries: vec![Entry {
                path: b"manifest".to_vec(),
                data: manifest.as_bytes().to_vec(),
            }],
        };
        p.pack(&Spielzeug, &SpielzeugZeichen).expect("packen")
    };
    let err = rosspaket::angebot::aufnehmen(&zwist, &SpielzeugPruefer, &Spielzeug, &liste)
        .map(|_| ())
        .unwrap_err();
    match err {
        AngebotFehler::NameZwist {
            descriptor,
            manifest,
        } => {
            assert_eq!(
                (descriptor.as_str(), manifest.as_str()),
                ("andere.sache", "spiele.raider")
            );
        }
        other => panic!("NameZwist erwartet, kam {other:?}"),
    }
    // Unlesbares Manifest bleibt ein eigener Fall (nicht "kein Manifest").
    let muell = {
        let deskriptor = "target=\"spiele.raider\"\nversion=\"0.2.1\"\nnonce=7\n";
        let p = Package {
            manifest: deskriptor.as_bytes(),
            entries: vec![Entry {
                path: b"manifest".to_vec(),
                data: b"nur quatsch".to_vec(),
            }],
        };
        p.pack(&Spielzeug, &SpielzeugZeichen).expect("packen")
    };
    match rosspaket::angebot::aufnehmen(&muell, &SpielzeugPruefer, &Spielzeug, &liste) {
        Err(AngebotFehler::ManifestMuell(_)) => {}
        other => panic!("ManifestMuell erwartet, kam {other:?}"),
    }
}

// -------------------------------------------------------------- Verwaltung

#[test]
fn paragraf10_regeln_gelten_fuer_install_und_entfernen() {
    let mut v = werkstatt(Role::Standard);
    let optional = rpp("spiele.raider", "0.2.1", 7, "optional", &["display"]);
    v.vorrat_hinlegen(&optional, &SpielzeugPruefer, &Spielzeug)
        .expect("Vorrat");
    assert_eq!(
        v.angebot("spiele.raider").map(|a| a.name.as_str()),
        Some("spiele.raider")
    );
    // Standard-Nutzer installiert optional in den eigenen Ordner (§10).
    v.installieren("spiele.raider").expect("installieren");
    let app = v.huelle.find_app("spiele.raider").expect("App");
    assert_eq!(app.scope, Scope::User);
    assert!(!app.bereit, "Erststart braucht Konsent (§17)");
    // Nochmal: Doppelung, nicht Stille.
    assert!(matches!(
        v.installieren("spiele.raider"),
        Err(VerwaltFehler::Ross(Fehler::AppVorhanden))
    ));
    // Standard-Nutzer darf nicht systemweit (§10): das System-Paket bleibt zu.
    let system = rpp("werkzeug.platte", "1.0.0", 3, "system", &[]);
    v.vorrat_hinlegen(&system, &SpielzeugPruefer, &Spielzeug)
        .expect("Vorrat");
    assert!(matches!(
        v.installieren("werkzeug.platte"),
        Err(VerwaltFehler::Ross(Fehler::NurAdmin))
    ));
    // Rechtsklick Entfernung: eigene App sofort, Geschuetztes nie.
    assert_eq!(v.entfernen("spiele.raider"), Ok(Deinstall::Allowed));
    assert!(matches!(
        v.entfernen("werkzeug.platte"),
        Err(VerwaltFehler::Ross(Fehler::AppUnbekannt))
    ));
}

#[test]
fn admin_setzt_systemrecht_und_core_bleibt_geschuetzt() {
    let mut v = werkstatt(Role::Admin);
    let core = rpp("kern.stamm", "1.0.0", 1, "core", &[]);
    let system = rpp("werkzeug.platte", "1.0.0", 3, "system", &[]);
    v.vorrat_hinlegen(&core, &SpielzeugPruefer, &Spielzeug)
        .expect("Vorrat");
    v.vorrat_hinlegen(&system, &SpielzeugPruefer, &Spielzeug)
        .expect("Vorrat");
    v.installieren("kern.stamm").expect("core als Admin");
    v.installieren("werkzeug.platte").expect("system als Admin");
    assert_eq!(
        v.huelle.find_app("kern.stamm").expect("App").scope,
        Scope::System
    );
    // §10: core/system sind vor Entfernung geschuetzt — Grund ist die Klasse.
    match v.entfernen("kern.stamm") {
        Err(VerwaltFehler::Ross(Fehler::KlasseGeschuetzt(Class::Core))) => {}
        other => panic!("KlasseGeschuetzt(Core) erwartet, kam {other:?}"),
    }
    match v.entfernen("werkzeug.platte") {
        Err(VerwaltFehler::Ross(Fehler::KlasseGeschuetzt(Class::System))) => {}
        other => panic!("KlasseGeschuetzt(System) erwartet, kam {other:?}"),
    }
}

#[test]
fn kernel_paket_wird_nicht_zur_app() {
    // Dasselbe Depot-Gold wie im Rescue (M3-8): target=kernel — die
    // Paketverwaltung weist es ab, der Update-Weg (§8) ist der Besitzer.
    const DEPOT: &[u8] = include_bytes!("../../rossmod/testfixtures/depot_v2.bin");
    // Das Depot-Gold ist seit M13 echt Ed25519-signiert (Verleger-Anker). Die
    // Aufnahme des Kernel-Pakets braucht deshalb das echte Backend; der
    // Manifest-Zusatz unten bleibt beim Spielzeug-Backend (Toy-Signatur).
    use rossmod::{Ed25519Verifier, Sha256Digester};
    const ROSS_VERLAG: [u8; 32] = [
        0xc5, 0x2a, 0x7d, 0x6f, 0x85, 0x05, 0x65, 0xf8, 0xc8, 0x2e, 0x17, 0xa4, 0xb7, 0x6c, 0xd4,
        0xcd, 0x0f, 0x59, 0x99, 0x2f, 0xc2, 0x24, 0x5d, 0x6d, 0x00, 0x81, 0xc9, 0x7a, 0x04, 0x2c,
        0x68, 0xec,
    ];
    let mut v = werkstatt(Role::Admin);
    v.verleger
        .aufnehmen(&ROSS_VERLAG, "Ross-Werkstatt")
        .expect("Verlag-Anker");
    let kopf =
        rossmod::depot::kopf_lesen(&DEPOT[..rossmod::depot::KOPF_GROESSE], DEPOT.len() as u64)
            .expect("Kopf");
    let paket = &DEPOT
        [rossmod::depot::KOPF_GROESSE..rossmod::depot::KOPF_GROESSE + kopf.paket_len as usize];
    let a = v
        .vorrat_hinlegen(paket, &Ed25519Verifier, &Sha256Digester)
        .expect("Angebot");
    assert!(a.ist_kernel);
    assert_eq!(v.installieren("kernel"), Err(VerwaltFehler::KernelPaket));
    // Kernel-Paket mit Manifest-Eintrag ist unplausibel — eigene Stufe.
    let zusaetzlich = {
        let deskriptor = "target=\"kernel\"\nversion=\"9.9.9\"\nnonce=1\n";
        let manifest =
            "name = \"kern.stamm\"\nversion = \"9.9.9\"\nclass = \"core\"\nabi = \"ross/1\"\n";
        let p = Package {
            manifest: deskriptor.as_bytes(),
            entries: vec![Entry {
                path: b"manifest".to_vec(),
                data: manifest.as_bytes().to_vec(),
            }],
        };
        p.pack(&Spielzeug, &SpielzeugZeichen).expect("packen")
    };
    match v.vorrat_hinlegen(&zusaetzlich, &SpielzeugPruefer, &Spielzeug) {
        Err(VerwaltFehler::Angebot(AngebotFehler::KernelZusatz)) => {}
        other => panic!("KernelZusatz erwartet, kam {other:?}"),
    }
}

// ----------------------------------------------------------------- Konsent

#[test]
fn konsent_gilt_nur_fuer_den_gezeigten_stand() {
    let mut v = werkstatt(Role::Standard);
    let paket = rpp("spiele.raider", "0.2.1", 7, "optional", &["display"]);
    v.vorrat_hinlegen(&paket, &SpielzeugPruefer, &Spielzeug)
        .expect("Vorrat");
    v.installieren("spiele.raider").expect("installieren");
    // Ohne Konsent kein Start, kein Startmenue (§17 einmal wie nie).
    assert!(!v.start_frei("spiele.raider"));
    assert!(v.huelle.startmenue().expect("Menue").is_empty());
    assert!(v.konsent("spiele.raider", Antwort::Nein).is_ok());
    assert!(!v.start_frei("spiele.raider"));
    // Ja macht bereit — Startmenue zeigt die App.
    v.konsent("spiele.raider", Antwort::Ja).expect("Konsent");
    assert!(v.start_frei("spiele.raider"));
    assert_eq!(v.huelle.startmenue().expect("Menue").len(), 1);
    // Update mit neuer Capability: der alte Ja gilt dem neuen Stand nicht.
    let update = rpp(
        "spiele.raider",
        "0.3.0",
        8,
        "optional",
        &["display", "datei.schreiben"],
    );
    v.vorrat_hinlegen(&update, &SpielzeugPruefer, &Spielzeug)
        .expect("Vorrat");
    let neu = v.angebot("spiele.raider").expect("Angebot").clone();
    assert!(
        !v.konsente.frei_fuer(&neu),
        "neue Capabilities sind nie gezeigt"
    );
    // Und das Speichern der Liste haelt genau diesen Stand fest.
    v.konsent("spiele.raider", Antwort::Ja)
        .expect("zweiter Konsent");
    assert!(v.konsente.frei_fuer(&neu));
}

#[test]
fn konsent_text_rundlauf_und_strenge() {
    let liste = Konsentliste::leer();
    assert_eq!(liste.anzahl(), 0);
    let text =
        "spiele.raider|Ross-Werkstatt|display;audio|ja\nwerkzeug.platte|Ross-Werkstatt||nein\n";
    let gelesen = Konsentliste::aus_text(text).expect("rundlauf");
    assert_eq!(gelesen.anzahl(), 2);
    assert_eq!(gelesen.text(), text, "Speichern ist unverlustlich");
    assert_eq!(
        gelesen
            .entscheid_fuer("werkzeug.platte")
            .expect("Eintrag")
            .antwort,
        Antwort::Nein
    );
    // Muell ist ein Fehler, nie ein stillschweigender Konsent.
    assert!(Konsentliste::aus_text("spiele.raider|Wer|display|vielleicht").is_err());
    assert!(Konsentliste::aus_text("nur|zwei|felder").is_err());
    assert!(Konsentliste::aus_text("a.b|Wer|display|ja\na.b|Wer|display|nein\n").is_err());
}

// -------------------------------------------------------------------- CLI

#[test]
fn cli_spricht_die_gleichen_worte_wie_der_desktop() {
    let mut v = werkstatt(Role::Standard);
    let optional = rpp("spiele.raider", "0.2.1", 7, "optional", &["display"]);
    v.vorrat_hinlegen(&optional, &SpielzeugPruefer, &Spielzeug)
        .expect("Vorrat");
    let system = rpp("werkzeug.platte", "1.0.0", 3, "system", &[]);
    v.vorrat_hinlegen(&system, &SpielzeugPruefer, &Spielzeug)
        .expect("Vorrat");

    let antwort = ausfuehren(&mut v, "paket liste");
    assert!(
        antwort.contains("spiele.raider 0.2.1 von Ross-Werkstatt [optional] verfuegbar"),
        "{antwort}"
    );

    assert!(
        ausfuehren(&mut v, "paket installieren werkzeug.platte")
            .starts_with("nein: systemweiter Eingriff braucht Admin"),
        "Paritaet §10"
    );

    let anwort = ausfuehren(&mut v, "paket installieren spiele.raider");
    assert!(
        anwort.starts_with("installiert: spiele.raider 0.2.1"),
        "{anwort}"
    );
    assert!(anwort.contains("Konsent ausstehend"), "{anwort}");

    assert_eq!(
        ausfuehren(&mut v, "konsent spiele.raider ja"),
        "Konsent erteilt — spiele.raider ist startbereit.\n"
    );
    assert!(v.start_frei("spiele.raider"));

    assert_eq!(
        ausfuehren(&mut v, "paket entfernen spiele.raider"),
        "entfernt: spiele.raider.\n"
    );
    assert_eq!(
        ausfuehren(&mut v, "paket entfernen unsichtbar"),
        "nein: keine App dieses Namens.\n"
    );
    // Unbekanntes antwortet mit der Grammatik, nie mit Schweigen.
    assert!(ausfuehren(&mut v, "was soll das").contains("paket liste"));
    assert!(ausfuehren(&mut v, "konsent spiele.raider vielleicht").starts_with("nein:"));
}

#[test]
fn cli_hilft_bei_leerer_werkstatt() {
    let mut v = werkstatt(Role::Standard);
    assert_eq!(
        ausfuehren(&mut v, "paket liste"),
        "keine Pakete im Vorrat.\n"
    );
    assert_eq!(
        ausfuehren(&mut v, "paket zeigen nix"),
        "nein: kein Paket dieses Namens im Vorrat.\n"
    );
}

// ---------------------------------------------------------------- Sperrliste

#[test]
fn sperrliste_entnimmt_dem_regal_das_angebot() {
    // §9: ein Modul auf der Sperrliste darf nicht im Vorrat stehen —
    // die Scheibe mag die Bytes hergeben, die Liste nimmt das Angebot
    // zurueck. Nur der Betroffene geht, das Regal bleibt fuer den Rest
    // wahr; doppelte Ruecknahme ist schweigend erfolglos, nicht bose.
    let mut v = werkstatt(Role::Standard);
    v.vorrat_hinlegen(
        &rpp("spiele.raider", "0.2.1", 1, "optional", &["display"]),
        &SpielzeugPruefer,
        &Spielzeug,
    )
    .expect("Angebot raider");
    v.vorrat_hinlegen(
        &rpp("werkzeug.platte", "1.0.0", 2, "system", &[]),
        &SpielzeugPruefer,
        &Spielzeug,
    )
    .expect("Angebot platte");
    assert!(
        v.vorrat_entnehmen("spiele.raider"),
        "Angebot ist zuruecknehmbar"
    );
    assert!(
        !v.vorrat_entnehmen("spiele.raider"),
        "zweites Mal liegt nichts mehr"
    );
    assert_eq!(v.angebot("spiele.raider"), None);
    assert!(
        v.angebot("werkzeug.platte").is_some(),
        "der Nachbar bleibt unangetastet"
    );
    assert_eq!(v.inventar().len(), 1);
}

// ------------------------------------------------- M12-2: Dateizweck-Kette

/// Ein `ross/2`-Modulpaket durch die echte Pruefkette (Signatur → Verlag →
/// Manifest → Verzeichnis-Deckung). Beweist, dass M12-2 nicht nur in rossmod
/// testet, sondern in rosspaket andockt: Nur ein deckendes Verzeichnis wird
/// Angebot; jeder Verstoß wird fail-closed abgelehnt.
#[test]
fn ross2_verzeichnis_wird_in_der_pruefkette_durchgesetzt() {
    use rossmod::zweckpruefung::ZweckFehler;

    let mut verleger = Verlegerliste::leer();
    verleger
        .aufnehmen(b"verlag-1", "Ross-Werkstatt")
        .expect("Verlag");

    // Deskriptor (Container-Header) und Modul-Manifest (Eintrag `manifest`)
    // mit Einstieg + Deklaration der einzigen Nutzdatei.
    let deskriptor = "target=\"spiele.raider\"\nversion=\"0.2.1\"\nnonce=7\n";
    let manifest = "name = \"spiele.raider\"\nversion = \"0.2.1\"\nclass = \"optional\"\nabi = \"ross/2\"\neinstieg = \"programm.rex\"\ncapabilities = [\"display\"]\n\n[[datei]]\npfad = \"programm.rex\"\nzweck = \"einstieg\"\n";

    let baut = |manifest: &str, zusaetze: &[&[u8]]| -> Vec<u8> {
        let mut entries = vec![
            Entry {
                path: b"manifest".to_vec(),
                data: manifest.as_bytes().to_vec(),
            },
            Entry {
                path: b"programm.rex".to_vec(),
                data: vec![0x7f, b'E', b'L', b'F'],
            },
        ];
        for z in zusaetze {
            entries.push(Entry {
                path: z.to_vec(),
                data: vec![0],
            });
        }
        Package {
            manifest: deskriptor.as_bytes(),
            entries,
        }
        .pack(&Spielzeug, &SpielzeugZeichen)
        .expect("packen")
    };

    // (a) Deckend: genau eine deklarierte Datei, sie ist da — wird Angebot.
    let ok = aufnehmen(
        &baut(manifest, &[]),
        &SpielzeugPruefer,
        &Spielzeug,
        &verleger,
    )
    .expect("deckendes ross/2 wird Angebot");
    assert_eq!(ok.name, "spiele.raider");
    // M12-3: Die geprüfte Deklaration liegt als Katalog beim Angebot bei.
    assert_eq!(ok.katalog.einstieg(), Some("programm.rex"));
    assert_eq!(ok.katalog.anzahl(), 1);
    assert!(ok.katalog.ist_ausfuehrbar("programm.rex"));
    assert_eq!(
        ok.katalog.was_ist("programm.rex"),
        Some(rosslib::Dateizweck::Einstieg)
    );

    // (b) Blinde Datei: Container fuehrt etwas mit, das kein Zweck deklariert.
    let blind = baut(manifest, &[b"daten/uebersehen.bin"]);
    assert!(matches!(
        aufnehmen(&blind, &SpielzeugPruefer, &Spielzeug, &verleger),
        Err(AngebotFehler::Zweck(ZweckFehler::ZweckFehlt(_)))
    ));

    // (c) Geisterpfad: das Verzeichnis deklariert eine Datei, die fehlt.
    let geist = "name = \"spiele.raider\"\nversion = \"0.2.1\"\nclass = \"optional\"\nabi = \"ross/2\"\neinstieg = \"programm.rex\"\n\n[[datei]]\npfad = \"programm.rex\"\nzweck = \"einstieg\"\n\n[[datei]]\npfad = \"daten/fehlt.bin\"\nzweck = \"ressource\"\n";
    assert!(matches!(
        aufnehmen(&baut(geist, &[]), &SpielzeugPruefer, &Spielzeug, &verleger),
        Err(AngebotFehler::Zweck(ZweckFehler::DateiFehlt(_)))
    ));

    // (d) Kein Einstieg: die deklarierte Datei traegt keinen Zweck-Einstieg.
    let ohne = "name = \"spiele.raider\"\nversion = \"0.2.1\"\nclass = \"optional\"\nabi = \"ross/2\"\neinstieg = \"programm.rex\"\n\n[[datei]]\npfad = \"programm.rex\"\nzweck = \"daten\"\n";
    assert!(matches!(
        aufnehmen(&baut(ohne, &[]), &SpielzeugPruefer, &Spielzeug, &verleger),
        Err(AngebotFehler::Zweck(ZweckFehler::KeinEinstieg))
    ));

    // (e) ross/1 bleibt davon unberuehrt — das bestehende rpp-Paket geht durch.
    let alt = rpp("werkzeug.platte", "1.0.0", 3, "system", &[]);
    let alt_angebot = aufnehmen(&alt, &SpielzeugPruefer, &Spielzeug, &verleger).expect("ross/1");
    // M12-3: Das Grund-ABI traegt keine Zwecke — der Katalog ist leer, nichts
    // ist allein nach diesem Weg ausführbar.
    assert_eq!(alt_angebot.katalog.anzahl(), 0);
    assert!(!alt_angebot.katalog.ist_ausfuehrbar("programm.rex"));
}
