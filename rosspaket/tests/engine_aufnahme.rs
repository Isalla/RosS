//! M12-4-Abnahme (docs/29/30): Beweis, dass ein **Aufnehmender** (Sinnbild: die
//! externe RustEngine) seinen Dateibaum **nach Zweck** in sein Programm
//! aufnehmen kann — und jede Datei **verweigert**, die nicht der deklarierte
//! Einstieg ist.
//!
//! Bis V2 (docs/00 §13) kennt RosS **keine fremden Prozesse**: ein Programm ist
//! geprüfter Kode, den der Kernel nach Manifest-Prüfung und Konsent aufnimmt
//! (`rossspiele`-Modulkopf). Es gibt hier also keinen echten ELF-Prozess-Start,
//! den man abzweigen könnte. Was RosS liefert und was dieser Test beweist, ist
//! die **Entscheidungsgrundlage**, die jede Engine beim Aufnehmen braucht:
//!
//!   1. Der geprüfte Dateibaum liegt als **Katalog** beim Angebot
//!      (`rosspaket::angebot::aufnehmen` → `Angebot::katalog`).
//!   2. Eine Engine zählt ihre Dateien **nach Zweck** auf (Assets finden, ohne
//!      Pfade nach Endung zu raten — §17).
//!   3. **Ausführbar** ist genau die Datei mit Zweck `Einstieg`. Eine Datei, die
//!      wie eine Startdatei **aussieht** (Endung `.rex`), aber als `Bibliothek`
//!      deklariert ist, wird **nicht** gestartet.
//!
//! Die eigentliche Anbindung der Engine (die diesen Katalog über ihre eigene
//! Andockstelle liest) ist ein **Downstream-Handoff** wie docs/28 — dokumentiert
//! in docs/30, nicht hier gebaut. Dieser Test holt die RosS-Seite bis an die
//! Schwelle, an der eine Engine andockt.

use rosslib::Dateizweck;
use rossmod::container::{Digester, Entry, Package, SignatureVerifier, Signer};
use rossmod::katalog::DateiKatalog;
use rosspaket::angebot::aufnehmen;
use rosspaket::verlag::Verlegerliste;

// ------------------------------------------------------- Toy-Krypto (Nur Test)
// Dasselbe Platzhalter-Backend wie die Container-/Verwaltungs-Goldproben
// (docs/08): FNV-1a als Digest, Signatur == Digest, Verlag "verlag-1". Die
// Krypto-Stärke ist hier nicht der Gegenstand — wohl aber die Prüfung.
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
struct DigesterToy;
impl Digester for DigesterToy {
    fn digest(&self, data: &[u8]) -> [u8; 32] {
        fnv1a(data)
    }
}
struct SignerToy;
impl Signer for SignerToy {
    fn key_id(&self) -> Vec<u8> {
        b"verlag-1".to_vec()
    }
    fn sign(&self, digest: &[u8; 32]) -> Vec<u8> {
        digest.to_vec()
    }
}
struct PrueferToy;
impl SignatureVerifier for PrueferToy {
    fn verify(&self, key_id: &[u8], digest: &[u8; 32], sig: &[u8]) -> bool {
        key_id == b"verlag-1" && sig == digest
    }
}

fn verlag() -> Verlegerliste {
    let mut v = Verlegerliste::leer();
    v.aufnehmen(b"verlag-1", "Ross-Werkstatt").expect("Verlag");
    v
}

// ------------------------------------------------------------------- Fixture
// Ein `ross/2`-Paket, wie ein Gast-Spiel es mitbringt: ein Einstieg, drei
// echte Assets — und eine FALLE: `lib/physik.rex` endet wie eine Startdatei,
// ist aber als Bibliothek deklariert. Genau sie darf nie gestartet werden.
const MANIFEST: &str = concat!(
    "name = \"spiele.raider\"\n",
    "version = \"0.2.1\"\n",
    "class = \"optional\"\n",
    "abi = \"ross/2\"\n",
    "capabilities = [\"display\", \"audio\"]\n",
    "einstieg = \"spiel.rex\"\n",
    "\n[[datei]]\npfad = \"spiel.rex\"\nzweck = \"einstieg\"\n",
    "\n[[datei]]\npfad = \"lib/physik.rex\"\nzweck = \"bibliothek\"\n",
    "\n[[datei]]\npfad = \"daten/held.png\"\nzweck = \"ressource\"\n",
    "\n[[datei]]\npfad = \"daten/welt.json\"\nzweck = \"konfiguration\"\n",
    "\n[[datei]]\npfad = \"modell/stimme.gguf\"\nzweck = \"modell\"\n",
);
const DESKRIPTOR: &str = "target=\"spiele.raider\"\nversion=\"0.2.1\"\nnonce=7\n";

/// Baut das Fixture-Paket: Manifest-Eintrag + die fünf deklarierten Dateien.
fn fixture() -> Vec<u8> {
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
        entries.push(Entry {
            path: p.as_bytes().to_vec(),
            data: b"\x7fELF".to_vec(), // jeder Eintrag sieht wie ein ELF aus
        });
    }
    Package {
        manifest: DESKRIPTOR.as_bytes(),
        entries,
    }
    .pack(&DigesterToy, &SignerToy)
    .expect("packen")
}

/// So würde eine Engine andocken: Paket aufnehmen → Katalog abfragen. Sie
/// bekommt den Dateibaum **mit Bedeutung**, nicht als blinde Pfadliste.
fn aufnahme() -> DateiKatalog {
    aufnehmen(&fixture(), &PrueferToy, &DigesterToy, &verlag())
        .expect("deckendes ross/2 wird Angebot")
        .katalog
}

#[test]
fn engine_findet_assets_nach_zweck_ohne_pfad_zu_raten() {
    let k = aufnahme();
    // Die Engine weiß, was ein Bild, ein Modell, eine Vorgabe ist — ohne eine
    // einzige Endung anzusehen (§17).
    assert_eq!(
        k.dateien_mit_zweck(Dateizweck::Ressource),
        vec!["daten/held.png"]
    );
    assert_eq!(
        k.dateien_mit_zweck(Dateizweck::Modell),
        vec!["modell/stimme.gguf"]
    );
    assert_eq!(
        k.dateien_mit_zweck(Dateizweck::Konfiguration),
        vec!["daten/welt.json"]
    );
    assert_eq!(k.einstieg(), Some("spiel.rex"));
}

#[test]
fn nur_der_deklarierte_einstieg_wird_gestartet() {
    let k = aufnahme();
    // Die Engine will ihre Startdatei: genau eine Datei kommt dafuer in Frage.
    let startbar: Vec<&str> = k
        .alle()
        .filter(|(_, z)| *z == Dateizweck::Einstieg)
        .map(|(p, _)| p)
        .collect();
    assert_eq!(startbar, vec!["spiel.rex"], "genau ein Startkandidat");
    assert!(k.ist_ausfuehrbar("spiel.rex"));
}

#[test]
fn rex_endende_datei_ohne_einstieg_zweck_wird_verweigert() {
    // Der §17-Beweis: `lib/physik.rex` sieht aus wie eine Startdatei (Endung,
    // gar ein ELF-Kopf), ist aber als Bibliothek deklariert. Eine naive Engine
    // wuerde sie nach Endung starten — die kataloggesteuerte Engine nicht.
    let k = aufnahme();
    assert_eq!(k.was_ist("lib/physik.rex"), Some(Dateizweck::Bibliothek));
    assert!(
        !k.ist_ausfuehrbar("lib/physik.rex"),
        "eine Bibliothek ist nie ausführbar, egal welche Endung"
    );
    // Kein einziger Pfad außer dem Einstieg ist ausführbar.
    for (pfad, _) in k.alle() {
        assert_eq!(
            k.ist_ausfuehrbar(pfad),
            pfad == "spiel.rex",
            "Ausführbarkeit folgt dem Zweck, nie dem Namen"
        );
    }
}

#[test]
fn nichts_ausserhalb_der_deklaration_ist_erreichbar() {
    // Die Regel "registriert vs. nur auf Platte" (docs/29 §2.5): ein Pfad, den
    // das Paket nicht deklariert, hat keinen Zweck und ist nicht ausführbar —
    // gleichgueltig, wie echt er auf einer Scheibe waere.
    let k = aufnahme();
    assert_eq!(k.was_ist("scratch/eingabe.rex"), None);
    assert!(!k.ist_ausfuehrbar("scratch/eingabe.rex"));
    assert_eq!(k.was_ist("daten/"), None);
}

#[test]
fn manipulation_am_zweck_bricht_die_signatur() {
    // Der Datei-Zweck sitzt im Manifest, das Manifest liegt signiert im
    // Container. Ein Angreifer, der einen Zweck still aendert, bricht die
    // Signatur — die Aufnahme schlaegt fehl (fail-closed), ehe die
    // Verzeichnis-Pruefung ueberhaupt beginnt. Laengentreuer Byte-Flip, damit
    // nur die Signatur (nicht eine Groessen-aenderung) den Ausschlag gibt.
    let mut buf = fixture();
    let marker = b"zweck = \"modell\"".as_slice();
    let pos = buf
        .windows(marker.len())
        .position(|w| w == marker)
        .expect("Zweck-Zeile im Bild");
    // Das fuehrende 'm' des Zweckwerts zu 'x' drehen: gleicher Platz, anderer
    // Sinn. Die Signatur deckt genau dieses Byte mit ab.
    let m_stelle = pos + marker.iter().position(|&c| c == b'm').unwrap();
    assert_eq!(buf[m_stelle], b'm');
    buf[m_stelle] = b'x';
    assert!(
        aufnehmen(&buf, &PrueferToy, &DigesterToy, &verlag()).is_err(),
        "ein veraenderter Zweck muss an der Signatur scheitern"
    );
}
