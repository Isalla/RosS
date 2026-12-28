//! Signierte Akte (M14-3, S-8) — manipulationssicherer Behörden-Export.
//!
//! [`exportiere`] schnürt das aktuelle Journal-Fenster zu einer **in sich
//! geschlossenen Akte**: den verketteten Ring, seinen bescheinigten Kopf
//! (`seq` + `fort`) und eine **Ed25519-Signatur** über genau diese Bytes — über
//! dieselbe M13-Wurzel ([`rosslib::ed25519`]), die schon Ross' Update-Depots
//! trägt. Kein Fremd-Crate, kein `unsafe`, keine zweite Krypto-Party: Ross
//! erfindet nichts Neues, er verwendet die eine Wurzel, die er schon härtet.
//!
//! # Reinheit (S-5)
//!
//! [`exportiere`] ist eine **reine Funktion**: sie schreibt und verschickt
//! nichts. Sie liefert Bytes. Ob und wohin diese Bytes gelangen
//! (Wechseldatenträger, Cloud-Ordner), entscheidet allein ein ausdrücklicher
//! Nutzerbefehl — dieser Modulteil hat bewusst **keinen** I/O-Pfad und kennt kein
//! Medium. Damit bleibt das Journal lokal; Behörden-Übergabe ist Datei-Export,
//! nie ein heimlicher Versand (docs/32 Leitplanke S-5/V5).
//!
//! # Prüfreihenfolge (fail-closed)
//!
//! [`pruefe`] prüft gegen eine Liste vertrauter Anker-Schlüssel und antwortet in
//! einer bewusst gewählten Reihenfolge, damit jede Ablehnung die **richtige**
//! Ursache nennt:
//!
//! 1. **Format** — fremde Magie, falsche Fassung, abgeschnitten: keine Akte.
//! 2. **Kette** — ein manipulierter Eintrag wird an seiner **Folge-Nummer**
//!    benannt ([`Aktenfehler::Verkettung`]), statt — wie beim Scheiben-Lader —
//!    stumm abgeschnitten zu werden.
//! 3. **Signatur** — echte Ed25519 über Marker, bescheinigten Kopf, Schlüssel
//!    und Ring; passt sie nicht, [`Aktenfehler::SignaturFalsch`] (z. B. ein
//!    gefälschter Kopf bei unverändertem Ring).
//! 4. **Anker** — nur ein Signierer aus der vertrauten Liste gilt; eine sonst
//!    völlig heile Akte einer **fremden** Stelle ist
//!    [`Aktenfehler::FremderAnker`] (genau das S-8-„diese Akte stammt nicht von
//!    unserer Stelle").
//! 5. **Kopf** — der bescheinigte Kopf muss zum Ring passen
//!    ([`Aktenfehler::KopfPasstNicht`]).

use alloc::vec::Vec;
use rosslib::ed25519::{self, PublicKey, SecretKey, Signature};

use crate::{Bruch, Bruchgrund, Journal, Kopf, Pruefung, Satz, DIGEST, SATZ_GROESSE};

/// Magie einer Ross-Akte („Ross-Journal-Akte").
const MAGIE: &[u8; 4] = b"ROJA";
/// Fassung des Aktenformats.
const FASSUNG: u8 = 1;
/// Domain-Marker im Signaturvorlauf: bindet die Signatur an **diesen** Zweck.
/// Eine Signatur, die für etwas anderes gilt, gilt hier nicht (§17: kein
/// Deuten aus der Nähe, kein Wiederverwenden einer fremden Unterschrift).
const MARKER: &[u8] = b"ROSS-JOURNAL-AKTE-V1\0";

// Feste Kopf-Abstände (little-endian, wie [`crate::ablage`]).
const OFF_FASSUNG: usize = 4;
const OFF_SEQ: usize = 5; // seq: u64
const OFF_FORT: usize = 13; // fort: [u8; 32]
const OFF_PUBKEY: usize = 45; // pubkey: [u8; 32]
const OFF_LAENGE: usize = 77; // payload_len: u32
/// Bytes des festen Aktenkopfs vor Ring und Signatur (4+1+8+32+32+4).
const KOEPF_LEN: usize = 81;
/// Ed25519-Signatur ist immer 64 Bytes.
const SIGNATUR_LEN: usize = 64;

/// M14-3-B: **Anlagen-Schluessel** des Geräte-Beweises — ein Platzhalter, keine
/// Verwahrung. Der Ross-Kernel signiert die Akte zur Laufzeit mit diesem
/// Saamen; seit **M21-2-D** entscheidet aber die **aktive Anker-Tafel** über
/// seine Geltung: der Kernel fertigt die Akte nur aus, wenn der zugehörige
/// Public Key als gültiger `akte`-Anker auf der Tafel steht
/// (`rossanker::tafel::Tafel::gaeltiger_anker`), und der Host-Verifizierer
/// (`pruefakte --tafel`) prüft gegen dieselbe Liste. Die Konstante ist damit
/// nur noch der **Schlüssel-Speicher** des Platzhalters — wer sie enthält,
/// signiert; wer gilt, bestimmt die Tafel (wechselbar, sperrbar wie jedes
/// andere Vertrauen). Die Verwahrung echter Geräte-Schluessel — wo der Saame
/// lebt, wer Anker ausgibt und widerruft — bleibt offener Punkt in docs/32
/// und darf nicht mit diesem Platzhalter als erledigt ausgegeben werden
/// (§17: Mechanismus ≠ Betrieb).
pub const BEWEIS_GEHEIM_ANLAGE: SecretKey = *b"ross-m14-beweisanlage-platzhalt0";

/// Der Saame ist per NVMe-/Ed25519-Definition genau 32 Bytes — zur Compilezeit.
const _: () = assert!(BEWEIS_GEHEIM_ANLAGE.len() == 32);

/// Warum eine Akte nicht gilt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aktenfehler {
    /// Bytes sind keine wohlgeformte Akte (fremde Magie/Fassung, Kürzung).
    Format,
    /// Die innere Kette reißt — mit der **Folge-Nummer der Bruchstelle**.
    Verkettung(Bruch),
    /// Die Ed25519-Signatur passt nicht zu Marker, Kopf, Schlüssel und Ring.
    SignaturFalsch,
    /// Der Signierer steht nicht auf der vertrauten Ankerliste (fremde Stelle).
    FremderAnker,
    /// Der bescheinigte Kopf passt nicht zum mitgelieferten Ring.
    KopfPasstNicht,
}

/// Das Ergebnis einer als echt befundenen Akte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Aktenkopf {
    /// Der bestätigte Kopf der Kette (bei leerer Akte der leere Sentinel).
    pub kopf: Kopf,
    /// Zahl der Sätze im Aktenring.
    pub eintraege: usize,
    /// Der Signierer (Public Key) der Akte.
    pub signer: PublicKey,
}

/// Die von der Signatur umfasste Nachricht: Marker, bescheinigter Kopf,
/// Schlüssel und Ring — in dieser festen Reihenfolge.
fn nachricht(seq: u64, fort: &[u8; DIGEST], pubkey: &PublicKey, payload: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(MARKER.len() + 8 + DIGEST + pubkey.len() + payload.len());
    m.extend_from_slice(MARKER);
    m.extend_from_slice(&seq.to_le_bytes());
    m.extend_from_slice(fort);
    m.extend_from_slice(pubkey);
    m.extend_from_slice(payload);
    m
}

/// Erzeugt eine signierte Akte aus dem Journal.
///
/// **Reine Funktion** — schreibt und verschickt nichts (S-5): sie liefert die
/// Akten-Bytes; wohin der Nutzer sie legt und dass es geschieht, entscheidet ein
/// ausdrücklicher Befehl außerhalb dieses Moduls. Die Signatur deckt Marker,
/// Kopf (`seq`, `fort`), Signierer-Schlüssel und den vollständigen Ring ab,
/// damit jede spätere Änderung an Inhalt **oder** Bescheinigung auffällt.
pub fn exportiere(j: &Journal, secret: &SecretKey) -> Vec<u8> {
    let payload = j.serialisieren();
    // Bescheinigter Kopf: echter Kopf, oder bei leerem Journal die leere Norm.
    let (seq, fort) = match j.kopf() {
        Some(k) => (k.seq, k.fort),
        None => (0, [0u8; DIGEST]),
    };
    let pubkey = ed25519::public_key(secret);
    let sig = ed25519::sign(secret, &nachricht(seq, &fort, &pubkey, &payload));

    let laenge = payload.len() as u32;
    let mut out = Vec::with_capacity(KOEPF_LEN + payload.len() + SIGNATUR_LEN);
    out.extend_from_slice(MAGIE);
    out.push(FASSUNG);
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&fort);
    out.extend_from_slice(&pubkey);
    out.extend_from_slice(&laenge.to_le_bytes());
    out.extend_from_slice(&payload);
    out.extend_from_slice(&sig);
    out
}

/// Der zu [`BEWEIS_GEHEIM_ANLAGE`] gehörende Anker — aus dem Saamen **geleitet**,
/// nie als zweiter konstanter Behauptungs-Bytes eingebrannt: Kernel und
/// Verifizierer teilen sich damit genau eine Wahrheit über den Anlagen-Signierer.
/// Seit M21-2-D ist das die **Schlüssel-Ableitung**, nicht die Geltungs-Quelle:
/// ob dieser Anker gilt, steht auf der Tafel (Kernel-Export-Gate,
/// `pruefakte --tafel`).
pub fn anker_der_anlage() -> PublicKey {
    ed25519::public_key(&BEWEIS_GEHEIM_ANLAGE)
}

/// Die Gesamtgröße einer Akte aus ihrem (vielleicht erst gelesenen) Anfang —
/// das Medium-Lesezeug greift so genau die Akten-Bytes aus dem auf Sektorgröße
/// gepolsterten Schreibbereich (der Kernel-Rücklesepfad polstert auf, M14-3).
/// `None` bei fremder Magie, unbekannter Fassung oder abgeschnittenem Kopf.
pub fn akte_laenge(kopf_bytes: &[u8]) -> Option<usize> {
    if kopf_bytes.len() < KOEPF_LEN
        || &kopf_bytes[..4] != MAGIE
        || kopf_bytes[OFF_FASSUNG] != FASSUNG
    {
        return None;
    }
    let payload =
        u32::from_le_bytes(kopf_bytes[OFF_LAENGE..OFF_LAENGE + 4].try_into().ok()?) as usize;
    KOEPF_LEN.checked_add(payload)?.checked_add(SIGNATUR_LEN)
}

/// Prüft eine Akte gegen eine Liste vertrauter Anker-Schlüssel.
///
/// Fail-closed und in bewusster Reihenfolge (siehe Modul-Doku): erst die **Kette**
/// (nennt bei Manipulation die Bruchstelle), dann die **Signatur** (echte
/// Ed25519, M13), dann der **Anker** (fremder Schlüssel ⇒ abgelehnt), zuletzt die
/// **Kopf-Gleichheit**. `Ok` gibt es nur, wenn alles zusammenpasst.
pub fn pruefe(bytes: &[u8], anker: &[PublicKey]) -> Result<Aktenkopf, Aktenfehler> {
    // (1) Format — genug Bytes, eigene Magie, bekannte Fassung.
    if bytes.len() < KOEPF_LEN + SIGNATUR_LEN
        || &bytes[..4] != MAGIE
        || bytes[OFF_FASSUNG] != FASSUNG
    {
        return Err(Aktenfehler::Format);
    }
    let seq = u64::from_le_bytes(
        bytes[OFF_SEQ..OFF_SEQ + 8]
            .try_into()
            .map_err(|_| Aktenfehler::Format)?,
    );
    let fort: [u8; DIGEST] = bytes[OFF_FORT..OFF_FORT + DIGEST]
        .try_into()
        .map_err(|_| Aktenfehler::Format)?;
    let pubkey: PublicKey = bytes[OFF_PUBKEY..OFF_PUBKEY + 32]
        .try_into()
        .map_err(|_| Aktenfehler::Format)?;
    let laenge = u32::from_le_bytes(
        bytes[OFF_LAENGE..OFF_LAENGE + 4]
            .try_into()
            .map_err(|_| Aktenfehler::Format)?,
    ) as usize;

    // Ring muss ganzzahlig aus festen Sätzen bestehen, Akte exakt abschließen.
    let payload_end = KOEPF_LEN.checked_add(laenge).ok_or(Aktenfehler::Format)?;
    if bytes.len() != payload_end + SIGNATUR_LEN || !laenge.is_multiple_of(SATZ_GROESSE) {
        return Err(Aktenfehler::Format);
    }
    let payload = &bytes[KOEPF_LEN..payload_end];
    let sig: Signature = bytes[payload_end..]
        .try_into()
        .map_err(|_| Aktenfehler::Format)?;

    // (2) Innere Kette — ein manipulierter Eintrag nennt seine Folge-Nummer,
    // statt (wie [`Journal::lade`]) stumm abgeschnitten zu werden.
    let (eintraege, innerer_kopf) = match pruefe_kette(payload)? {
        (0, _) => (0, None),
        (n, kopf) => (n, Some(kopf)),
    };

    // (3) Signatur — hash-then-sign-frei: Ed25519 über die feste Nachricht.
    if !ed25519::verify(&pubkey, &nachricht(seq, &fort, &pubkey, payload), &sig) {
        return Err(Aktenfehler::SignaturFalsch);
    }

    // (4) Anker — nur ein vertrauter Signierer gilt (fremde Stelle ⇒ abgelehnt).
    if !anker.contains(&pubkey) {
        return Err(Aktenfehler::FremderAnker);
    }

    // (5) Kopf-Gleichheit — bescheinigter Kopf muss zum Ring passen.
    let innerer = innerer_kopf.unwrap_or(Kopf {
        seq,
        fort: [0u8; DIGEST],
    });
    if innerer.seq != seq || innerer.fort != fort {
        return Err(Aktenfehler::KopfPasstNicht);
    }

    Ok(Aktenkopf {
        kopf: innerer,
        eintraege,
        signer: pubkey,
    })
}

/// Liest den Ring **roh** (ohne fail-closed zu kürzen) und lässt [`Journal::pruefen`]
/// die Kette laufen. Ein Satz, der nicht einmal strukturell lesbar ist, ist ein
/// Bruch an seiner Stelle (`KeinSatz`); ein inhaltlich manipulierter Satz wird von
/// `pruefen` als `FortGefaelscht` an seiner Folge-Nummer benannt.
fn pruefe_kette(payload: &[u8]) -> Result<(usize, Kopf), Aktenfehler> {
    // `payload.len()` ist Vielfaches von SATZ_GROESSE (oben geprüft), also ist
    // jeder Ausschnitt genau ein Satz-Slot.
    let mut saetze = Vec::with_capacity(payload.len() / SATZ_GROESSE);
    let mut i = 0;
    while i < payload.len() {
        match Satz::lesen(&payload[i..i + SATZ_GROESSE]) {
            Some(s) => saetze.push(s),
            None => {
                let bei_seq = saetze.last().map(|s| s.seq.saturating_add(1)).unwrap_or(0);
                return Err(Aktenfehler::Verkettung(Bruch {
                    bei_seq,
                    grund: Bruchgrund::KeinSatz,
                }));
            }
        }
        i += SATZ_GROESSE;
    }
    match Journal::aus_rohem_fenster(saetze).pruefen() {
        Pruefung::Ok { eintraege, kopf } => Ok((eintraege, kopf)),
        Pruefung::Bruch(b) => Err(Aktenfehler::Verkettung(b)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Art, Quelle};

    /// Der echte (werkstatt-eigene) Saame, mit dem wir signieren.
    const UNS: SecretKey = [7u8; 32];
    /// Ein fremder Saame — ein echter, uns aber unbekannter Signierer.
    const FREMD: SecretKey = [9u8; 32];

    fn beispiel(n: usize) -> Journal {
        let mut j = Journal::neu(64);
        for i in 0..n {
            j.schreibe(Art::Sonstiges, Quelle::Kern, b"ereignis", Some(i as u64));
        }
        j
    }

    #[test]
    fn runde_trip_gueltige_akte() {
        let j = beispiel(5);
        let akte = exportiere(&j, &UNS);
        let anker = [ed25519::public_key(&UNS)];
        let k = pruefe(&akte, &anker).expect("heile, eigenhändig signierte Akte gilt");
        assert_eq!(k.eintraege, 5);
        assert_eq!(k.kopf.seq, 4, "Kopf ist die Folge des letzten Satzes");
    }

    /// Abnahme (1): eine echte Akte einer **fremden** Stelle wird abgelehnt.
    #[test]
    fn fremder_anker_abgelehnt() {
        let j = beispiel(3);
        // Von einem echten, aber uns fremden Schlüssel einwandfrei signiert.
        let akte = exportiere(&j, &FREMD);
        // Kette heil, Signatur echt — nur der Signierer ist nicht vertraut.
        assert_eq!(pruefe(&akte, &[]), Err(Aktenfehler::FremderAnker));
        assert_eq!(
            pruefe(&akte, &[ed25519::public_key(&UNS)]),
            Err(Aktenfehler::FremderAnker),
            "unser Anker deckt den fremden Signierer nicht ab"
        );
        // Gegenprobe: derselbe Aktenring gilt, wenn sein eigener Signierer
        // vertraut ist — abgelehnt wurde die STELLE, nicht die Form.
        assert!(pruefe(&akte, &[ed25519::public_key(&FREMD)]).is_ok());
    }

    /// Abnahme (2): Manipulation eines Eintrags nennt die Bruchstelle.
    #[test]
    fn manipulation_nennt_bruchstelle() {
        let j = beispiel(6);
        let mut akte = exportiere(&j, &UNS);
        let anker = [ed25519::public_key(&UNS)];
        assert!(pruefe(&akte, &anker).is_ok());
        // Dritten Satz (seq 2) im Ring kippeln: sein gespeicherter Fort (letzte
        // 32 Bytes des Slots) passt nicht mehr zum Inhalt ⇒ Kette reißt genau dort.
        let off = KOEPF_LEN + 2 * SATZ_GROESSE + (SATZ_GROESSE - 1);
        akte[off] ^= 0xFF;
        match pruefe(&akte, &anker) {
            Err(Aktenfehler::Verkettung(b)) => {
                assert_eq!(b.bei_seq, 2, "Bruch muss der manipulierten Folge gelten");
                assert_eq!(b.grund, Bruchgrund::FortGefaelscht);
            }
            other => panic!("erwartete Bruchstelle bei seq 2, kam {other:?}"),
        }
    }

    /// Ein gefälschter Kopf bei heilem Ring fällt an der Signatur auf.
    #[test]
    fn gefaelschter_kopf_verwirft_signatur() {
        let j = beispiel(4);
        let mut akte = exportiere(&j, &UNS);
        let anker = [ed25519::public_key(&UNS)];
        akte[OFF_SEQ] ^= 0x01; // seq-Feld im Aktenkopf (Ring bleibt unverändert)
        assert_eq!(pruefe(&akte, &anker), Err(Aktenfehler::SignaturFalsch));
    }

    /// Anlagen-Rundlauf (M14-3-B): der Kernel signiert mit dem Anlagen-Saamen,
    /// der Verifizierer vertraut dem daraus **geleiteten** Anker. Dieselbe Akte
    /// gegen einen anderen Anker bleibt abgelehnt — die Bindung hält.
    #[test]
    fn anlage_akte_gilt_gegen_geleiteten_anker() {
        let j = beispiel(4);
        let akte = exportiere(&j, &BEWEIS_GEHEIM_ANLAGE);
        let k =
            pruefe(&akte, &[anker_der_anlage()]).expect("Anlagen-Akte gilt gegen Anlagen-Anker");
        assert_eq!(k.eintraege, 4);
        assert_eq!(
            k.signer,
            anker_der_anlage(),
            "Signierer ist der abgeleitete Anker"
        );
        // Gegen einen fremden Anker bleibt dieselbe heile Akte abgelehnt.
        assert_eq!(
            pruefe(&akte, &[ed25519::public_key(&UNS)]),
            Err(Aktenfehler::FremderAnker)
        );
    }

    #[test]
    fn leere_akte() {
        let j = Journal::neu(8);
        let akte = exportiere(&j, &UNS);
        let k = pruefe(&akte, &[ed25519::public_key(&UNS)]).expect("leere Akte gilt");
        assert_eq!(k.eintraege, 0);
    }

    #[test]
    fn format_fremd_abgelehnt() {
        let j = beispiel(2);
        let akte = exportiere(&j, &UNS);
        assert_eq!(pruefe(b"", &[]), Err(Aktenfehler::Format));
        assert_eq!(
            pruefe(&akte[..40], &[]),
            Err(Aktenfehler::Format),
            "abgeschnitten"
        );
        let mut falsche_magie = akte.clone();
        falsche_magie[0] = b'X';
        assert_eq!(pruefe(&falsche_magie, &[]), Err(Aktenfehler::Format));
    }

    /// S-5-Geist: Export ist rein — keine Seiteneffekte, kein I/O, deterministisch.
    #[test]
    fn export_rein_ohne_seiteneffekt() {
        let j = beispiel(3);
        let vor_len = j.len();
        let vor_kopf = j.kopf();
        let a1 = exportiere(&j, &UNS);
        let a2 = exportiere(&j, &UNS);
        assert_eq!(a1, a2, "fester Saame ⇒ identische Akte");
        assert_eq!(j.len(), vor_len, "Journal bleibt unberührt");
        assert_eq!(j.kopf(), vor_kopf, "Kopf bleibt unberührt");
        assert!(!a1.is_empty());
    }
}
