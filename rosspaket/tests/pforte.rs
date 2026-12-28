//! M15-Abnahme (docs/33): der Pforten-Kern `rosspaket::pforte::erlaube` —
//! Signatur → Verleger-Allowliste (= Anker-Tafel, zweckgebunden) → Zweck,
//! feste Reihenfolge, jede Absage benannt.
//!
//! Bewiesen wird mit **echter** Krypto (Ed25519 + SHA-256, M13) an echten
//! Tafel-Bytes (M21-Builder) — nicht mit Platzhalter-Digesten: die Pforte
//! entscheidet über Vertrauen, und das ist nur mit echter Signaturkette ein
//! Beweis. Der Kern gegenüber der Aufnahme: geprüft wird **zweckgebunden**
//! mit Unterordnung (`update` über `modul`, §17), und die Pforte prüft bei
//! **jedem** Start gegen die Tafel — nicht einmal bei der Aufnahme.

use rossanker::tafel::{eintrag_von, tafel_bauen, Eintragbau};
use rossanker::Zweck;
use rosslib::ed25519::SecretKey;
use rossmod::container::{Entry, Package};
use rossmod::krypto::{Ed25519Signer, Sha256Digester};
use rossmod::zweckpruefung::ZweckFehler;
use rosspaket::pforte::{buergt, erlaube, Abweisung};
use rosspaket::verwaltung::Verwaltung;

fn saame(text: &[u8]) -> SecretKey {
    rosslib::sha::sha256(text)
}

fn signer(text: &[u8]) -> Ed25519Signer {
    Ed25519Signer::from_seed(&saame(text))
}

const S_VERLAG: &[u8] = b"Pforte-Test Verlagsanker update";
const S_MODUL: &[u8] = b"Pforte-Test Modulverlag modul";
const S_VERW: &[u8] = b"Pforte-Test Tafelverwaltung";
const S_FREMD: &[u8] = b"Pforte-Test Unbekannter Schluessel";
const S_ZUSATZ: &[u8] = b"Pforte-Test zweiter Modulverlag";
const S_PRUEFER: &[u8] = b"Pforte-Test Gegenpruefer";

// --------------------------------------------------------------- Pakete ----
// Dasselbe ross/2-Raster wie die Aufnahme-Tests (engine_aufnahme): Manifest
// plus die fünf deklarierten Dateien — Deckung in beide Richtungen.
const MANIFEST: &str = concat!(
    "name = \"spiele.raider\"\n",
    "version = \"0.2.1\"\n",
    "class = \"optional\"\n",
    "abi = \"ross/2\"\n",
    "capabilities = [\"display\"]\n",
    "einstieg = \"spiel.rex\"\n",
    "\n[[datei]]\npfad = \"spiel.rex\"\nzweck = \"einstieg\"\n",
    "\n[[datei]]\npfad = \"lib/physik.rex\"\nzweck = \"bibliothek\"\n",
    "\n[[datei]]\npfad = \"daten/held.png\"\nzweck = \"ressource\"\n",
    "\n[[datei]]\npfad = \"daten/welt.json\"\nzweck = \"konfiguration\"\n",
    "\n[[datei]]\npfad = \"modell/stimme.gguf\"\nzweck = \"modell\"\n",
);
const DESKRIPTOR: &str = "target=\"spiele.raider\"\nversion=\"0.2.1\"\nnonce=7\n";
const DEPOT_DESKRIPTOR: &str = "target = \"kernel\"\nversion = \"1.0.0\"\nnonce = 3\n";

fn modul_paket(text: &[u8]) -> Vec<u8> {
    modul_paket_ohne(text, &[])
}

/// Modul-Paket; `fehlend` listet Pfadnamen, die im Container fehlen obwohl
/// sie deklariert sind (Geisterpfad-Absage der Zweck-Stufe).
fn modul_paket_ohne(text: &[u8], fehlend: &[&str]) -> Vec<u8> {
    let nutzt = [
        "spiel.rex",
        "lib/physik.rex",
        "daten/held.png",
        "daten/welt.json",
        "modell/stimme.gguf",
    ];
    let mut entries = vec![Entry {
        path: b"manifest".to_vec(),
        data: MANIFEST.as_bytes().to_vec(),
    }];
    for p in nutzt {
        if fehlend.contains(&p) {
            continue;
        }
        entries.push(Entry {
            path: p.as_bytes().to_vec(),
            data: b"inhalt".to_vec(),
        });
    }
    Package {
        manifest: DESKRIPTOR.as_bytes(),
        entries,
    }
    .pack(&Sha256Digester, &signer(text))
    .expect("packen")
}

fn depot_paket(text: &[u8], mit_manifest: bool) -> Vec<u8> {
    let mut entries = vec![Entry {
        path: b"kernel.efi".to_vec(),
        data: b"MZ-abbild".to_vec(),
    }];
    if mit_manifest {
        entries.push(Entry {
            path: b"manifest".to_vec(),
            data: MANIFEST.as_bytes().to_vec(),
        });
    }
    Package {
        manifest: DEPOT_DESKRIPTOR.as_bytes(),
        entries,
    }
    .pack(&Sha256Digester, &signer(text))
    .expect("packen")
}

// ---------------------------------------------------------------- Tafeln ---
fn tafel_bauen_mit(eintraege: &[Eintragbau]) -> Vec<u8> {
    let verw = saame(S_VERW);
    tafel_bauen(eintraege, 1, 1, &[(&verw, 0)])
}

/// Die Pforten-Tafel: `update` (Verlag), `modul` (Modulverlag), `tafel`
/// (Verwaltung) — dieselbe Zweck-Strenge wie die eingebrannte Starttafel.
fn standard_tafel() -> Vec<u8> {
    tafel_bauen_mit(&[
        eintrag_von(&saame(S_VERLAG), Zweck::Update, false),
        eintrag_von(&saame(S_MODUL), Zweck::Modul, false),
        eintrag_von(&saame(S_VERW), Zweck::Tafel, true),
    ])
}

// ------------------------------------------------------------- Beweise -----

#[test]
fn modul_mit_modul_anker_wird_freigegeben() {
    let f =
        erlaube(&modul_paket(S_MODUL), &standard_tafel(), None).expect("Modulanker startet Modul");
    assert_eq!(f.pflicht, Zweck::Modul);
    assert_eq!(f.buerge, Zweck::Modul, "hier buergt der Modulanker selbst");
    assert_eq!(f.angebot.name, "spiele.raider");
    // §17: der Herausgeber kommt aus der Tafel (Eintrag-Index), nie aus
    // einem Feld, das der Paketautor drehen kann.
    assert_eq!(f.angebot.hersteller, "tafel-1");
    assert_eq!(f.angebot.katalog.einstieg(), Some("spiel.rex"));
}

#[test]
fn depot_mit_update_anker_wird_freigegeben() {
    let f = erlaube(&depot_paket(S_VERLAG, false), &standard_tafel(), None)
        .expect("Verlagsanker startet Depot");
    assert_eq!(f.pflicht, Zweck::Update);
    assert_eq!(f.buerge, Zweck::Update);
    assert!(f.angebot.ist_kernel);
}

#[test]
fn update_anker_startet_modul_unterordnung() {
    // Die erlaubte Richtung (Unterordnung, docs/33): derselbe Verlag, der
    // das System überschreiben dürfte, darf ein Modul ausliefern — das ist
    // keine neue Erlaubnis aus einem Zweck heraus. Sichtbar bleibt sie in
    // `buerge`, darum ist die Bindung entschieden und nicht verwischt.
    let f = erlaube(&modul_paket(S_VERLAG), &standard_tafel(), None)
        .expect("update-Anker buergt fuer ein Modul");
    assert_eq!(f.pflicht, Zweck::Modul);
    assert_eq!(f.buerge, Zweck::Update, "gebürgt hat der stärkere Anker");
}

#[test]
fn modul_anker_startet_kein_depot_zweckfremd() {
    // Die scharfe Richtung — der M15-Kern: wer Module liefern darf, darf
    // **nicht** das System überschreiben. Die Aufnahme liesse ihn durch
    // (gemischte Verlegerliste, wie der Kernel sie seit M21-2-B führt),
    // die Pforte nicht (§17: Zweck ≠ Recht).
    assert_eq!(
        erlaube(&depot_paket(S_MODUL, false), &standard_tafel(), None),
        Err(Abweisung::ZweckFremd)
    );
}

#[test]
fn fremder_zweck_buergt_fuer_keinen_start() {
    // Ein Gegenprüfer-Anker (`pruefung`, M21-2-C) steht auf der Tafel und
    // signiert echt — aber er liefert keine Pakete und schreibt kein Depot.
    // Beide Richtungen nennen denselben Grund, nicht „nicht auf der Liste".
    let tafel = tafel_bauen_mit(&[
        eintrag_von(&saame(S_VERLAG), Zweck::Update, false),
        eintrag_von(&saame(S_MODUL), Zweck::Modul, false),
        eintrag_von(&saame(S_PRUEFER), Zweck::Pruefung, false),
        eintrag_von(&saame(S_VERW), Zweck::Tafel, true),
    ]);
    assert_eq!(
        erlaube(&modul_paket(S_PRUEFER), &tafel, None),
        Err(Abweisung::ZweckFremd)
    );
    assert_eq!(
        erlaube(&depot_paket(S_PRUEFER, false), &tafel, None),
        Err(Abweisung::ZweckFremd)
    );
    // Die Stufenfolge selbst ist eine einzige, öffentliche Regel.
    assert!(buergt(Zweck::Modul, Zweck::Update));
    assert!(!buergt(Zweck::Update, Zweck::Modul));
    assert!(!buergt(Zweck::Modul, Zweck::Pruefung));
    assert!(!buergt(Zweck::Update, Zweck::Akte));
}

#[test]
fn unbekannter_schluessel_wird_abgewiesen_und_benannt() {
    // V3-Kern: kryptografisch einwandfrei signiert, aber niemand kennt den
    // Schlüssel — abgelehnt, und der Fundtext steht bereit (S-3).
    let grund =
        erlaube(&modul_paket(S_FREMD), &standard_tafel(), None).expect_err("Unbekannt startet nie");
    assert_eq!(grund, Abweisung::KeinVerlag);
    assert_eq!(grund.grund(), "Signaturschluessel nicht auf der Tafel");
    assert!(grund.ist_vertrauenssache(), "V3-Fund ist Vertrauenssache");
}

#[test]
fn stufe_1_vor_stufe_2_signaturbruch_zuerst() {
    // Feste Reihenfolge (§13-Tor 1): ein Paket mit gebrochener Signatur UND
    // fremdem Schlüssel nennt die Signatur — nicht den Verlag. Die Kette
    // wird nie rückwärts gegangen.
    let mut paket = modul_paket(S_FREMD);
    let letzte = paket.len() - 1;
    paket[letzte] ^= 0x01;
    assert_eq!(
        erlaube(&paket, &standard_tafel(), None),
        Err(Abweisung::SignatureFalsch)
    );
}

#[test]
fn unlesbare_tafel_beglaubigt_nichts_fail_closed() {
    // Selbst die beste Signatur startet nichts ohne lesbare Tafel.
    let paket = modul_paket(S_MODUL);
    assert_eq!(
        erlaube(&paket, b"muell", None),
        Err(Abweisung::TafelUnlesbar),
        "Voraussetzung steht vor der Kette"
    );
    assert_eq!(
        erlaube(b"auch-paket-muell", b"muell", None),
        Err(Abweisung::TafelUnlesbar)
    );
}

#[test]
fn tafel_ohne_buergenden_anker_keine_anker() {
    // Nur `tafel` und `pruefung` auf der Tafel — die Verwaltung beglaubigt
    // Wechsel, aber keine Starts. Für beide Pflichten gilt: nichts, wogegen
    // zu prüfen wäre ⇒ fail-closed, nicht „ohne Liste durchlassen".
    let tafel = tafel_bauen_mit(&[
        eintrag_von(&saame(S_VERW), Zweck::Tafel, true),
        eintrag_von(&saame(S_PRUEFER), Zweck::Pruefung, false),
    ]);
    assert_eq!(
        erlaube(&modul_paket(S_MODUL), &tafel, None),
        Err(Abweisung::KeineAnker)
    );
    assert_eq!(
        erlaube(&depot_paket(S_VERLAG, false), &tafel, None),
        Err(Abweisung::KeineAnker)
    );
    // Derselbe Tafel-Rumpf, ein update-Anker dazu — Depot und Modul des
    // Verlags gehen (Unterordnung), ein fremder Modulverlag bleibt draussen.
    let mit_update = tafel_bauen_mit(&[
        eintrag_von(&saame(S_VERLAG), Zweck::Update, false),
        eintrag_von(&saame(S_VERW), Zweck::Tafel, true),
    ]);
    assert!(erlaube(&depot_paket(S_VERLAG, false), &mit_update, None).is_ok());
    assert!(erlaube(&modul_paket(S_VERLAG), &mit_update, None).is_ok());
    assert_eq!(
        erlaube(&modul_paket(S_MODUL), &mit_update, None),
        Err(Abweisung::KeinVerlag),
        "ohne modul-Anker gilt der Modulverlag-Schluessel nicht"
    );
}

#[test]
fn widerrufener_anker_startet_nicht_mehr() {
    // M15-3-Vorweg: Sperre des `modul`-Ankers A, zweiter gültiger Anker B
    // auf der Tafel. Neue Starts mit A scheitern **benannt** an der Sperre
    // (nicht unspezifisch an „nicht auf der Liste").
    let mut a = eintrag_von(&saame(S_MODUL), Zweck::Modul, false);
    a.gesperrt = true;
    let tafel = tafel_bauen_mit(&[
        eintrag_von(&saame(S_VERLAG), Zweck::Update, false),
        a,
        eintrag_von(&saame(S_ZUSATZ), Zweck::Modul, false),
        eintrag_von(&saame(S_VERW), Zweck::Tafel, true),
    ]);
    assert_eq!(
        erlaube(&modul_paket(S_MODUL), &tafel, None),
        Err(Abweisung::AnkerGesperrt)
    );
    // Anker B gilt unbenommen.
    assert!(erlaube(&modul_paket(S_ZUSATZ), &tafel, None).is_ok());
}

#[test]
fn widerrufener_update_anker_schreibt_kein_depot() {
    // Dasselbe Gesetz an der stärkeren Pflicht: ist der update-Anker
    // widerrufen, bleibt das Depot zu — Unterordnung hilft ihm nicht, weil
    // die Sperre vor der Bürgschaft steht.
    let mut u = eintrag_von(&saame(S_VERLAG), Zweck::Update, false);
    u.gesperrt = true;
    let tafel = tafel_bauen_mit(&[
        u,
        eintrag_von(&saame(S_MODUL), Zweck::Modul, false),
        eintrag_von(&saame(S_VERW), Zweck::Tafel, true),
    ]);
    assert_eq!(
        erlaube(&depot_paket(S_VERLAG, false), &tafel, None),
        Err(Abweisung::AnkerGesperrt)
    );
}

#[test]
fn frist_gilt_nur_mit_echter_zeit() {
    // docs/39 offener Punkt 3: ohne Zeit ist die Frist eine Behauptung —
    // die Pforte prüft sie nicht (kein Scheinurteil). Mit Zeit: benannt.
    let mut alt = eintrag_von(&saame(S_MODUL), Zweck::Modul, false);
    alt.bis = 100;
    let tafel = tafel_bauen_mit(&[
        eintrag_von(&saame(S_VERLAG), Zweck::Update, false),
        alt,
        eintrag_von(&saame(S_ZUSATZ), Zweck::Modul, false),
        eintrag_von(&saame(S_VERW), Zweck::Tafel, true),
    ]);
    let paket = modul_paket(S_MODUL);
    assert!(
        erlaube(&paket, &tafel, None).is_ok(),
        "ohne Uhr keine Fristprüfung"
    );
    assert_eq!(
        erlaube(&paket, &tafel, Some(200)),
        Err(Abweisung::AnkerAusgelaufen)
    );
    // Mit Zeit innerhalb der Frist gilt er wieder.
    assert!(erlaube(&paket, &tafel, Some(50)).is_ok());
}

#[test]
fn zweck_stufe_drei_entscheidet_uber_den_einstieg() {
    // Stufe 1 und 2 sind bestanden (echte Signatur, richtiger Anker) —
    // erst jetzt richtet die M12-2-Zweckprüfung das Paket hin: die
    // deklarierte Datei fehlt im Container ⇒ Geisterpfad, benannt.
    let paket = modul_paket_ohne(S_MODUL, &["daten/held.png"]);
    match erlaube(&paket, &standard_tafel(), None) {
        Err(Abweisung::Zweck(ZweckFehler::DateiFehlt(p))) => {
            assert_eq!(p, "daten/held.png", "der Geisterpfad ist benannt");
        }
        anderes => panic!("erwartet Zweck(DateiFehlt), gekommen: {anderes:?}"),
    }
}

#[test]
fn kernfehler_sind_keine_vertrauenssache() {
    // Die vom Nutzer gewählte Trennung (docs/33): V3 meldet den Fund einer
    // fremden Quelle, nicht jedes Missgeschick. Ein Geisterpfad bleibt eine
    // Absage der bisherigen Art — ein Widerruf ist eine Vertrauenssache.
    let paket = modul_paket_ohne(S_MODUL, &["spiel.rex"]);
    let fehlend = erlaube(&paket, &standard_tafel(), None).expect_err("Geisterpfad");
    assert!(
        !fehlend.ist_vertrauenssache(),
        "Strukturmangel ist kein V3-Fund: {}",
        fehlend.grund()
    );
    assert!(Abweisung::ZweckFremd.ist_vertrauenssache());
    assert!(Abweisung::AnkerGesperrt.ist_vertrauenssache());
}

#[test]
fn kernel_paket_mit_manifest_eintrag_wird_abgewiesen() {
    // Kernel-Ziel mit Manifest-Eintrag redet mit zwei Mündern — die
    // Zweck-Stufe weist es benannt ab (Angebot-Regel, hier Pfortengrund).
    assert_eq!(
        erlaube(&depot_paket(S_VERLAG, true), &standard_tafel(), None),
        Err(Abweisung::KernelZusatz)
    );
}

#[test]
fn vorrat_durch_pforte_legt_nur_geprueftes_ab() {
    // Der Produktionsweg des Kernels (M15-2): das Regal fuellt allein die
    // Pforte — eine Absage erreicht den Vorrat nicht, und ihr Grund bleibt
    // benannt zurueck (der Meldeweg des Kernels speist ihn unveraendert).
    let tafel = standard_tafel();
    let mut v = Verwaltung::neu();
    // Unterordnung: das Modul des Verlags darf ins Regal.
    let f = v
        .vorrat_durch_pforte(&modul_paket(S_VERLAG), &tafel, None)
        .expect("Verlagsmodul geht durch die Pforte");
    assert_eq!(f.angebot.name, "spiele.raider");
    assert!(v.angebot("spiele.raider").is_some(), "das Regal traegt es");
    // Das Depot mit dem modul-Anker: Absage, und nichts steht im Regal.
    let absage = v
        .vorrat_durch_pforte(&depot_paket(S_MODUL, false), &tafel, None)
        .expect_err("modul-Anker schreibt kein Depot");
    assert_eq!(absage, Abweisung::ZweckFremd);
    assert_eq!(
        v.inventar().len(),
        1,
        "die Absage hinterliesse kein Angebot"
    );
    // Und ein Geisterpfad-Paket geht ebenfalls nicht durch — als Absage der
    // bisherigen Art, nicht als V3-Fund.
    let muell = v
        .vorrat_durch_pforte(&modul_paket_ohne(S_MODUL, &["spiel.rex"]), &tafel, None)
        .expect_err("Einstieg fehlt");
    assert!(!muell.ist_vertrauenssache());
    assert_eq!(v.inventar().len(), 1);
}

#[test]
fn jeder_abweisungsgrund_hat_seinen_text() {
    // S-3: der Journal-Text muss fest stehen, bevor der Kernel einspeist —
    // leer oder doppelt wäre ein Grund-Raten (§17).
    use rossmod::zweckpruefung::ZweckFehler as Z;
    let alle = [
        Abweisung::TafelUnlesbar,
        Abweisung::KeineAnker,
        Abweisung::SignatureFalsch,
        Abweisung::KeinVerlag,
        Abweisung::ZweckFremd,
        Abweisung::AnkerGesperrt,
        Abweisung::AnkerAusgelaufen,
        Abweisung::Struktur,
        Abweisung::Deskriptor,
        Abweisung::ManifestFehlt,
        Abweisung::ManifestMuell,
        Abweisung::NameZwist,
        Abweisung::KernelZusatz,
        Abweisung::Zweck(Z::KeinEinstieg),
        Abweisung::Zweck(Z::MehrdeutigerEinstieg),
        Abweisung::Zweck(Z::EinstiegZwist {
            feld: String::from("einstieg"),
            verzeichnis: String::from("spiel.rex"),
        }),
        Abweisung::Zweck(Z::EinstiegFehlt(String::from("spiel.rex"))),
        Abweisung::Zweck(Z::DateiFehlt(String::from("daten/held.png"))),
        Abweisung::Zweck(Z::ZweckFehlt(String::from("fremd.bin"))),
    ];
    for a in &alle {
        let t = a.grund();
        assert!(!t.is_empty(), "{a:?} nennt keinen Grund");
        assert!(
            alle.iter().filter(|b| b.grund() == t).count() == 1,
            "Grund {t:?} ist nicht eindeutig"
        );
    }
}

// ------------------------------------------------------------- Widerruf ----
// M15-3 (docs/33): der Widerruf eines Ankers entzieht **neuen** Starts das
// Recht — auf beiden Pflichten und ohne die übrigen Anker zu ändern. Der
// wahre Grund bleibt am eigenen Schlüssel benannt (S-3), nicht als Lücke.

fn eintrag_gesperrt(text: &[u8], zweck: Zweck, quorumfaehig: bool) -> Eintragbau {
    let mut e = eintrag_von(&saame(text), zweck, quorumfaehig);
    e.gesperrt = true;
    e
}

#[test]
fn widerrufener_verlagsanker_sperrt_das_depot_aus() {
    let tafel = tafel_bauen_mit(&[
        eintrag_gesperrt(S_VERLAG, Zweck::Update, false),
        eintrag_von(&saame(S_VERW), Zweck::Tafel, true),
    ]);
    let a = erlaube(&depot_paket(S_VERLAG, false), &tafel, None)
        .expect_err("ein widerrufener Anker darf kein Depot starten");
    assert!(
        matches!(a, Abweisung::AnkerGesperrt),
        "wahre Grund erwartet, gefunden: {a:?}"
    );
    assert_eq!(a.grund(), "Anker widerrufen");
    assert!(a.ist_vertrauenssache(), "der Widerruf ist V3-Fund-Art");
}

#[test]
fn widerrufener_verlagsanker_sperrt_auch_das_modul() {
    // Unterordnung hin oder her: was für das Depot nicht mehr bürgt, bürgt
    // auch nicht für ein Modul desselben Verlegers.
    let tafel = tafel_bauen_mit(&[
        eintrag_gesperrt(S_VERLAG, Zweck::Update, false),
        eintrag_von(&saame(S_VERW), Zweck::Tafel, true),
    ]);
    let a = erlaube(&modul_paket(S_VERLAG), &tafel, None)
        .expect_err("widerrufener Schluessel startet nichts");
    assert!(matches!(a, Abweisung::AnkerGesperrt), "gefunden: {a:?}");
}

#[test]
fn widerrufener_modulanker_buergt_nicht_aber_nennt_sich() {
    // Der eigene Eintrag steht noch auf der Tafel — absage-Grund ist der
    // Widerruf, nicht „Schluessel nicht auf der Tafel" (S-3: der wahre
    // Grund wird genannt, nicht die nächstliegende Luecke geraten).
    let tafel = tafel_bauen_mit(&[
        eintrag_von(&saame(S_VERLAG), Zweck::Update, false),
        eintrag_gesperrt(S_MODUL, Zweck::Modul, false),
        eintrag_von(&saame(S_VERW), Zweck::Tafel, true),
    ]);
    let a = erlaube(&modul_paket(S_MODUL), &tafel, None)
        .expect_err("widerrufener Modulanker startet nicht");
    assert!(matches!(a, Abweisung::AnkerGesperrt), "gefunden: {a:?}");
}

#[test]
fn widerruf_eines_ankers_laesst_die_uebrigen_gelten() {
    // Rotationsschärfe: nur der widerrufene Anker fällt; der gültige
    // Verlags-Anker startet weiter Depot und Modul (Unterordnung).
    let tafel = tafel_bauen_mit(&[
        eintrag_von(&saame(S_VERLAG), Zweck::Update, false),
        eintrag_gesperrt(S_MODUL, Zweck::Modul, false),
        eintrag_von(&saame(S_VERW), Zweck::Tafel, true),
    ]);
    let d = erlaube(&depot_paket(S_VERLAG, false), &tafel, None).expect("Depot gilt weiter");
    assert_eq!(d.pflicht, Zweck::Update);
    let m = erlaube(&modul_paket(S_VERLAG), &tafel, None).expect("Modul des Verlags gilt weiter");
    assert_eq!(m.buerge, Zweck::Update);
}

#[test]
fn widerruf_erreicht_auch_das_regal() {
    // Der Produktionsweg (paket_nachweis) füllt das Regal nur durch die
    // Pforte — ein widerrufenes Paket darf auch im Regal nicht landen.
    let tafel = tafel_bauen_mit(&[
        eintrag_gesperrt(S_VERLAG, Zweck::Update, false),
        eintrag_von(&saame(S_VERW), Zweck::Tafel, true),
    ]);
    let mut v = Verwaltung::neu();
    let a = v
        .vorrat_durch_pforte(&depot_paket(S_VERLAG, false), &tafel, None)
        .expect_err("widerrufenes Paket erreicht das Regal nicht");
    assert!(matches!(a, Abweisung::AnkerGesperrt), "gefunden: {a:?}");
    assert!(v.inventar().is_empty(), "nichts abgelegt, was absagt wurde");
}
