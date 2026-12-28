//! Die **Starttafel** (M21-2) — die eingebrannte Wurzel des Kernels.
//!
//! Diese Datei ist der Prüfstein: `kernel/src/main.rs` bettet genau diese
//! Bytes als `STARTTAFEL` ein (`include_bytes!`). Was hier gilt, gilt beim
//! Werden — der Kernel hat keine zweite Prüfinstanz, nur diese Tafel.
//!
//! Besetzung (bewusst minimal, offene Punkte in `docs/39`):
//! * Eintrag 0: **update** — der Verlagsanker aus M13 (Public Key fest
//!   verglichen: `c52a7d6f…`). Er trägt denselben Schlüssel, den
//!   `scripts/ed25519.py` (`ROSS_SAAMEN`) signieren lässt: die Wurzel wird
//!   Struktur, ohne dass sich das Vertrauens-Set ändert.
//! * Eintrag 1: **akte** — Anlagen-Anker (M21-2-D, Public Key fest verglichen:
//!   `c75de289…`): der aus dem Anlagen-Platzhalter-Saame abgeleitete Schlüssel,
//!   der die Akte signiert. Seine Geltung hängt seitdem an der Tafel — ein
//!   Wechsel ohne diesen Eintrag entzieht dem Export die Befugnis.
//! * Eintrag 2: **tafel** — Verwaltungs-Anker. **Platzhalter-Saame** wie der
//!   Anlagen-Saame aus M14-3: bis die Starttafel-Besetzung entschieden ist
//!   (docs/39, offener Punkt 1), ein dokumentierter Prüf-Saame, kein
//!   echtes Geheimnis.

use rossanker::tafel::{genesis_pruefen, lese_tafel, tausch_pruefen};
use rossanker::urkunde::{lese_urkunde, pruefen, urkunde_bauen};
use rossanker::Zweck;
use rosslib::ed25519::{self, SecretKey};

/// Die eingebrannte Tafel — identisch mit dem Kernel-Fixtur.
const DATEI: &[u8] = include_bytes!("../fixtures/starttafel.bin");

/// Der Verlags-Saame: dieselbe Ableitung wie `scripts/ed25519.py`.
fn saame_verlag() -> SecretKey {
    rosslib::sha::sha256(b"Ross Verlagsschluessel M13")
}

/// Der Veraltungs-Platzhalter-Saame (kein echtes Geheimnis, s. o.).
fn saame_verwaltung() -> SecretKey {
    rosslib::sha::sha256(b"Ross M21 Tafelverwaltung Platzhalter")
}

/// Der Anlagen-Platzhalter-Saame aus M14-3 (`rossjournal::akte`) — Signierer
/// der Akte, derselbe Bytesatz hier ohne Crate-Grenze nachgestellt. Seit
/// M21-2-D steht sein Public Key **auf der Tafel**; die Tafel verleiht die
/// Geltung, nicht mehr die Quelltext-Konstante.
fn saame_anlage() -> SecretKey {
    *b"ross-m14-beweisanlage-platzhalt0"
}

/// Der Verlagsanker aus M13 — fest genagelt, damit ein Neubau der Tafel
/// nie stillschweigend eine andere Wurzel einbrennt.
const VERLAG_ANKER: [u8; 32] = [
    0xc5, 0x2a, 0x7d, 0x6f, 0x85, 0x05, 0x65, 0xf8, 0xc8, 0x2e, 0x17, 0xa4, 0xb7, 0x6c, 0xd4, 0xcd,
    0x0f, 0x59, 0x99, 0x2f, 0xc2, 0x24, 0x5d, 0x6d, 0x00, 0x81, 0xc9, 0x7a, 0x04, 0x2c, 0x68, 0xec,
];

/// Der Anlagen-Anker — fest genagelt (M21-2-D): derselbe Grundsatz wie beim
/// Verlagsanker, kein Neubau der Tafel darf ihn stillschweigend ändern.
const ANLAGEN_ANKER: [u8; 32] = [
    0xc7, 0x5d, 0xe2, 0x89, 0x49, 0xa7, 0x89, 0xf8, 0x03, 0x44, 0x27, 0xa9, 0x74, 0x2b, 0xc2, 0xbb,
    0x2a, 0x20, 0xae, 0x46, 0xd4, 0xee, 0x1e, 0x74, 0xd5, 0x77, 0x20, 0x25, 0x57, 0x66, 0x76, 0x36,
];

#[test]
fn starttafel_ist_wohlgeformt_und_geltend() {
    let t = lese_tafel(DATEI).expect("Starttafel muss wohlgeformt sein");
    assert_eq!(t.seq(), 1, "die eingebrannte Tafel ist die Genesis");
    assert_eq!(t.quorum(), 1);
    assert_eq!(t.anzahl(), 3);
    // Genesis gegen die eingebrannte Vertrauensliste (Verwaltungsanker).
    let vertraut = [ed25519::public_key(&saame_verwaltung())];
    assert_eq!(genesis_pruefen(&t, &vertraut, 1, None), Ok(1));
}

#[test]
fn verlag_ist_der_update_anker() {
    let t = lese_tafel(DATEI).expect("format");
    let verlag = ed25519::public_key(&saame_verlag());
    assert_eq!(verlag, VERLAG_ANKER, "Wurzel-Tausch ohne Schlüssel-Wechsel");
    assert!(t.gaeltiger_anker(&verlag, Zweck::Update, None));
    // §17: derselbe Schlüssel gilt NICHT für andere Zwecke.
    assert!(!t.gaeltiger_anker(&verlag, Zweck::Tafel, None));
    assert!(!t.gaeltiger_anker(&verlag, Zweck::Pruefung, None));
}

#[test]
fn verwaltungsanker_gilt_nur_fuer_tafel() {
    let t = lese_tafel(DATEI).expect("format");
    let verw = ed25519::public_key(&saame_verwaltung());
    assert!(t.gaeltiger_anker(&verw, Zweck::Tafel, None));
    assert!(!t.gaeltiger_anker(&verw, Zweck::Update, None));
    assert_eq!(t.quorumgrundlage(None), 1);
}

/// M21-2-D: der Anlagen-Schluessel gilt **nur** für `akte` — und er gilt dort.
/// Gelten kommt aus der Tafel, nicht aus der Quelltext-Konstante; ein Wechsel
/// auf eine Tafel ohne diesen Eintrag entzieht dem Export die Befugnis
/// (dasselbe `gaeltiger_anker` prüft der Kernel beim Export).
#[test]
fn anlagen_anker_gilt_nur_fuer_akte() {
    let t = lese_tafel(DATEI).expect("format");
    let anlage = ed25519::public_key(&saame_anlage());
    assert_eq!(
        anlage, ANLAGEN_ANKER,
        "ein Neubau der Tafel darf den Anlagen-Anker nicht stillschweigend aendern"
    );
    assert!(t.gaeltiger_anker(&anlage, Zweck::Akte, None));
    // §17: derselbe Schluessel gilt NICHT für andere Zwecke.
    assert!(!t.gaeltiger_anker(&anlage, Zweck::Update, None));
    assert!(!t.gaeltiger_anker(&anlage, Zweck::Tafel, None));
    assert!(!t.gaeltiger_anker(&anlage, Zweck::Pruefung, None));
    assert!(!t.gaeltiger_anker(&anlage, Zweck::Modul, None));
}

#[test]
fn tausch_gegen_starttafel_braucht_verwaltungssignatur() {
    use rossanker::tafel::{eintrag_von, tafel_bauen, Eintragbau, BIS_OFFEN};

    let alt = lese_tafel(DATEI).expect("format");
    // Wechsel seq 2: alter update-Anker + neuer modul-Anker kommt hinzu.
    let neuer = eintrag_von(
        &saame(b"Ross M21 Fremdes Team Fixatur"),
        Zweck::Modul,
        false,
    );
    let eintraege: Vec<Eintragbau> = {
        let mut v = vec![
            eintrag_von(&saame_verlag(), Zweck::Update, false),
            eintrag_von(&saame_verwaltung(), Zweck::Tafel, true),
        ];
        v.push(neuer);
        v
    };
    // Ohne Unterschrift des Verwaltungsankers: kein Wechsel.
    let ohne = tafel_bauen(&eintraege, 2, 1, &[(&saame_verlag(), 0)]);
    let t_ohne = lese_tafel(&ohne).expect("format");
    assert_eq!(
        tausch_pruefen(&t_ohne, &alt, None),
        Err(rossanker::tafel::Tafelfehler::ZuWenigQuorum {
            gezahlt: 0,
            noetig: 1
        })
    );
    // Mit seiner Unterschrift: gilt, und der Neue steht wirksam drin.
    let mit = tafel_bauen(&eintraege, 2, 1, &[(&saame_verwaltung(), 1)]);
    let t_mit = lese_tafel(&mit).expect("format");
    assert_eq!(tausch_pruefen(&t_mit, &alt, None), Ok(1));
    let neu = ed25519::public_key(&saame(b"Ross M21 Fremdes Team Fixatur"));
    assert!(t_mit.gaeltiger_anker(&neu, Zweck::Modul, None));
    assert_eq!(t_mit.eintrag(2).expect("dritter").gaeltig_bis, BIS_OFFEN);
}

fn saame(text: &[u8]) -> SecretKey {
    rosslib::sha::sha256(text)
}

#[test]
fn urkunde_des_verwaltungsankers_zeigt_zweckbindung() {
    // Ein Beweis der Pforte (M15): wer auf der Tafel steht, entscheidet
    // nicht über alles — nur über seinen Zweck.
    let t = lese_tafel(DATEI).expect("format");
    let d = rosslib::sha::sha256(b"irgendein-paket");
    // Verwaltungsanker urkundet über ein update-Paket: Signatur echt,
    // Schlüssel auf der Tafel — aber Zweck `tafel`, nicht `pruefung`.
    let ub = urkunde_bauen(&saame_verwaltung(), &d, Zweck::Update, 1);
    let u = lese_urkunde(&ub).expect("urkunde");
    assert_eq!(
        pruefen(&u, &t, &d, Zweck::Update, None, None),
        Err(rossanker::urkunde::Urkundenfehler::ZweckFehlt)
    );
    // Vollkommen Fremder: Fremd, nicht „SignaturFalsch“.
    let fb = urkunde_bauen(&saame(b"Ross M21 Niemand Fixatur"), &d, Zweck::Update, 1);
    let f = lese_urkunde(&fb).expect("urkunde");
    assert_eq!(
        pruefen(&f, &t, &d, Zweck::Update, None, None),
        Err(rossanker::urkunde::Urkundenfehler::Fremd)
    );
}
