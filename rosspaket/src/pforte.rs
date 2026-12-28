//! Der Pforten-Kern (M15-1, V3): nur Beglaubigtes startet — verkettet,
//! fail-closed, jede Absage benannt.
//!
//! Die Bausteine der Prüfung existierten seit M12/M13 und die Anker-Tafel
//! seit M21 — aber verteilt und nur als **Aufnahme** (`angebot::aufnehmen`).
//! Diese Modul verkettet sie zur **Entscheidung über einen Start** und macht
//! damit V3 real (docs/33): Signatur → Verleger-Allowliste → Zweck, in dieser
//! festen Reihenfolge, kein Weg an einer Stufe vorbei (§13-Tor Punkt 1).
//!
//! Die Allowliste **ist** die Anker-Tafel (docs/39: „M15s Allowliste ist
//! diese Tafel") — keine zweite Vertrauensquelle, kein eigener Listenrahmen.
//! Gegenüber der Aufnahme verschärft die Pforte genau einen Punkt, und das
//! ist ihr Kern: sie prüft **zweckgebunden**. Die Aufnahme lässt einen
//! Verlagsanker für Modul-Pakete durch (`update` und `modul` in einer
//! Liste); die Pforte verlangt für ein Depot den `update`-Anker und für ein
//! Modul den `modul`-Anker — ein Schlüssel der einen Zweck startet den
//! anderen **nicht** (§17: Zweck ≠ Recht, dasselbe Gesetz wie bei `akte`
//! in M21-2-D).
//!
//! Die Pforte entscheidet, sie **meldet nicht selbst**: sie ist reine
//! `no_std`-Logik ohne I/O. Jeder Absagegrund trägt den fertigen
//! Journal-Text ([`Abweisung::grund`]), den der Kernel in
//! `rossjournal::melde_fremde_quelle` einspeist (M14-2 hat die
//! V3-Schnittstelle vorbereitet; S-3: kein Durchlassen ohne Spur).
//!
//! Fristen gelten nur bei mitgegebener echter Zeit (`zeit`) — Ross hat
//! keine vertrauenswürdige Uhr (docs/39, offener Punkt 3); ohne Zeit ist
//! jede Fristurteil-Sprechung Scheinpräzision, die Pforte prüft dann
//! Sperre und Zweck, aber keine Frist.

use alloc::format;
use rossanker::tafel::{lese_tafel, Tafel};
use rossanker::Zweck;
use rossmod::container::Package;
use rossmod::krypto::{Ed25519Verifier, Sha256Digester};
use rossmod::update::{parse_descriptor, Target};

use crate::angebot::{aufnehmen, schluessel_ident, Angebot, AngebotFehler};
use crate::verlag::Verlegerliste;

/// Was die Pforte durchlässt: das geprüfte Angebot **und** der Zweck, in
/// dessen Namen die Freigabe erging. Der Kernel zeigt beides, das Journal
/// führt den Zweck — nach einer Freigabe steht kein Fehlweg an.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Freigabe {
    /// Das geprüfte Angebot (Name, Fassung, nonce, Herausgeber, Katalog).
    pub angebot: Angebot,
    /// Der Anchor-Zweck der Freigabe: `update` (Depot/Kernel) oder `modul`.
    pub zweck: Zweck,
}

/// Die benannte Absage — jede Stufe der Kette hat ihren Grund, und jeder
/// Grund trägt seinen Journal-Text (§13-Tor Punkt 1 und 2).
#[derive(Debug, PartialEq, Eq)]
pub enum Abweisung {
    /// Die Tafel ist unlesbar — **niemand** beglaubigt einen Start
    /// (fail-closed; ohne Wurzel ruht die Verwaltung, wie im Boot).
    TafelUnlesbar,
    /// Die Tafel trägt für diesen Zweck keinen einzigen gültigen Anker —
    /// die Pforte hat nichts, gegen das sie prüfen könnte (fail-closed).
    KeineAnker,
    /// Stufe 1: die Signatur besteht die reine Krypto-Prüfung nicht.
    SignatureFalsch,
    /// Stufe 2: echt signiert, aber der Schlüssel steht auf keiner Tafel —
    /// der V3-Kern („ein kryptografisch gültiges Paket eines Unbekannten
    /// wird abgelehnt").
    KeinVerlag,
    /// Der Schlüssel steht auf der Tafel — aber für einen **anderen**
    /// Zweck. Ein Verlagsanker startet kein Modul und umgekehrt
    /// (§17: Zweck ≠ Recht; die Verschärfung gegenüber der Aufnahme).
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
    /// unverändert an `melde_fremde_quelle` weiter. Bewusst statisch: was
    /// hier steht, gilt auf jeder Maschine gleich (keine Raterei, §17).
    pub fn grund(&self) -> &'static str {
        use rossmod::zweckpruefung::ZweckFehler as Z;
        match self {
            Abweisung::TafelUnlesbar => "keine gueltige Anker-Tafel — niemand beglaubigt den Start",
            Abweisung::KeineAnker => "kein gueltiger Anker fuer diesen Zweck auf der Tafel",
            Abweisung::SignatureFalsch => "Signatur geprueft und verworfen",
            Abweisung::KeinVerlag => "Schluessel nicht auf der Tafel",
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
}

/// Die Pforten-Entscheidung über ein Paket, gegen die **aktive** Tafel.
///
/// Feste Reihenfolge (docs/33 §13-Tor Punkt 1):
/// 1. **Signatur** — reine Ed25519-Krypto, ohne jede Liste: Stimmen die
///    Bytes? Ein Bruch hier ist `SignatureFalsch`, nie ein Vertrauensurteil.
/// 2. **Verleger-Allowliste** — die Anker-Tafel, und zwar **zweckgebunden**:
///    Ziel `kernel` ⇒ Zweck `update`, Ziel Modul ⇒ Zweck `modul`. Die
///    gültigen Anker genau dieses Zwecks bilden die Verlegerliste; der
///    Schlüssel muss echt signiert **und** auf dieser Liste stehen.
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

    // Zielart bestimmen — ohne sie ist der Tafel-Zweck nicht bekannt. Der
    // Schlüssel wird schon hier abgelesen, damit jede spätere Absage ihn
    // benennen kann (erklaere_schluessel).
    let inhalt = Package::inspect(paket).map_err(|_| Abweisung::Struktur)?;
    let schluessel = schluessel_ident(&inhalt.sig_block).ok_or(Abweisung::Struktur)?;
    let text = core::str::from_utf8(&inhalt.manifest).map_err(|_| Abweisung::Struktur)?;
    let m = parse_descriptor(text).map_err(|_| Abweisung::Deskriptor)?;
    let zweck = match m.target {
        Target::Kernel => Zweck::Update,
        Target::Module(_) => Zweck::Modul,
    };

    // Stufe 2 — die Allowliste ist die Tafel, für genau diesen Zweck.
    let verleger = verleger_aus_tafel(&tafel, zweck, zeit);
    if verleger.anzahl() == 0 {
        return Err(Abweisung::KeineAnker);
    }

    // Stufe 3 — die volle Aufnahme-Kette (Struktur → Deskriptor → Manifest
    // → Zweckprüfung). Die Signaturstufe wiederholt dabei exakt dieselbe
    // Prüfung wie oben; die Verlegerliste stammt aus der Tafel.
    aufnehmen(paket, &Ed25519Verifier, &Sha256Digester, &verleger)
        .map(|angebot| Freigabe { angebot, zweck })
        .map_err(|f| erklaere(f, &tafel, &schluessel, zweck, zeit))
}

/// Die gültigen Anker eines Zwecks als Verlegerliste. Namen: `tafel-i` —
/// der Herausgeber kommt aus der Struktur, nie aus einem Paketfeld (§17);
/// die eigentliche Anzeige liefert das Angebot.
fn verleger_aus_tafel(tafel: &Tafel, zweck: Zweck, zeit: Option<u64>) -> Verlegerliste {
    let mut v = Verlegerliste::leer();
    for (i, e) in tafel.eintraege().enumerate() {
        if e.zweck == zweck && e.ist_gueltig(zeit) {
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
/// (fehlt er? fremder Zweck? gesperrt? verstrichen?).
fn erklaere(
    fehler: AngebotFehler,
    tafel: &Tafel,
    schluessel: &[u8],
    zweck: Zweck,
    zeit: Option<u64>,
) -> Abweisung {
    use crate::angebot::AngebotFehler as F;
    match fehler {
        // kann nach Stufe 1 nicht mehr eintreten — falls doch: benennen.
        F::Signatur => Abweisung::SignatureFalsch,
        F::Struktur => Abweisung::Struktur,
        F::Deskriptor(_) => Abweisung::Deskriptor,
        F::KeinVerlag => erklaere_schluessel(tafel, schluessel, zweck, zeit),
        F::ManifestFehlt => Abweisung::ManifestFehlt,
        F::ManifestMuell(_) => Abweisung::ManifestMuell,
        F::NameZwist { .. } => Abweisung::NameZwist,
        F::KernelZusatz => Abweisung::KernelZusatz,
        F::Zweck(e) => Abweisung::Zweck(e),
    }
}

/// Der Schlüssel ist durchgefallen — woran genau? (Reihenfolge: erst
/// Anwesenheit, dann Zweck, dann Sperre/Frist — damit der Fund die
/// richtige Stufe nennt.)
fn erklaere_schluessel(
    tafel: &Tafel,
    schluessel: &[u8],
    zweck: Zweck,
    zeit: Option<u64>,
) -> Abweisung {
    let Ok(k): Result<&[u8; 32], _> = schluessel.try_into() else {
        return Abweisung::KeinVerlag; // Schlüsselkennung fremdartig — nie beglaubigt
    };
    match tafel.findet(k) {
        None => Abweisung::KeinVerlag,
        Some(e) if e.zweck != zweck => Abweisung::ZweckFremd,
        Some(e) if e.gesperrt => Abweisung::AnkerGesperrt,
        Some(e) if !e.ist_gueltig(zeit) => Abweisung::AnkerAusgelaufen,
        // eben noch gültig gelistet und trotzdem abgewiesen — defensiv:
        // freigegeben wird hier nichts (fail-closed, ohne Grund-Raterei).
        Some(_) => Abweisung::KeinVerlag,
    }
}
