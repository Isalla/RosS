//! M15-1-Abnahme (docs/33): der Pforten-Kern `rosspaket::pforte::erlaube` —
//! Signatur → Verleger-Allowliste (= Anker-Tafel, zweckgebunden) → Zweck,
//! feste Reihenfolge, jede Absage benannt.
//!
//! Bewiesen wird mit **echter** Krypto (Ed25519 + SHA-256, M13) an echten
//! Tafel-Bytes (M21-Builder) — nicht mit Platzhalter-Digesten: die Pforte
//! entscheidet über Vertrauen, und das ist nur mit echter Signaturkette ein
//! Beweis. Der Kern der Verschärfung gegenüber der Aufnahme: ein Schlüssel
//! gilt **nur für seinen Zweck** (§17), und die Pforte prüft bei **jedem**
//! Start gegen die Tafel — nicht einmal bei der Aufnahme.

use rossanker::tafel::{eintrag_von, tafel_bauen, Eintragbau};
use rossanker::Zweck;
use rosslib::ed25519::{self, SecretKey};
use rossmod::container::{Entry, Package};
use rossmod::krypto::{Ed25519Signer, Ed25519Verifier, Sha256Digester};
use rossmod::zweckpruefung::ZweckFehler;
use rosspaket::angebot::aufnehmen;
use rosspaket::pforte::{erlaube, Abweisung};
use rosspaket::verlag::Verlegerliste;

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
    assert_eq!(f.zweck, Zweck::Modul);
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
    assert_eq!(f.zweck, Zweck::Update);
    assert!(f.angebot.ist_kernel);
}

#[test]
fn verlagsanker_startet_kein_modul_zweckfremd() {
    // Der M15-Kern gegenüber der Aufnahme: echt signiert, der Schlüssel
    // steht auf der Tafel — aber nur als `update`. Die Aufnahme liesse ihn
    // durch (gemischte Verlegerliste, wie der Kernel heute), die Pforte
    // nicht: Zweck ≠ Recht (§17).
    let paket = modul_paket(S_VERLAG);
    let mut gemischt = Verlegerliste::leer();
    gemischt
        .aufnehmen(&ed25519::public_key(&saame(S_VERLAG)), "verlag")
        .expect("verlag");
    gemischt
        .aufnehmen(&ed25519::public_key(&saame(S_MODUL)), "modul")
        .expect("modul");
    assert!(
        aufnehmen(&paket, &Ed25519Verifier, &Sha256Digester, &gemischt).is_ok(),
        "Referenz: die Aufnahme (gemischte Liste) liesse das durch"
    );
    assert_eq!(
        erlaube(&paket, &standard_tafel(), None),
        Err(Abweisung::ZweckFremd)
    );
}

#[test]
fn modulanker_startet_kein_depot_zweckfremd() {
    // Die Gegenrichtung: ein Modulverlag schreibt kein Depot.
    assert_eq!(
        erlaube(&depot_paket(S_MODUL, false), &standard_tafel(), None),
        Err(Abweisung::ZweckFremd)
    );
}

#[test]
fn unbekannter_schluessel_wird_abgewiesen_und_benannt() {
    // V3-Kern: kryptografisch einwandfrei signiert, aber niemand kennt den
    // Schlüssel — abgelehnt, und der Fundtext steht bereit (S-3).
    let grund =
        erlaube(&modul_paket(S_FREMD), &standard_tafel(), None).expect_err("Unbekannt startet nie");
    assert_eq!(grund, Abweisung::KeinVerlag);
    assert_eq!(grund.grund(), "Schluessel nicht auf der Tafel");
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
fn tafel_ohne_anker_dieses_zwecks_keine_anker() {
    // Nur `update` und `tafel` auf der Tafel — Modul-Starte hat nichts,
    // wogegen zu prüfen wäre: fail-closed, nicht „ohne Liste durchlassen”.
    let tafel = tafel_bauen_mit(&[
        eintrag_von(&saame(S_VERLAG), Zweck::Update, false),
        eintrag_von(&saame(S_VERW), Zweck::Tafel, true),
    ]);
    assert_eq!(
        erlaube(&modul_paket(S_MODUL), &tafel, None),
        Err(Abweisung::KeineAnker)
    );
    // Derselbe Schlüssel, derselbe Tafel-Rumpf — Depot geht.
    assert!(erlaube(&depot_paket(S_VERLAG, false), &tafel, None).is_ok());
}

#[test]
fn widerrufener_anker_startet_nicht_mehr() {
    // M15-3-Vorweg: Sperre des `modul`-Ankers A, zweiter gültiger Anker B
    // auf der Tafel. Neu Starts mit A scheitern **benannt** an der Sperre
    // (nicht unspezifisch an „nicht auf der Liste”).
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
fn kernel_paket_mit_manifest_eintrag_wird_abgewiesen() {
    // Kernel-Ziel mit Manifest-Eintrag redet mit zwei Mündern — die
    // Zweck-Stufe weist es benannt ab (Angebot-Regel, hier Pfortengrund).
    assert_eq!(
        erlaube(&depot_paket(S_VERLAG, true), &standard_tafel(), None),
        Err(Abweisung::KernelZusatz)
    );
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
