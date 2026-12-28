//! Prüfer-Urkunde (M21-1, S-10) — wer hat das Paket gegengeprüft?
//!
//! Jede Gegenprüfung legt eine **Urkunde** ans Paket (fester Satz von 144
//! Bytes, Magie `ROSPRV`): Paket-Digest, Prüfzweck, Zeitstempel, Prüfer-
//! Schlüssel und seine Ed25519-Signatur über genau diese Felder. Das macht
//! die menschliche Vorbedingung („andere Leute haben darübergeschaut")
//! **zuschreibbar und fälschungssicher** — aber nie **beweisbar**: die
//! Urkunde sagt „Schlüssel X hat Inhalt Y gutgeheißen", nicht „X hat
//! hingeschaut" (docs/39; dasselbe Prinzip wie `Reviewed-by:` im Kernel, nur
//! maschinell zählbar).
//!
//! Maschinell erzwungen ([`pruefen`], Reihenfolge benennt die Ursache):
//!
//! 1. **Bindung** — Prüfzweck und Paket-Digest müssen zur Frage passen;
//!    eine Urkunde für Paket A gilt nie für Paket B, eine für `modul` nie
//!    für `update` (§17).
//! 2. **Echtheit** — echte Ed25519 über Marker ‖ Felder; jedes gekippte
//!    Byte (auch am Zeitstempel) bricht sie.
//! 3. **Autoren-Ausschluss** — der Verleger zählt nie als eigener Prüfer,
//!    selbst wenn sein Schlüssel zusätzlich als `pruefung`-Anker steht.
//! 4. **Grundlage** — der Prüferschlüssel muss auf der Tafel stehen, nicht
//!    gesperrt sein und dort Zweck `pruefung` tragen; Fristen gelten nur
//!    bei mitgegebener echter Zeit (Ross hat keine vertrauenswürdige Uhr).
//!
//! [`zaehle_pruefer`] zählt **unabhängige** Prüfer für ein Paket: zwei
//! Urkunden desselben Schlüssels zählen als einer (`Doppeleintrag`).

use alloc::vec::Vec;
use rosslib::ed25519::{self, PublicKey, SecretKey, Signature};

use crate::tafel::Tafel;
use crate::Zweck;

/// Magie einer Prüf-Urkunde („Ross-Prüfung").
const MAGIE: &[u8; 6] = b"ROSPRV";
/// Fassung des Urkundenformats.
const FASSUNG: u8 = 1;
/// Domain-Marker: bindet die Unterschrift an Urkunden — nicht an Tafeln,
/// Akten oder Depots (§17: keine fremde Unterschrift wiederverwenden).
const MARKER: &[u8] = b"ROSS-PRUEF-URKUNDE-V1\0";

// Feste Abstände (little-endian).
const OFF_FASSUNG: usize = 6;
const OFF_DIGEST: usize = 7; // paket_digest: [u8; 32]
const OFF_ZWECK: usize = 39; // pruef_zweck: u8
const OFF_ZEIT: usize = 40; // zeitstempel: u64
const OFF_SCHLUESSEL: usize = 48; // pruefer: [u8; 32]
const OFF_SIGNATUR: usize = 80; // signatur: [u8; 64]
/// Eine Urkunde ist immer genau so lang.
pub const URKUNDE_LEN: usize = 144;

/// Warum eine Urkunde nicht gilt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Urkundenfehler {
    /// Bytes sind keine wohlgeformte Urkunde (fremde Magie/Fassung, Länge,
    /// unbekannte Zweck-Kennung).
    Format,
    /// Die Urkunde gilt einem anderen Prüfzweck als gefragt.
    ZweckPasstNicht,
    /// Die Urkunde gilt einem anderen Paket-Digest als gefragt.
    DigestPasstNicht,
    /// Die Ed25519-Signatur passt nicht zu Marker und Feldern.
    SignaturFalsch,
    /// Der Prüferschlüssel ist der Autoren-/Verlegerschlüssel — der Autor
    /// prüft nie sich selbst (docs/39).
    IstAutor,
    /// Der Prüferschlüssel steht auf keiner Tafel.
    Fremd,
    /// Der Prüferschlüssel ist widerrufen — für **neue** Zulassungen gilt
    /// seine Unterschrift nicht mehr (Historie bleibt lesbar).
    Gesperrt,
    /// Der Schlüssel steht zwar auf der Tafel, trägt dort aber nicht den
    /// Zweck `pruefung` (§17: Zweck ≠ Recht).
    ZweckFehlt,
    /// Außerhalb der hinterlegten Frist — nur prüfbar, wenn eine echte
    /// Zeit mitgegeben wurde.
    AusserhalbDerFrist,
    /// Derselbe Prüfer hat mehrfach urkundet — gezählt wird er einmal.
    Doppeleintrag,
}

/// Eine streng geparste Urkunde; alle Felder borgen aus den Originalbytes.
#[derive(Debug, Clone, Copy)]
pub struct Urkunde<'a> {
    /// SHA-256-Digest des geprüften Paketinhalts.
    pub paket_digest: &'a [u8; 32],
    /// Worauf sich die Prüfung bezieht (Zweck des Pakets).
    pub zweck: Zweck,
    /// Behaupteter Prüfzeitpunkt — eine **Behauptung des Prüfers**, kein
    /// Beweis (Ross hat keine vertrauenswürdige Uhr, docs/39).
    pub zeitstempel: u64,
    /// Der Prüferschlüssel.
    pub schluessel: &'a [u8; 32],
    /// Ed25519-Signatur über Marker ‖ Felder.
    pub signatur: &'a [u8; 64],
}

fn le64(b: &[u8], off: usize) -> u64 {
    let a: [u8; 8] = [
        b[off],
        b[off + 1],
        b[off + 2],
        b[off + 3],
        b[off + 4],
        b[off + 5],
        b[off + 6],
        b[off + 7],
    ];
    u64::from_le_bytes(a)
}

/// Die von der Signatur gedeckte Nachricht: Marker ‖ Feldblock
/// (Digest, Zweck, Zeitstempel, Schlüssel) — jeder Tausch eines Feldes
/// bricht sie.
fn nachricht(felder: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(MARKER.len() + felder.len());
    m.extend_from_slice(MARKER);
    m.extend_from_slice(felder);
    m
}

/// Parst eine Urkunde streng (Länge exakt, Magie, Fassung, Zweck bekannt).
pub fn lese_urkunde(bytes: &[u8]) -> Result<Urkunde<'_>, Urkundenfehler> {
    if bytes.len() != URKUNDE_LEN {
        return Err(Urkundenfehler::Format);
    }
    if &bytes[0..MAGIE.len()] != MAGIE || bytes[OFF_FASSUNG] != FASSUNG {
        return Err(Urkundenfehler::Format);
    }
    let zweck = Zweck::aus_u8(bytes[OFF_ZWECK]).ok_or(Urkundenfehler::Format)?;
    Ok(Urkunde {
        paket_digest: bytes[OFF_DIGEST..OFF_DIGEST + 32]
            .try_into()
            .map_err(|_| Urkundenfehler::Format)?,
        zweck,
        zeitstempel: le64(bytes, OFF_ZEIT),
        schluessel: bytes[OFF_SCHLUESSEL..OFF_SCHLUESSEL + 32]
            .try_into()
            .map_err(|_| Urkundenfehler::Format)?,
        signatur: bytes[OFF_SIGNATUR..]
            .try_into()
            .map_err(|_| Urkundenfehler::Format)?,
    })
}

/// Erzeugt die Urkunden-Bytes zu einem Saamen (reine Funktion, kein I/O —
/// S-5). Der Zeitstempel ist die **Behauptung** des Prüfers.
pub fn urkunde_bauen(
    geheim: &SecretKey,
    paket_digest: &[u8; 32],
    zweck: Zweck,
    zeitstempel: u64,
) -> Vec<u8> {
    let schluessel = ed25519::public_key(geheim);
    let mut felder = Vec::with_capacity(OFF_SIGNATUR - OFF_DIGEST);
    felder.extend_from_slice(paket_digest);
    felder.push(zweck.als_u8());
    felder.extend_from_slice(&zeitstempel.to_le_bytes());
    felder.extend_from_slice(&schluessel);
    let sig: Signature = ed25519::sign(geheim, &nachricht(&felder));
    let mut b = Vec::with_capacity(URKUNDE_LEN);
    b.extend_from_slice(MAGIE);
    b.push(FASSUNG);
    b.extend_from_slice(&felder);
    b.extend_from_slice(&sig);
    b
}

/// Prüft eine Urkunde gegen die **Frage** (Paket-Digest, Zweck, Autor) und
/// die Anker-Tafel. `autor` ist der Verlegerschlüssel des Pakets (`None`,
/// wenn die Pforte ihn nicht kennt — dann entfällt der Selbstprüfer-Schutz
/// nicht, er ist nur nicht fragbar; die Pforte M15 kennt ihn aus dem
/// Manifest und gibt ihn **immer** mit).
pub fn pruefen(
    u: &Urkunde,
    tafel: &Tafel,
    paket_digest: &[u8; 32],
    zweck: Zweck,
    autor: Option<&PublicKey>,
    zeit: Option<u64>,
) -> Result<(), Urkundenfehler> {
    // 1. Bindung: dieselbe Frage, sonst gilt die Urkunde hier nicht.
    if u.zweck != zweck {
        return Err(Urkundenfehler::ZweckPasstNicht);
    }
    if u.paket_digest != paket_digest {
        return Err(Urkundenfehler::DigestPasstNicht);
    }
    // 2. Echtheit über Marker ‖ Feldblock (Feldblock = Originalbytes der Urkunde).
    if !ed25519::verify(u.schluessel, &nachricht_der(u), u.signatur) {
        return Err(Urkundenfehler::SignaturFalsch);
    }
    // 3. Der Autor zählt nie als eigener Prüfer — auch nicht mit gültigem
    //    `pruefung`-Anker (docs/39: unabhängige Gegenprüfung).
    if autor.is_some_and(|a| a == u.schluessel) {
        return Err(Urkundenfehler::IstAutor);
    }
    // 4. Grundlage: Tafel, Zweck `pruefung`, nicht gesperrt, Frist nur bei echter Zeit.
    let Some(e) = tafel.findet(u.schluessel) else {
        return Err(Urkundenfehler::Fremd);
    };
    if e.gesperrt {
        return Err(Urkundenfehler::Gesperrt);
    }
    if e.zweck != Zweck::Pruefung {
        return Err(Urkundenfehler::ZweckFehlt);
    }
    if let Some(t) = zeit {
        if !(e.gaeltig_ab <= t && t < e.gaeltig_bis) {
            return Err(Urkundenfehler::AusserhalbDerFrist);
        }
    }
    Ok(())
}

/// Die Signaturdeckungs-Bytes einer geparsten Urkunde rekonstruieren:
/// Marker ‖ (Digest ‖ Zweck ‖ Zeitstempel ‖ Schlüssel).
fn nachricht_der(u: &Urkunde) -> Vec<u8> {
    let mut felder = Vec::with_capacity(OFF_SIGNATUR - OFF_DIGEST);
    felder.extend_from_slice(u.paket_digest);
    felder.push(u.zweck.als_u8());
    felder.extend_from_slice(&u.zeitstempel.to_le_bytes());
    felder.extend_from_slice(u.schluessel);
    nachricht(&felder)
}

/// Zählung unabhängiger Prüfer für ein Paket.
#[derive(Debug, Clone, Default)]
pub struct Zaehlung {
    /// Zahl der **unabhängigen**, gültigen Prüfer.
    pub gezahlt: usize,
    /// Jede nicht gezählte Urkunde mit ihrem Grund (Index, Fehler) — damit
    /// eine Absage benennt, WELCHE Urkunde warum nicht zählte.
    pub gruende: Vec<(usize, Urkundenfehler)>,
}

/// Zählt unabhängige Prüfer: jede gültige Urkunde eines noch nicht
/// gezählten Schlüssels zählt eins; Duplikate melden `Doppeleintrag`.
pub fn zaehle_pruefer(
    urkunden: &[&Urkunde],
    tafel: &Tafel,
    paket_digest: &[u8; 32],
    zweck: Zweck,
    autor: Option<&PublicKey>,
    zeit: Option<u64>,
) -> Zaehlung {
    let mut gez = Zaehlung::default();
    let mut gesehen: Vec<&[u8; 32]> = Vec::new();
    for (i, u) in urkunden.iter().enumerate() {
        match pruefen(u, tafel, paket_digest, zweck, autor, zeit) {
            Ok(()) => {
                if gesehen.contains(&u.schluessel) {
                    gez.gruende.push((i, Urkundenfehler::Doppeleintrag));
                } else {
                    gesehen.push(u.schluessel);
                    gez.gezahlt += 1;
                }
            }
            Err(f) => gez.gruende.push((i, f)),
        }
    }
    gez
}

// ——— Das Bündel (M21-2-C): Urkunden reisen **neben** dem Paket — ————————
//
// Ein Paket-Container ist unveraenderlich signiert; nachtraegliche Urkunden
// duerften die Signatur nicht brechen. Darum liegt die Gegenpruefung als
// eigenes Sidecar-Medium neben dem Paket: ein **Bündel** im Rahmen-Codec aus
// `crate::datei` (Magie `ROSSPRU1`), Leib = die Urkunden aneinandergereiht.
// Die Bindung an das Paket ist **kryptografisch, nicht namentlich**: jede
// Urkunde traegt den Paket-Digest, das Bundle braucht keinen Dateinamen
// (§17 — aus Naehe wird nichts gefolgert).

/// Magie eines Urkunden-Bündels (Rahmen aus `crate::datei`).
pub const BUENDEL_MAGIE: &[u8; 8] = b"ROSSPRU1";

/// Obergrenze der Urkunden je Bündel (gegen Muellberge; 32 × 144 Byte).
pub const BUENDEL_MAX: usize = 32;

/// Warum ein Bündel nicht lesbar ist. Benannt, nie geraten (§17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Buendelfehler {
    /// Der Rahmen selbst ist defekt (fremde Magie, Kopf, Laenge).
    Rahmen(crate::datei::Rahmenfehler),
    /// Kein einziges Zeugnis — eine leere Beilage ist kein Gegenstand.
    Leer,
    /// Der Leib ist kein Vielfaches von [`URKUNDE_LEN`] — keine saubere
    /// Urkunden-Aneinanderreihung.
    RasterFremd,
    /// Mehr Urkunden als [`BUENDEL_MAX`] — kein Zählgegenstand.
    ZuViele,
}

/// Baut das Bündel: Rahmen `ROSSPRU1` (seq stets 1 — das Bündel ist eine
/// loses Beilage, ihr Wert haengt an den Signaturen, nicht an ihrer Folge).
/// Jede Urkunde muss genau [`URKUNDE_LEN`] Byte haben — teile werden nicht
/// interpretiert, sondern zurueckgewiesen.
pub fn buendel_bauen(urkunden: &[Vec<u8>]) -> Result<Vec<u8>, Buendelfehler> {
    if urkunden.is_empty() {
        return Err(Buendelfehler::Leer);
    }
    if urkunden.len() > BUENDEL_MAX {
        return Err(Buendelfehler::ZuViele);
    }
    let mut leib = Vec::with_capacity(urkunden.len() * URKUNDE_LEN);
    for u in urkunden {
        if u.len() != URKUNDE_LEN {
            return Err(Buendelfehler::RasterFremd);
        }
        leib.extend_from_slice(u);
    }
    Ok(crate::datei::rahmen_bauen(BUENDEL_MAGIE, 1, &leib))
}

/// Liest das Bündel streng und liefert die Urkunden-Bytes (je genau
/// [`URKUNDE_LEN`] Byte; das einzelne Parsen bleibt [`lese_urkunde`] ueberlassen).
pub fn buendel_lesen(rahmen: &[u8]) -> Result<Vec<&[u8]>, Buendelfehler> {
    let (_seq, leib) =
        crate::datei::rahmen_lesen(rahmen, BUENDEL_MAGIE).map_err(Buendelfehler::Rahmen)?;
    // Ein leerer Leib wird schon vom Rahmen benannt (`LeibNull`) — hier bleibt
    // das fremde Raster.
    if !leib.len().is_multiple_of(URKUNDE_LEN) {
        return Err(Buendelfehler::RasterFremd);
    }
    let anzahl = leib.len() / URKUNDE_LEN;
    if anzahl > BUENDEL_MAX {
        return Err(Buendelfehler::ZuViele);
    }
    Ok(leib.chunks(URKUNDE_LEN).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tafel::{eintrag_von, lese_tafel, tafel_bauen, Eintragbau};
    use alloc::vec;

    fn saeule(i: usize) -> SecretKey {
        let mut k = [0u8; 32];
        k[..16].copy_from_slice(b"ross-m21-urkunde");
        k[16] = b'u';
        k[17] = b'0' + (i % 10) as u8;
        for (n, byte) in k[18..].iter_mut().enumerate() {
            *byte = b'x' + ((i * 5 + n) % 26) as u8;
        }
        k
    }

    /// Tafel für Pforten-Tests:
    /// 0 Verleger (update), 1 Prüfer, 2 Prüfer, 3 Prüfer (gesperrt),
    /// 4 Governance-Kern (`tafel`, quorumfähig) — N=1.
    struct Anlage {
        geheimnisse: Vec<SecretKey>,
    }

    impl Anlage {
        fn neu() -> Self {
            Self {
                geheimnisse: (0..12).map(saeule).collect(),
            }
        }
        fn saeule(&self, i: usize) -> &SecretKey {
            &self.geheimnisse[i]
        }
        fn schluessel(&self, i: usize) -> PublicKey {
            ed25519::public_key(self.saeule(i))
        }
        fn tafel_bau(&self) -> Vec<Eintragbau> {
            vec![
                eintrag_von(self.saeule(0), Zweck::Update, false),
                eintrag_von(self.saeule(1), Zweck::Pruefung, false),
                eintrag_von(self.saeule(2), Zweck::Pruefung, false),
                {
                    let mut e = eintrag_von(self.saeule(3), Zweck::Pruefung, false);
                    e.gesperrt = true;
                    e
                },
                eintrag_von(self.saeule(4), Zweck::Tafel, true),
            ]
        }
        /// Tafel-Bytes: der Governance-Kern (Eintrag 4) unterschreibt, N=1.
        fn baue(&self, eintraege: &[Eintragbau]) -> Vec<u8> {
            let u: Vec<(&SecretKey, usize)> = vec![(self.saeule(4), 4)];
            tafel_bauen(eintraege, 1, 1, &u)
        }
    }

    fn digest() -> [u8; 32] {
        rosslib::sha::sha256(b"paket-mit-gutem-code")
    }

    #[test]
    fn urkunde_gilt_gegen_tafel() {
        let a = Anlage::neu();
        let tb = a.baue(&a.tafel_bau());
        let t = lese_tafel(&tb).expect("Tafel wohlgeformt");
        let d = digest();
        let bytes = urkunde_bauen(a.saeule(1), &d, Zweck::Update, 42);
        let u = lese_urkunde(&bytes).expect("Urkunde wohlgeformt");
        assert_eq!(u.zeitstempel, 42);
        assert_eq!(
            pruefen(&u, &t, &d, Zweck::Update, Some(&a.schluessel(0)), None),
            Ok(())
        );
    }

    #[test]
    fn zwei_unabhaengige_und_ein_duplikat() {
        let a = Anlage::neu();
        let tb = a.baue(&a.tafel_bau());
        let t = lese_tafel(&tb).expect("Tafel");
        let d = digest();
        let b1 = urkunde_bauen(a.saeule(1), &d, Zweck::Update, 1);
        let u1 = lese_urkunde(&b1).unwrap();
        let b2 = urkunde_bauen(a.saeule(2), &d, Zweck::Update, 2);
        let u2 = lese_urkunde(&b2).unwrap();
        let b1b = urkunde_bauen(a.saeule(1), &d, Zweck::Update, 3);
        let u1b = lese_urkunde(&b1b).unwrap();
        let z = zaehle_pruefer(
            &[&u1, &u2, &u1b],
            &t,
            &d,
            Zweck::Update,
            Some(&a.schluessel(0)),
            None,
        );
        assert_eq!(z.gezahlt, 2);
        assert_eq!(z.gruende, vec![(2, Urkundenfehler::Doppeleintrag)]);
    }

    #[test]
    fn andere_frage_gilt_nicht() {
        let a = Anlage::neu();
        let tb = a.baue(&a.tafel_bau());
        let t = lese_tafel(&tb).expect("Tafel");
        let d = digest();
        let bytes = urkunde_bauen(a.saeule(1), &d, Zweck::Update, 7);
        let u = lese_urkunde(&bytes).unwrap();
        // Fremder Prüfzweck erfragt.
        assert_eq!(
            pruefen(&u, &t, &d, Zweck::Modul, None, None),
            Err(Urkundenfehler::ZweckPasstNicht)
        );
        // Fremdes Paket (anderer Digest) erfragt.
        let anderer = rosslib::sha::sha256(b"anderes-paket");
        assert_eq!(
            pruefen(&u, &t, &anderer, Zweck::Update, None, None),
            Err(Urkundenfehler::DigestPasstNicht)
        );
    }

    #[test]
    fn autor_prueft_nicht_sich_selbst() {
        let a = Anlage::neu();
        // Der Verleger hat sich zusätzlich als `pruefung`-Anker eingetragen —
        // als Autor zählt er trotzdem nie (docs/39).
        let eintraege = {
            let mut e = a.tafel_bau();
            e[0].zweck = Zweck::Pruefung;
            e
        };
        let tb = a.baue(&eintraege);
        let t = lese_tafel(&tb).expect("Tafel");
        let d = digest();
        let ub = urkunde_bauen(a.saeule(0), &d, Zweck::Update, 1);
        let u = lese_urkunde(&ub).unwrap();
        assert_eq!(
            pruefen(&u, &t, &d, Zweck::Update, Some(&a.schluessel(0)), None),
            Err(Urkundenfehler::IstAutor)
        );
    }

    #[test]
    fn grundlage_tafel_entscheidet() {
        let a = Anlage::neu();
        let tb = a.baue(&a.tafel_bau());
        let t = lese_tafel(&tb).expect("Tafel");
        let d = digest();
        // Nie auf der Tafel: Fremd.
        let fb = urkunde_bauen(a.saeule(9), &d, Zweck::Update, 1);
        let fremd = lese_urkunde(&fb).unwrap();
        assert_eq!(
            pruefen(&fremd, &t, &d, Zweck::Update, None, None),
            Err(Urkundenfehler::Fremd)
        );
        // Auf der Tafel, aber ohne `pruefung`-Zweck (der Verleger, ohne
        // Autor-Angabe): ZweckFehlt.
        let vb = urkunde_bauen(a.saeule(0), &d, Zweck::Update, 1);
        let verleger = lese_urkunde(&vb).unwrap();
        assert_eq!(
            pruefen(&verleger, &t, &d, Zweck::Update, None, None),
            Err(Urkundenfehler::ZweckFehlt)
        );
        // Widerrufener Prüfer: für neue Zulassungen kraftlos (Historie bleibt lesbar).
        let gb = urkunde_bauen(a.saeule(3), &d, Zweck::Update, 1);
        let alt = lese_urkunde(&gb).unwrap();
        assert_eq!(
            pruefen(&alt, &t, &d, Zweck::Update, None, None),
            Err(Urkundenfehler::Gesperrt)
        );
    }

    #[test]
    fn frist_nur_mit_echter_zeit() {
        let a = Anlage::neu();
        let eintraege = {
            let mut e = a.tafel_bau();
            e[1].ab = 10;
            e[1].bis = 100;
            e
        };
        let tb = a.baue(&eintraege);
        let t = lese_tafel(&tb).expect("Tafel");
        let d = digest();
        let ub = urkunde_bauen(a.saeule(1), &d, Zweck::Update, 55);
        let u = lese_urkunde(&ub).unwrap();
        assert_eq!(pruefen(&u, &t, &d, Zweck::Update, None, None), Ok(()));
        assert_eq!(pruefen(&u, &t, &d, Zweck::Update, None, Some(55)), Ok(()));
        assert_eq!(
            pruefen(&u, &t, &d, Zweck::Update, None, Some(200)),
            Err(Urkundenfehler::AusserhalbDerFrist)
        );
    }

    #[test]
    fn kein_feld_ist_sicher_vor_dem_tausch() {
        let a = Anlage::neu();
        let tb = a.baue(&a.tafel_bau());
        let t = lese_tafel(&tb).expect("Tafel");
        let d = digest();
        // Zeitstempel byte-weise gekippt: Felder bleiben parsebar, Signatur bricht.
        let mut bytes = urkunde_bauen(a.saeule(1), &d, Zweck::Update, 42);
        bytes[OFF_ZEIT] ^= 0x01;
        let u = lese_urkunde(&bytes).expect("Format bleibt wohlgeformt");
        assert_eq!(
            pruefen(&u, &t, &d, Zweck::Update, None, None),
            Err(Urkundenfehler::SignaturFalsch)
        );
        // Digest-Feld in die Urkunde eines andern Pakets getauscht — die
        // Signatur deckt den Digest mit ab: kein stiller Inhaltstausch.
        let mut bytes2 = urkunde_bauen(a.saeule(1), &d, Zweck::Update, 42);
        let anderer = rosslib::sha::sha256(b"anderes-paket");
        bytes2[OFF_DIGEST..OFF_DIGEST + 32].copy_from_slice(&anderer);
        let u2 = lese_urkunde(&bytes2).expect("Format ok");
        // Gegen das ANDERE Paket erfragt wäre die Bindung erfüllt — die Signatur bricht:
        assert_eq!(
            pruefen(&u2, &t, &anderer, Zweck::Update, None, None),
            Err(Urkundenfehler::SignaturFalsch)
        );
        // Und gegen das Originalpaket erfragt nennt die Bindung den Tausch:
        assert_eq!(
            pruefen(&u2, &t, &d, Zweck::Update, None, None),
            Err(Urkundenfehler::DigestPasstNicht)
        );
    }

    #[test]
    fn urkunden_format_streng() {
        let a = Anlage::neu();
        let d = digest();
        let gut = urkunde_bauen(a.saeule(1), &d, Zweck::Update, 1);
        assert_eq!(gut.len(), URKUNDE_LEN);
        assert_eq!(
            lese_urkunde(&gut[..URKUNDE_LEN - 1]).err(),
            Some(Urkundenfehler::Format)
        );
        let mut lang = gut.clone();
        lang.push(0);
        assert_eq!(lese_urkunde(&lang).err(), Some(Urkundenfehler::Format));
        let mut fremd = gut.clone();
        fremd[0] = b'X';
        assert_eq!(lese_urkunde(&fremd).err(), Some(Urkundenfehler::Format));
        let mut zweck = gut.clone();
        zweck[OFF_ZWECK] = 9;
        assert_eq!(lese_urkunde(&zweck).err(), Some(Urkundenfehler::Format));
    }

    #[test]
    fn buendel_rahmen_und_raster() {
        let a = Anlage::neu();
        let d = digest();
        let u = urkunde_bauen(a.saeule(1), &d, Zweck::Update, 1);
        // Leerbuendel gibt es nicht — eine leere Beilage ist kein Gegenstand.
        assert_eq!(buendel_bauen(&[]).err(), Some(Buendelfehler::Leer));
        // Ein leergeraeumter Leib wird schon vom Rahmen benannt (LeibNull).
        let hohl = crate::datei::rahmen_bauen(BUENDEL_MAGIE, 1, &[]);
        assert!(matches!(
            buendel_lesen(&hohl).err(),
            Some(Buendelfehler::Rahmen(crate::datei::Rahmenfehler::LeibNull))
        ));
        // Eine Urkunde mit falscher Laenge wird nicht aneinandergereiht.
        let stummel = vec![0u8; URKUNDE_LEN - 1];
        assert_eq!(
            buendel_bauen(&[stummel]).err(),
            Some(Buendelfehler::RasterFremd)
        );
        // Bauen und Lesen ist verlustfrei; der Leser liefert exakte Scheiben.
        let b = buendel_bauen(&[u.clone(), u.clone()]).unwrap();
        let ges = buendel_lesen(&b).unwrap();
        assert_eq!(ges.len(), 2);
        assert_eq!(ges[0], &u[..]);
        // Sektor-Auffüllung dahinter ist erlaubt (wie bei jedem Rahmen).
        let mut aufgefuallt = b.clone();
        aufgefuallt.resize(1024, 0xAA);
        assert_eq!(buendel_lesen(&aufgefuallt).unwrap().len(), 2);
        // Fremde Magie (z. B. ein Tafel-Stand) ist kein Buendel.
        let fremd = crate::datei::rahmen_bauen(crate::datei::STAND_MAGIE, 1, &u);
        assert!(matches!(
            buendel_lesen(&fremd).err(),
            Some(Buendelfehler::Rahmen(_))
        ));
        // Zerrissener Raster (Leib kein Vielfaches von 144) wird benannt.
        let schief = crate::datei::rahmen_bauen(BUENDEL_MAGIE, 1, &u[..100]);
        assert_eq!(
            buendel_lesen(&schief).err(),
            Some(Buendelfehler::RasterFremd)
        );
        // Uber der Kappe: 33 Urkunden sind kein Zaehlgegenstand.
        let viele = vec![u; BUENDEL_MAX + 1];
        assert_eq!(buendel_bauen(&viele).err(), Some(Buendelfehler::ZuViele));
    }

    #[test]
    fn zaehlung_am_gelesenen_buendel_zwei_pruefer_duo_autor() {
        // Die M21-2-C-Szene: ein Buendel mit zwei gueltigen Urkunden
        // (unabhaengig), einer Doppelung, einer Eigenurkunde des Autors und
        // einem Schluessel, der auf der Tafel nicht als Pruefer steht.
        let a = Anlage::neu();
        let d = digest();
        let baum = vec![
            eintrag_von(a.saeule(0), Zweck::Update, false), // der Verlag (Autor)
            eintrag_von(a.saeule(1), Zweck::Pruefung, false), // unabhaengiger Pruefer
            eintrag_von(a.saeule(2), Zweck::Pruefung, false), // zweiter Pruefer
            eintrag_von(a.saeule(5), Zweck::Modul, false),  // steht nicht als Pruefer da
            eintrag_von(a.saeule(4), Zweck::Tafel, true),   // unterschreibt die Tafel
        ];
        let tafel_bytes = a.baue(&baum);
        let tafel = lese_tafel(&tafel_bytes).unwrap();
        let autor = a.schluessel(0);
        let urkunden = vec![
            urkunde_bauen(a.saeule(1), &d, Zweck::Update, 5),
            urkunde_bauen(a.saeule(1), &d, Zweck::Update, 6), // derselbe Schluessel
            urkunde_bauen(a.saeule(2), &d, Zweck::Update, 7),
            urkunde_bauen(a.saeule(0), &d, Zweck::Update, 8), // der Autor selbst
            urkunde_bauen(a.saeule(5), &d, Zweck::Update, 9), // Zweck modul auf der Tafel
        ];
        let b = buendel_bauen(&urkunden).unwrap();
        let scheiben: Vec<&[u8]> = buendel_lesen(&b).unwrap();
        let ges: Vec<Urkunde> = scheiben
            .into_iter()
            .map(|bytes| lese_urkunde(bytes).unwrap())
            .collect();
        let zeugnisse: Vec<&Urkunde> = ges.iter().collect();
        let z = zaehle_pruefer(&zeugnisse, &tafel, &d, Zweck::Update, Some(&autor), None);
        assert_eq!(
            z.gezahlt, 2,
            "zwei unabhaengige Pruefer — ein Schluessel nur einmal"
        );
        let gruende: Vec<_> = z.gruende.iter().map(|(_, f)| *f).collect();
        assert_eq!(
            gruende,
            vec![
                Urkundenfehler::Doppeleintrag,
                Urkundenfehler::IstAutor,
                Urkundenfehler::ZweckFehlt,
            ]
        );
    }
}
