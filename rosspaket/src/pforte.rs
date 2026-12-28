//! Der Pforten-Kern (M15, V3): nur Beglaubigtes startet — verkettet,
//! fail-closed, jede Absage benannt.
//!
//! Die Bausteine der Prüfung existierten seit M12/M13 und die Anker-Tafel
//! seit M21 — aber verteilt und nur als **Aufnahme** (`angebot::aufnehmen`).
//! Dieses Modul verkettet sie zur **Entscheidung über einen Start** und macht
//! damit V3 real (docs/33): Signatur → Verleger-Allowliste → Zweck, in dieser
//! festen Reihenfolge, kein Weg an einer Stufe vorbei (§13-Tor Punkt 1).
//!
//! Die Allowliste **ist** die Anker-Tafel (docs/39: „M15s Allowliste ist
//! diese Tafel") — keine zweite Vertrauensquelle, kein eigener Listenrahmen.
//!
//! # Zweckbindung mit Unterordnung (§17, docs/39)
//!
//! Die Pforte prüft **zweckgebunden**, und das ist ihr Kern gegenüber der
//! bloßen Aufnahme. Zielrichtung der Bindung (M21-2-B vorgezeichnet, hier
//! zur Regel geworden):
//!
//! - Ein **Depot** (Ziel `kernel`, schreibt den A/B-Slot) verlangt den
//!   gültigen `update`-Anker. Ein `modul`-Anker bürgt dafür **nie** — wer
//!   Module liefern darf, darf nicht das System überschreiben.
//! - Ein **Modul** (Ziel `modul`) lässt den `modul`-Anker **und** den
//!   `update`-Anker zu. Das ist keine Dehnung von §17, sondern
//!   **Unterordnung**: ein `update`-Anker darf bereits das ganze System
//!   überschreiben; die Auslieferung eines Moduls ist keine *neue* Erlaubnis,
//!   die aus einem Zweck herausgelesen würde. Würde man sie verlangen, müsste
//!   jeder Modulverlag zusätzlich einen System-Anker besitzen.
//!
//! Welcher Anker tatsächlich gebürgt hat, steht sichtbar in
//! [`Freigabe::buerge`] — die Unterordnung bleibt eine entschiedene, keine
//! verwischte Sache. (§17 verbietet, aus einem Zweck ein Recht zu *machen*,
//! das er nicht trägt; die Stufenfolge `update` über `modul` trägt beides.)
//!
//! Die Pforte entscheidet, sie **meldet nicht selbst**: sie ist reine
//! `no_std`-Logik ohne I/O. Jeder Absagegrund trägt den fertigen
//! Journal-Text ([`Abweisung::grund`]), den der Kernel in
//! `rossjournal::melde_fremde_quelle` einspeist (M14-2 hat die
//! V3-Schnittstelle vorbereitet; S-3: kein Durchlassen ohne Spur). Welche
//! Absagen Vertrauenssachen sind und welche ein Strukturfehler, entscheidet
//! [`Abweisung::ist_vertrauenssache`] — ein kaputtes Manifest ist kein
//! Vertrauensbruch, und umgekehrt.
//!
//! Fristen gelten nur bei mitgegebener echter Zeit (`zeit`) — Ross hat
//! keine vertrauenswürdige Uhr (docs/39, offener Punkt 3); ohne Zeit ist
//! jede Fristurteilsprechung Scheinpräzision, die Pforte prüft dann
//! Sperre und Zweck, aber keine Frist.

use alloc::format;
use rossanker::tafel::{lese_tafel, Tafel};
use rossanker::Zweck;
use rossmod::container::Package;
use rossmod::krypto::{Ed25519Verifier, Sha256Digester};
use rossmod::update::{parse_descriptor, Target};

use crate::angebot::{aufnehmen, schluessel_ident, Angebot, AngebotFehler};
use crate::verlag::Verlegerliste;

/// Bürgt ein Anker dieses Zwecks für eine Startpflicht? (Einmal ausgesprochen,
/// damit Kernel, Tests und Aufnahme dieselbe Stufenfolge benutzen.)
///
/// `update` bürgt für beides (Unterordnung), `modul` nur für das Modul. Jeder
/// andere Zweck (`tafel`, `akte`, `pruefung`) bürgt für keinen Start — ein
/// Tafel-Inhaber liefert keine Pakete, ein Prüfer schreibt kein Depot.
pub fn buergt(pflicht: Zweck, anker: Zweck) -> bool {
    matches!(
        (pflicht, anker),
        (Zweck::Update, Zweck::Update)
            | (Zweck::Modul, Zweck::Update)
            | (Zweck::Modul, Zweck::Modul)
    )
}

/// Was die Pforte durchlässt: das geprüfte Angebot, die Pflicht des Ziels
/// und den Ankerzweck, der gebürgt hat. Der Kernel zeigt das, das Journal
/// führt es — nach einer Freigabe steht kein Fehlweg an.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Freigabe {
    /// Das geprüfte Angebot (Name, Fassung, nonce, Herausgeber, Katalog).
    pub angebot: Angebot,
    /// Die Zielart-Pflicht: `update` (Depot/Kernel) oder `modul` (Modul).
    pub pflicht: Zweck,
    /// Der Ankerzweck, der tatsächlich gebürgt hat — bei Unterordnung ein
    /// `update` für ein Modul, sonst identisch mit [`Self::pflicht`].
    pub buerge: Zweck,
}

/// Die benannte Absage — jede Stufe der Kette hat ihren Grund, und jeder
/// Grund trägt seinen Journal-Text (§13-Tor Punkt 1 und 2).
#[derive(Debug, PartialEq, Eq)]
pub enum Abweisung {
    /// Die Tafel ist unlesbar — **niemand** beglaubigt einen Start
    /// (fail-closed; ohne Wurzel ruht die Verwaltung, wie im Boot).
    TafelUnlesbar,
    /// Die Tafel trägt für diese Pflicht keinen einzigen gültigen Anker —
    /// die Pforte hat nichts, gegen das sie prüfen könnte (fail-closed).
    KeineAnker,
    /// Stufe 1: die Signatur besteht die reine Krypto-Prüfung nicht.
    SignatureFalsch,
    /// Stufe 2: echt signiert, aber der Schlüssel steht auf keiner Tafel —
    /// der V3-Kern („ein kryptografisch gültiges Paket eines Unbekannten
    /// wird abgelehnt").
    KeinVerlag,
    /// Der Schlüssel steht auf der Tafel — aber sein Zweck bürgt nicht für
    /// diese Pflicht (§17: Zweck ≠ Recht). Der scharfe Fall: ein
    /// `modul`-Anker, der das Depot schreiben will.
    ZweckFremd,
    /// Der Anker ist widerrufen (Sperrliste über die Tafel, docs/39):
    /// frühere Freigaben gelten für **neue** Starts nicht mehr.
    AnkerGesperrt,
    /// Der Anker ist verstrichen — nur bei mitgegebener echter Zeit prüfbar.
    AnkerAusgelaufen,
    /// Der Container ist strukturell unlesbar (nach echter Signatur).
    Struktur,
    /// Der Deskriptor ist unlesbar.
    Deskriptor,
    /// Modulpaket ohne Manifest-Eintrag.
    ManifestFehlt,
    /// Der Manifest-Eintrag ist unlesbar.
    ManifestMuell,
    /// Deskriptor und Manifest nennen verschiedene Namen — zwei Münder.
    NameZwist,
    /// Kernel-Paket mit Manifest-Eintrag — das Ziel hat keine Klasse.
    KernelZusatz,
    /// Stufe 3: die Zweckprüfung (M12-2) lehnt ab — kein/mehrdeutiger
    /// Einstieg, Geisterpfad, blinde Datei.
    Zweck(rossmod::zweckpruefung::ZweckFehler),
}

impl Abweisung {
    /// Der fertige Kurztext für das Journal (S-3) — der Kernel gibt ihn
    /// unverändert an seinen Meldeweg weiter. Bewusst statisch: was hier
    /// steht, gilt auf jeder Maschine gleich (keine Raterei, §17).
    pub fn grund(&self) -> &'static str {
        use rossmod::zweckpruefung::ZweckFehler as Z;
        match self {
            Abweisung::TafelUnlesbar => "keine gueltige Anker-Tafel — niemand beglaubigt den Start",
            Abweisung::KeineAnker => "kein gueltiger Anker fuer diese Pflicht auf der Tafel",
            Abweisung::SignatureFalsch => "Signatur geprueft und verworfen",
            Abweisung::KeinVerlag => "Signaturschluessel nicht auf der Tafel",
            Abweisung::ZweckFremd => "Schluessel gilt auf der Tafel nur fuer einen anderen Zweck",
            Abweisung::AnkerGesperrt => "Anker widerrufen",
            Abweisung::AnkerAusgelaufen => "Anker abgelaufen",
            Abweisung::Struktur => "Container unlesbar",
            Abweisung::Deskriptor => "Deskriptor unlesbar",
            Abweisung::ManifestFehlt => "Manifest-Eintrag fehlt",
            Abweisung::ManifestMuell => "Manifest unlesbar",
            Abweisung::NameZwist => "Deskriptor und Manifest nennen verschiedene Namen",
            Abweisung::KernelZusatz => "Kernel-Paket mit Manifest-Eintrag",
            Abweisung::Zweck(Z::KeinEinstieg) => "kein Einstieg deklariert",
            Abweisung::Zweck(Z::MehrdeutigerEinstieg) => "mehrdeutiger Einstieg",
            Abweisung::Zweck(Z::EinstiegZwist { .. }) => "Einstieg im Zwist mit dem Verzeichnis",
            Abweisung::Zweck(Z::EinstiegFehlt(..)) => "Einstiegsdatei fehlt im Container",
            Abweisung::Zweck(Z::DateiFehlt(..)) => "deklarierte Datei fehlt im Container",
            Abweisung::Zweck(Z::ZweckFehlt(..)) => "Dateizweck unbekannt",
        }
    }

    /// Vertrauenssache oder Missgeschick? (docs/33: V3 meldet den Fund
    /// „Startversuch aus fremder Quelle" — nicht jedes unlesbare Manifest.)
    /// Die Vertrauenssachen sind die Stufen 1 und 2 samt Tafel-Voraussetzung;
    /// Struktur-, Deskriptor-, Manifest- und Zweckfehler bleiben die
    /// Absagen der bisherigen Art (V1-Kanal).
    pub fn ist_vertrauenssache(&self) -> bool {
        matches!(
            self,
            Abweisung::TafelUnlesbar
                | Abweisung::KeineAnker
                | Abweisung::SignatureFalsch
                | Abweisung::KeinVerlag
                | Abweisung::ZweckFremd
                | Abweisung::AnkerGesperrt
                | Abweisung::AnkerAusgelaufen
        )
    }
}

/// Die Pforten-Entscheidung über ein Paket, gegen die **aktive** Tafel.
///
/// Feste Reihenfolge (docs/33 §13-Tor Punkt 1):
/// 1. **Signatur** — reine Ed25519-Krypto, ohne jede Liste: Stimmen die
///    Bytes? Ein Bruch hier ist `SignatureFalsch`, nie ein Vertrauensurteil.
/// 2. **Verleger-Allowliste** — die Anker-Tafel, und zwar **zweckgebunden**
///    nach [`buergt`]: Ziel `kernel` ⇒ nur der `update`-Anker, Ziel Modul ⇒
///    `modul` **oder** `update` (Unterordnung). Die gültigen Anker dieser
///    Pflicht bilden die Verlegerliste; der Schlüssel muss echt signiert
///    **und** auf dieser Liste stehen.
/// 3. **Zweck** — die M12-2-Kette (Deskriptor, Manifest, Einstieg,
///    Deckung) entscheidet erst jetzt über Struktur und Einstieg.
///
/// Vor der Stufe 1 steht nur die Tafel-Voraussetzung: unlesbare Tafel ⇒
/// niemand beglaubigt irgendetwas (fail-closed, dasselbe Gesetz wie
/// `wurzel_verloren` im Boot).
pub fn erlaube(paket: &[u8], tafel_bytes: &[u8], zeit: Option<u64>) -> Result<Freigabe, Abweisung> {
    // Voraussetzung — ohne lesbare Tafel steht keine Pforte.
    let tafel = lese_tafel(tafel_bytes).map_err(|_| Abweisung::TafelUnlesbar)?;

    // Stufe 1 — rein kryptografisch (kein BeglaubigterVerifizierer: die
    // Beglaubigung ist Stufe 2 und soll ihren eigenen Grund nennen können).
    Package::verify_signature(paket, &Ed25519Verifier, &Sha256Digester)
        .map_err(|_| Abweisung::SignatureFalsch)?;

    // Pflicht bestimmen — ohne Zielart ist nicht bekannt, welcher Ankerzweck
    // bürgen muss. Der Schlüssel wird schon hier abgelesen, damit jede
    // spätere Absage ihn genau benennen kann (erklaere_schluessel).
    let inhalt = Package::inspect(paket).map_err(|_| Abweisung::Struktur)?;
    let schluessel = schluessel_ident(&inhalt.sig_block).ok_or(Abweisung::Struktur)?;
    let text = core::str::from_utf8(&inhalt.manifest).map_err(|_| Abweisung::Struktur)?;
    let m = parse_descriptor(text).map_err(|_| Abweisung::Deskriptor)?;
    let pflicht = match m.target {
        Target::Kernel => Zweck::Update,
        Target::Module(_) => Zweck::Modul,
    };

    // Stufe 2 — die Allowliste ist die Tafel, für genau diese Pflicht.
    let verleger = verleger_aus_tafel(&tafel, pflicht, zeit);
    if verleger.anzahl() == 0 {
        // Eine leere Liste ist nie „durchlassen". Der wahre Grund kann aber
        // schon am eigenen Schlüssel liegen: ein widerrufener oder
        // verstrichener Anker dieser Pflicht ist eine **Sperre**, keine Lücke
        // (S-3: den Grund nennen, nicht den nächstliegenden raten).
        let grund = erklaere_schluessel(&tafel, &schluessel, pflicht, zeit);
        return Err(match grund {
            Abweisung::KeinVerlag => Abweisung::KeineAnker,
            anders => anders,
        });
    }

    // Stufe 3 — die volle Aufnahme-Kette (Struktur → Deskriptor → Manifest
    // → Zweckprüfung). Die Signaturstufe wiederholt dabei exakt dieselbe
    // Prüfung wie oben; die Verlegerliste stammt aus der Tafel.
    let angebot = aufnehmen(paket, &Ed25519Verifier, &Sha256Digester, &verleger)
        .map_err(|f| erklaere(f, &tafel, &schluessel, pflicht, zeit))?;

    // Wer hat gebürgt? Der Tafel-Eintrag dieses Schlüssels (die Pforte hat
    // gerade entschieden, dass er für diese Pflicht gilt — sonst stünde hier
    // eine Absage). Fehlt er wider Erwarten, bürgt die Pflicht selbst.
    let buerge = <&[u8; 32]>::try_from(&schluessel[..])
        .ok()
        .and_then(|k| tafel.findet(k))
        .map(|e| e.zweck)
        .unwrap_or(pflicht);
    Ok(Freigabe {
        angebot,
        pflicht,
        buerge,
    })
}

/// Die gültigen Anker, die für eine Pflicht bürgen, als Verlegerliste
/// (Unterordnung eingeschlossen). Namen: `tafel-i` — der Herausgeber kommt
/// aus der Struktur, nie aus einem Paketfeld (§17); die eigentliche Anzeige
/// liefert das Angebot.
pub fn verleger_aus_tafel(tafel: &Tafel, pflicht: Zweck, zeit: Option<u64>) -> Verlegerliste {
    let mut v = Verlegerliste::leer();
    for (i, e) in tafel.eintraege().enumerate() {
        if buergt(pflicht, e.zweck) && e.ist_gueltig(zeit) {
            // 32-Byte-Schlüssel passen immer in die Liste; Duplikate
            // weist schon der Tafel-Parser aus. Ein Fehler wäre eine
            // Liste ohne diesen Anker — fail-closed, kein Raten.
            let _ = v.aufnehmen(e.schluessel, &format!("tafel-{i}"));
        }
    }
    v
}

/// Jeden Aufnahme-Fehler in einen Pforten-Grund übersetzen — und wo der
/// Schlüssel im Spiel ist, **genau benennen**, woran es scheiterte
/// (fehlt er? bürgt sein Zweck nicht? gesperrt? verstrichen?).
fn erklaere(
    fehler: AngebotFehler,
    tafel: &Tafel,
    schluessel: &[u8],
    pflicht: Zweck,
    zeit: Option<u64>,
) -> Abweisung {
    use crate::angebot::AngebotFehler as F;
    match fehler {
        // kann nach Stufe 1 nicht mehr eintreten — falls doch: benennen.
        F::Signatur => Abweisung::SignatureFalsch,
        F::Struktur => Abweisung::Struktur,
        F::Deskriptor(_) => Abweisung::Deskriptor,
        F::KeinVerlag => erklaere_schluessel(tafel, schluessel, pflicht, zeit),
        F::ManifestFehlt => Abweisung::ManifestFehlt,
        F::ManifestMuell(_) => Abweisung::ManifestMuell,
        F::NameZwist { .. } => Abweisung::NameZwist,
        F::KernelZusatz => Abweisung::KernelZusatz,
        F::Zweck(e) => Abweisung::Zweck(e),
    }
}

/// Der Schlüssel ist durchgefallen — woran genau? (Reihenfolge: erst
/// Anwesenheit, dann Bürgschaft, dann Sperre/Frist — damit der Fund die
/// richtige Stufe nennt.)
fn erklaere_schluessel(
    tafel: &Tafel,
    schluessel: &[u8],
    pflicht: Zweck,
    zeit: Option<u64>,
) -> Abweisung {
    let Ok(k): Result<&[u8; 32], _> = schluessel.try_into() else {
        return Abweisung::KeinVerlag; // Schlüsselkennung fremdartig — nie beglaubigt
    };
    match tafel.findet(k) {
        None => Abweisung::KeinVerlag,
        Some(e) if !buergt(pflicht, e.zweck) => Abweisung::ZweckFremd,
        Some(e) if e.gesperrt => Abweisung::AnkerGesperrt,
        Some(e) if !e.ist_gueltig(zeit) => Abweisung::AnkerAusgelaufen,
        // eben noch gültig gelistet und trotzdem abgewiesen — defensiv:
        // freigegeben wird hier nichts (fail-closed, ohne Grund-Raterei).
        Some(_) => Abweisung::KeinVerlag,
    }
}
