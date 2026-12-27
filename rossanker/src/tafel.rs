//! Die Anker-Tafel (M21-1, S-10) — Vertrauen als geprüfte, quorgeprüfte Liste.
//!
//! Eine Tafel ist ein **in sich geschlossener Bytesatz** (Magie `ROSTAF`):
//! Kopf mit `seq` und Quorum `N`, dann Einträge (Public Key, Zweck, Flags,
//! Frist), dann die Unterschriften-Sektion. [`lese_tafel`] parset streng und
//! fail-closed; [`genesis_pruefen`] und [`tausch_pruefen`] entscheiden, ob die
//! Tafel **gilt** — getrennt vom Format, damit jede Ablehnung die richtige
//! Ursache nennt:
//!
//! 1. **Format** — fremde Magie/Fassung, Kürzung, Restbytes, unbekannte
//!    Zweck-Kennung, unbekannte Flag-Bits, doppelte Schlüssel, Lösch-
//!    Unsinns-Kombinationen: keine Tafel.
//! 2. **Folge** — `seq` muss gegenüber der alten Tafel **steigen**; eine
//!    zurückgedrehte Tafel ist [`Tafelfehler::SeqZuAlt`] (kein Rückspiel
//!    alter Vertrauensstände).
//! 3. **Quorum** — gezählt werden nur **echte** Signaturen von quorumfähigen,
//!    nicht gesperrten `tafel`-Ankern der **alten** Tafel (bzw. der
//!    eingebrannten Startliste bei Genesis), und es müssen es mindestens
//!    `N_alte` sein. Die neue Tafel kann ihre eigene Schwelle nicht
//!    senkend unterschreiben — das ist der „überlebt den Gründer"-Schalter.
//!
//! §17 gilt durchgängig: aus Endung, Länge oder Nähe wird **nie** gedeutet;
//! unbekannte Kennungen und Bits sind Ablehnung, nicht Ignoranz.

use alloc::vec::Vec;
use rosslib::ed25519::{self, PublicKey, SecretKey, Signature};

use crate::Zweck;

/// Magie einer Ross-Anker-Tafel („Ross-Tafel").
const MAGIE: &[u8; 6] = b"ROSTAF";
/// Fassung des Tafelformats.
const FASSUNG: u8 = 1;
/// Domain-Marker im Signaturvorlauf: bindet die Unterschrift an **diese**
/// Art Dokument (§17: keine fremde Unterschrift wiederverwenden).
const MARKER: &[u8] = b"ROSS-ANKER-TAFEL-V1\0";

// Feste Kopf-Abstände (little-endian, wie [`rossjournal::akte`]).
const OFF_FASSUNG: usize = 6;
const OFF_SEQ: usize = 7; // seq: u64
const OFF_QUORUM: usize = 15; // quorum_n: u16
const OFF_ANZAHL: usize = 17; // eintrag_anzahl: u16
const OFF_SIGANZAHL: usize = 19; // signatur_anzahl: u16
/// Bytes des festen Tafelkopfs (6+1+8+2+2+2).
const KOEPF_LEN: usize = 21;

// Feste Eintrags-Abstände (relativ zum Eintragsanfang, je 50 Bytes).
const EINTRAG_LEN: usize = 50;
const E_OFF_SCHLUESSEL: usize = 0; // [u8; 32]
const E_OFF_ZWECK: usize = 32; // u8
const E_OFF_FLAGS: usize = 33; // u8
const E_OFF_AB: usize = 34; // u64
const E_OFF_BIS: usize = 42; // u64

/// Flag: Anker ist widerrufen — er entscheidet nichts mehr (docs/39:
/// Sperrung statt Tilgung, die Historie bleibt lesbar).
pub const FLAG_GESPERRT: u8 = 1 << 0;
/// Flag: Anker zählt zur Grundmenge M des Tafel-Quorums (nur mit Zweck
/// `tafel` wirksam).
pub const FLAG_QUORUM: u8 = 1 << 1;
/// Von dieser Fassung bekannte Flag-Bits — alles andere ist Formatfehler.
const FLAGS_BEKANNT: u8 = FLAG_GESPERRT | FLAG_QUORUM;

/// `gaeltig_bis`-Wert für „ohne Frist".
pub const BIS_OFFEN: u64 = u64::MAX;

/// Obergrenze für Einträge — eine Tafel ist hinterlegtes Vertrauen, kein
/// Register; die Kappe hält die Parse-Arbeit überschaubar und verteidigt
/// gegen Längen-Trugschluss.
pub const EINTRAEGE_MAX: usize = 64;

// Feste Signaturen-Abstände (relativ zum Signatranfang, je 66 Bytes).
const SIG_LEN: usize = 66;
const S_OFF_IDX: usize = 0; // eintrag_idx: u16
const S_OFF_SIG: usize = 2; // [u8; 64]

/// Warum eine Tafel nicht gilt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tafelfehler {
    /// Bytes sind keine wohlgeformte Tafel (fremde Magie/Fassung, Kürzung,
    /// Restbytes, unbekannte Kennung, Duplikat, widersprüchlicher Quorum).
    Format,
    /// Die `seq` ist nicht hoch genug gegen die maßgebliche Vorlage.
    SeqZuAlt { erwartet_min: u64, fand: u64 },
    /// Die Signatur an dieser Stelle ist mathematisch unecht — benannt,
    /// damit ein kaputtes Bild nicht als „zu wenige Signaturen" verpufft.
    SignaturFalsch(usize),
    /// Es gelten weniger Quorum-Unterschriften als nötig (gezählt, nötig).
    ZuWenigQuorum { gezahlt: usize, noetig: u16 },
}

/// Ein Eintrag der Tafel, geborgt aus den Originalbytes.
#[derive(Debug, Clone, Copy)]
pub struct Eintrag<'a> {
    /// Der Public Key des Ankers.
    pub schluessel: &'a [u8; 32],
    /// Wofür dieser Anker gilt (§17: Zweck ≠ Recht).
    pub zweck: Zweck,
    /// Widerrufen — entscheidet nichts mehr, bleibt aber lesbar.
    pub gesperrt: bool,
    /// Zählt zur Grundmenge M des Tafel-Quorums (nur bei Zweck `tafel`).
    pub quorumfahig: bool,
    /// Gültig ab (Behauptung — ohne echte Zeit nie geprüft, s. [`Self::ist_gueltig`]).
    pub gaeltig_ab: u64,
    /// Gültig bis ([`BIS_OFFEN`] = ohne Frist).
    pub gaeltig_bis: u64,
}

impl<'a> Eintrag<'a> {
    /// Gilt dieser Eintrag? Gesperrte gelten nie. Die Frist wird **nur**
    /// geprüft, wenn der Aufrufer eine echte Zeit mitgibt — Ross hat keine
    /// vertrauenswürdige Uhr, ein Frist-Fund ohne Zeit wäre Scheinpräzision
    /// (docs/39: Zeitstempel sind Behauptungen).
    pub fn ist_gueltig(&self, zeit: Option<u64>) -> bool {
        if self.gesperrt {
            return false;
        }
        match zeit {
            None => true,
            Some(t) => self.gaeltig_ab <= t && t < self.gaeltig_bis,
        }
    }
}

/// Eine streng geparste Tafel; alle Prüffunktionen borgen nur diese Bytes.
#[derive(Debug, Clone, Copy)]
pub struct Tafel<'a> {
    bytes: &'a [u8],
    eintrag_anzahl: usize,
    signatur_anzahl: usize,
}

fn le16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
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

fn a32(b: &[u8], off: usize) -> Option<&[u8; 32]> {
    b.get(off..off + 32)?.try_into().ok()
}

fn a64(b: &[u8], off: usize) -> Option<&[u8; 64]> {
    b.get(off..off + 64)?.try_into().ok()
}

impl<'a> Tafel<'a> {
    /// Folge-Nummer dieser Tafel (Rollschutz).
    pub fn seq(&self) -> u64 {
        le64(self.bytes, OFF_SEQ)
    }

    /// Quorum `N`: so viele gültige `tafel`-Signaturen die **nächste**
    /// Änderung dieser Tafel braucht.
    pub fn quorum(&self) -> u16 {
        le16(self.bytes, OFF_QUORUM)
    }

    /// Zahl der Einträge.
    pub fn anzahl(&self) -> usize {
        self.eintrag_anzahl
    }

    /// Eintrag `i`, falls im Rahmen.
    pub fn eintrag(&self, i: usize) -> Option<Eintrag<'a>> {
        let start = KOEPF_LEN.checked_add(i.checked_mul(EINTRAG_LEN)?)?;
        let b = self.bytes.get(start..start + EINTRAG_LEN)?;
        Some(Eintrag {
            schluessel: a32(b, E_OFF_SCHLUESSEL)?,
            zweck: Zweck::aus_u8(b[E_OFF_ZWECK])?,
            gesperrt: b[E_OFF_FLAGS] & FLAG_GESPERRT != 0,
            quorumfahig: b[E_OFF_FLAGS] & FLAG_QUORUM != 0,
            gaeltig_ab: le64(b, E_OFF_AB),
            gaeltig_bis: le64(b, E_OFF_BIS),
        })
    }

    /// Alle Einträge der Tafel.
    pub fn eintraege(&self) -> impl Iterator<Item = Eintrag<'a>> + '_ {
        (0..self.eintrag_anzahl).filter_map(move |i| self.eintrag(i))
    }

    /// Finde den Eintrag zu einem Schlüssel (höchstens einer — Duplikate
    /// weist [`lese_tafel`] als Formatfehler ab).
    pub fn findet(&self, schluessel: &[u8; 32]) -> Option<Eintrag<'a>> {
        self.eintraege().find(|e| e.schluessel == schluessel)
    }

    /// Ist `schluessel` ein gültiger Anker **für genau diesen Zweck**?
    /// (Zulassungsfrage 2 aus docs/39 — die Pforte fragt hier, nie anders.)
    pub fn gaeltiger_anker(&self, schluessel: &[u8; 32], zweck: Zweck, zeit: Option<u64>) -> bool {
        self.findet(schluessel)
            .is_some_and(|e| e.zweck == zweck && e.ist_gueltig(zeit))
    }

    /// Zahl der Grundmenge M: gültige, quorumfähige, nicht gesperrte
    /// `tafel`-Einträge.
    pub fn quorumgrundlage(&self, zeit: Option<u64>) -> usize {
        self.eintraege()
            .filter(|e| e.zweck == Zweck::Tafel && e.quorumfahig && e.ist_gueltig(zeit))
            .count()
    }

    /// Die von allen Tafel-Unterschriften gedeckte Nachricht:
    /// Marker ‖ `seq` ‖ Eintragsblock.
    fn nachricht(&self) -> Vec<u8> {
        let eintragblock = self.eintragblock();
        let mut m = Vec::with_capacity(MARKER.len() + 8 + eintragblock.len());
        m.extend_from_slice(MARKER);
        m.extend_from_slice(&self.seq().to_le_bytes());
        m.extend_from_slice(eintragblock);
        m
    }

    fn eintragblock(&self) -> &'a [u8] {
        &self.bytes[KOEPF_LEN..KOEPF_LEN + self.eintrag_anzahl * EINTRAG_LEN]
    }

    /// Unterschrift `j`: `(eintrag_idx, Signatur)`.
    pub fn signatur(&self, j: usize) -> Option<(usize, &'a [u8; 64])> {
        let start = KOEPF_LEN + self.eintrag_anzahl * EINTRAG_LEN + j.checked_mul(SIG_LEN)?;
        let b = self.bytes.get(start..start + SIG_LEN)?;
        Some((le16(b, S_OFF_IDX) as usize, a64(b, S_OFF_SIG)?))
    }

    /// Zählt die **auf der Grundlage gültigen** Unterschriften dieser Tafel:
    /// pro Signatur wird die Echtheit geprüft (unecht ⇒ Fehler, nie
    /// stiller Ausfall); gezählt wird nur, wenn der Schlüssel auf der
    /// Grundlage ein gültiger, quorumfähiger `tafel`-Anker ist.
    fn quorum_gegen(&self, grundlage: &dyn Fn(&[u8; 32]) -> bool) -> Result<usize, Tafelfehler> {
        let msg = self.nachricht();
        let mut gezahlt = 0usize;
        for j in 0..self.signatur_anzahl {
            let (idx, sig) = self.signatur(j).ok_or(Tafelfehler::Format)?;
            let e = self.eintrag(idx).ok_or(Tafelfehler::Format)?;
            if !ed25519::verify(e.schluessel, &msg, sig) {
                return Err(Tafelfehler::SignaturFalsch(j));
            }
            if grundlage(e.schluessel) {
                gezahlt += 1;
            }
        }
        Ok(gezahlt)
    }
}

/// Parst eine Tafel streng, fail-closed. Prüft **nur das Format** — ob sie
/// **gilt**, entscheiden [`genesis_pruefen`] und [`tausch_pruefen`].
pub fn lese_tafel(bytes: &[u8]) -> Result<Tafel<'_>, Tafelfehler> {
    if bytes.len() < KOEPF_LEN {
        return Err(Tafelfehler::Format);
    }
    if &bytes[0..MAGIE.len()] != MAGIE || bytes[OFF_FASSUNG] != FASSUNG {
        return Err(Tafelfehler::Format);
    }
    let eintrag_anzahl = le16(bytes, OFF_ANZAHL) as usize;
    let signatur_anzahl = le16(bytes, OFF_SIGANZAHL) as usize;
    if eintrag_anzahl == 0 || eintrag_anzahl > EINTRAEGE_MAX {
        return Err(Tafelfehler::Format);
    }
    if signatur_anzahl > eintrag_anzahl {
        return Err(Tafelfehler::Format);
    }
    // Exakte Länge: Kürzung UND Restbytes sind Ablehnung (§17: kein Deuten).
    let erwartet = (|| {
        let x = KOEPF_LEN.checked_add(eintrag_anzahl.checked_mul(EINTRAG_LEN)?)?;
        x.checked_add(signatur_anzahl.checked_mul(SIG_LEN)?)
    })();
    if erwartet.is_none_or(|e| bytes.len() != e) {
        return Err(Tafelfehler::Format);
    }
    let quorum = le16(bytes, OFF_QUORUM);
    if quorum == 0 {
        return Err(Tafelfehler::Format);
    }
    let t = Tafel {
        bytes,
        eintrag_anzahl,
        signatur_anzahl,
    };
    // Einträge: Kennungen strict, Fristen sinnvoll, Schlüssel eindeutig.
    let mut bisher: Vec<&[u8; 32]> = Vec::with_capacity(eintrag_anzahl);
    for i in 0..eintrag_anzahl {
        let start = KOEPF_LEN + i * EINTRAG_LEN;
        let b = &bytes[start..start + EINTRAG_LEN];
        if Zweck::aus_u8(b[E_OFF_ZWECK]).is_none() {
            return Err(Tafelfehler::Format);
        }
        if b[E_OFF_FLAGS] & !FLAGS_BEKANNT != 0 {
            return Err(Tafelfehler::Format);
        }
        let (ab, bis) = (le64(b, E_OFF_AB), le64(b, E_OFF_BIS));
        if bis != BIS_OFFEN && ab >= bis {
            return Err(Tafelfehler::Format);
        }
        let schl = a32(b, E_OFF_SCHLUESSEL).ok_or(Tafelfehler::Format)?;
        if bisher.contains(&schl) {
            return Err(Tafelfehler::Format);
        }
        bisher.push(schl);
    }
    // Signaturen: Ziel-Index im Rahmen, jeder Unterzeichner höchstens einmal
    // (doppelte Zählerei gibt es im Format nicht, nicht erst in der Auslegung).
    let mut idx_bisher: Vec<usize> = Vec::with_capacity(signatur_anzahl);
    for j in 0..signatur_anzahl {
        let (idx, _sig) = t.signatur(j).ok_or(Tafelfehler::Format)?;
        if idx >= eintrag_anzahl || idx_bisher.contains(&idx) {
            return Err(Tafelfehler::Format);
        }
        idx_bisher.push(idx);
    }
    // Widerspruch: N will mehr Unterschriften, als die eigene M-Grundmenge
    // je liefern kann — eine solche Tafel ist toter Briefwechsel, kein Zustand.
    if quorum as usize > t.quorumgrundlage(None) {
        return Err(Tafelfehler::Format);
    }
    Ok(t)
}

/// Genesis-Regel (docs/39): die **Starttafel** wird nicht gegen eine alte
/// Tafel getauscht, sondern gegen die beim Werden eingebrannte, kurze Liste
/// vertrauter Schlüssel mit eingebranntem Start-Quorum. Ihr `seq` muss 1
/// sein — eine „Genesis" mit Folge 42 will Vorgeschichte vorspielen.
///
/// Rückgabe: Zahl der gezählten Quorum-Unterschriften.
pub fn genesis_pruefen(
    neu: &Tafel,
    vertraut: &[PublicKey],
    start_n: u16,
    zeit: Option<u64>,
) -> Result<usize, Tafelfehler> {
    if start_n == 0 {
        return Err(Tafelfehler::Format);
    }
    if neu.seq() != 1 {
        return Err(Tafelfehler::SeqZuAlt {
            erwartet_min: 1,
            fand: neu.seq(),
        });
    }
    // Grundlage: eingebrannt vertraut, und der eigene Eintrag in der neuen
    // Tafel muss selbst ein gültiger, quorumfähiger `tafel`-Anker sein
    // (wer die Starttafel unterschreibt, steht wirksam in ihr drin).
    let grundlage = |schluessel: &[u8; 32]| -> bool {
        vertraut.contains(schluessel)
            && neu.eintraege().any(|e| {
                e.schluessel == schluessel
                    && e.zweck == Zweck::Tafel
                    && e.quorumfahig
                    && e.ist_gueltig(zeit)
            })
    };
    let gezahlt = neu.quorum_gegen(&grundlage)?;
    if gezahlt >= start_n as usize {
        Ok(gezahlt)
    } else {
        Err(Tafelfehler::ZuWenigQuorum {
            gezahlt,
            noetig: start_n,
        })
    }
}

/// Wechsel-Regel (docs/39): eine **neue** Tafel gilt nur gegen die **alte**.
/// Maßgeblich sind ausschließlich Signaturen von quorumfähigen, nicht
/// gesperrten `tafel`-Ankern der **alten** Tafel, und die Schwelle ist
/// `alt.quorum()` — die neue Tafel kann ihre eigene Schwelle nicht senkend
/// unterschreiben, und neue Schlüssel können sich nicht selbst aufnehmen.
///
/// `zeit`: echte Zeit für Fristen, sonst `None` (keine vertrauenswürdige Uhr).
/// Rückgabe: Zahl der gezählten Quorum-Unterschriften.
pub fn tausch_pruefen(neu: &Tafel, alt: &Tafel, zeit: Option<u64>) -> Result<usize, Tafelfehler> {
    let erwartet_min = alt.seq().checked_add(1).ok_or(Tafelfehler::Format)?;
    if neu.seq() < erwartet_min {
        return Err(Tafelfehler::SeqZuAlt {
            erwartet_min,
            fand: neu.seq(),
        });
    }
    let grundlage = |schluessel: &[u8; 32]| -> bool {
        alt.findet(schluessel)
            .is_some_and(|e| e.zweck == Zweck::Tafel && e.quorumfahig && e.ist_gueltig(zeit))
    };
    let gezahlt = neu.quorum_gegen(&grundlage)?;
    let noetig = alt.quorum();
    if gezahlt >= noetig as usize {
        Ok(gezahlt)
    } else {
        Err(Tafelfehler::ZuWenigQuorum { gezahlt, noetig })
    }
}

/// Bauanleitung für einen Eintrag (Werkzeug/Tests — die Tafel-Verwaltung
/// erzeugt Bytes, verwalten tut der Kernel).
#[derive(Debug, Clone, Copy)]
pub struct Eintragbau {
    /// Public Key des Ankers.
    pub schluessel: PublicKey,
    /// Wofür er gilt.
    pub zweck: Zweck,
    /// Widerrufen?
    pub gesperrt: bool,
    /// Zählt zur M-Grundmenge (nur bei Zweck `tafel` wirksam)?
    pub quorumfahig: bool,
    /// Gültig ab.
    pub ab: u64,
    /// Gültig bis ([`BIS_OFFEN`] = ohne Frist).
    pub bis: u64,
}

/// Eintrag zu einem Saamen (ohne Sperre, ohne Frist) — Praxis-Kürzel für
/// Builder und Tests.
pub fn eintrag_von(geheim: &SecretKey, zweck: Zweck, quorumfahig: bool) -> Eintragbau {
    Eintragbau {
        schluessel: ed25519::public_key(geheim),
        zweck,
        gesperrt: false,
        quorumfahig,
        ab: 0,
        bis: BIS_OFFEN,
    }
}

/// Erzeugt die Tafel-Bytes: Kopf, Einträge, dann je eine Ed25519-Signatur
/// (Marker ‖ `seq` ‖ Eintragsblock) der `unterzeichner` (Saamen, Eintrags-
/// Index). Reine Funktion — schreibt nichts (S-5).
///
/// Der Builder **prüft nicht** — er baut, was ihm aufgetragen wird; die
/// Gegenprobe ist [`lese_tafel`] (fail-closed), damit kein Erzeuger sich
/// selbst für gültig erklärt.
pub fn tafel_bauen(
    eintraege: &[Eintragbau],
    seq: u64,
    quorum: u16,
    unterzeichner: &[(&SecretKey, usize)],
) -> Vec<u8> {
    let mut b = Vec::with_capacity(KOEPF_LEN + eintraege.len() * EINTRAG_LEN);
    b.extend_from_slice(MAGIE);
    b.push(FASSUNG);
    b.extend_from_slice(&seq.to_le_bytes());
    b.extend_from_slice(&quorum.to_le_bytes());
    b.extend_from_slice(&(eintraege.len() as u16).to_le_bytes());
    b.extend_from_slice(&(unterzeichner.len() as u16).to_le_bytes());
    for e in eintraege {
        b.extend_from_slice(&e.schluessel);
        b.push(e.zweck.als_u8());
        let mut flags = 0u8;
        if e.gesperrt {
            flags |= FLAG_GESPERRT;
        }
        if e.quorumfahig {
            flags |= FLAG_QUORUM;
        }
        b.push(flags);
        b.extend_from_slice(&e.ab.to_le_bytes());
        b.extend_from_slice(&e.bis.to_le_bytes());
    }
    let mut msg = Vec::with_capacity(MARKER.len() + 8 + b.len() - KOEPF_LEN);
    msg.extend_from_slice(MARKER);
    msg.extend_from_slice(&seq.to_le_bytes());
    msg.extend_from_slice(&b[KOEPF_LEN..]);
    for (geheim, idx) in unterzeichner {
        let sig: Signature = ed25519::sign(geheim, &msg);
        b.extend_from_slice(&(*idx as u16).to_le_bytes());
        b.extend_from_slice(&sig);
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Platzhalter-Saamen für Tests — bewusst kein echtes Geheimnis.
    fn saeule(i: usize) -> SecretKey {
        let mut k = [0u8; 32];
        k[..16].copy_from_slice(b"ross-m21-tafel--");
        k[16] = b's';
        k[17] = b'0' + (i % 10) as u8;
        for (n, byte) in k[18..].iter_mut().enumerate() {
            *byte = b'a' + ((i * 7 + n) % 26) as u8;
        }
        k
    }

    /// Eine Test-Anlage: genug verschiedene Saamen, langlebig verwahrt.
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
        fn pfosten(&self, i: usize, zweck: Zweck, quorumfahig: bool) -> Eintragbau {
            eintrag_von(self.saeule(i), zweck, quorumfahig)
        }
        /// Die Start-Grundmenge: fünf quorumfähige `tafel`-Anker.
        fn fuenf_saeulen(&self) -> Vec<Eintragbau> {
            (0..5)
                .map(|i| self.pfosten(i, Zweck::Tafel, true))
                .collect()
        }
        /// Tafel-Bytes: Einträge, seq, Quorum N, Unterzeichner = Eintrags-Indizes.
        fn baue(&self, eintraege: &[Eintragbau], seq: u64, n: u16, unten: &[usize]) -> Vec<u8> {
            let u: Vec<(&SecretKey, usize)> = unten.iter().map(|&i| (self.saeule(i), i)).collect();
            tafel_bauen(eintraege, seq, n, &u)
        }
        /// Die eingebrannte Startliste: die fünf Säulen-Schlüssel.
        fn vertraut(&self) -> Vec<PublicKey> {
            (0..5)
                .map(|i| ed25519::public_key(self.saeule(i)))
                .collect()
        }
    }

    #[test]
    fn genesis_gilt_mit_drei_von_fuenf() {
        let a = Anlage::neu();
        let bytes = a.baue(&a.fuenf_saeulen(), 1, 3, &[0, 2, 4]);
        let t = lese_tafel(&bytes).expect("wohlgeformt");
        assert_eq!(t.seq(), 1);
        assert_eq!(t.quorum(), 3);
        assert_eq!(t.anzahl(), 5);
        assert_eq!(t.quorumgrundlage(None), 5);
        let k = a.vertraut();
        assert_eq!(genesis_pruefen(&t, &k, 3, None), Ok(3));
        assert!(t.gaeltiger_anker(&k[0], Zweck::Tafel, None));
        // Zweckbindung (§17): derselbe Schlüssel gilt NICHT für update.
        assert!(!t.gaeltiger_anker(&k[0], Zweck::Update, None));
    }

    #[test]
    fn zwei_von_fuenf_reichen_nicht() {
        let a = Anlage::neu();
        let bytes = a.baue(&a.fuenf_saeulen(), 1, 3, &[0, 1]);
        let t = lese_tafel(&bytes).expect("wohlgeformt");
        let k = a.vertraut();
        assert_eq!(
            genesis_pruefen(&t, &k, 3, None),
            Err(Tafelfehler::ZuWenigQuorum {
                gezahlt: 2,
                noetig: 3
            })
        );
    }

    #[test]
    fn fremder_signierer_zaehlt_nicht() {
        let a = Anlage::neu();
        // Sechs Einträge: fünf Säulen + fremder `modul`-Anker, der mitzeichnet.
        let mut eintraege = a.fuenf_saeulen();
        eintraege.push(a.pfosten(9, Zweck::Modul, false));
        let u: Vec<(&SecretKey, usize)> =
            vec![(a.saeule(0), 0), (a.saeule(1), 1), (a.saeule(9), 5)];
        let bytes = tafel_bauen(&eintraege, 1, 3, &u);
        let t = lese_tafel(&bytes).expect("wohlgeformt");
        // Die Unterschrift ist echt — aber der Schlüssel steht auf keiner Grundlage.
        let k = a.vertraut();
        assert_eq!(
            genesis_pruefen(&t, &k, 3, None),
            Err(Tafelfehler::ZuWenigQuorum {
                gezahlt: 2,
                noetig: 3
            })
        );
    }

    #[test]
    fn ruecklauf_der_seq_abgelehnt() {
        let a = Anlage::neu();
        let alt_bytes = a.baue(&a.fuenf_saeulen(), 1, 3, &[0, 2, 4]);
        let alt = lese_tafel(&alt_bytes).expect("Vorlage");
        // seq 1 statt mindestens 2 — dieselbe Tafel als „Wechsel" wiedervorgelegt.
        let neu_bytes = a.baue(&a.fuenf_saeulen(), 1, 3, &[0, 2, 4]);
        let neu = lese_tafel(&neu_bytes).expect("format");
        assert_eq!(
            tausch_pruefen(&neu, &alt, None),
            Err(Tafelfehler::SeqZuAlt {
                erwartet_min: 2,
                fand: 1
            })
        );
    }

    #[test]
    fn tausch_mit_drei_alten_gilt_und_neue_aufnimmt() {
        let a = Anlage::neu();
        let alt_bytes = a.baue(&a.fuenf_saeulen(), 1, 3, &[0, 2, 4]);
        let alt = lese_tafel(&alt_bytes).expect("Vorlage");
        // Wechsel: sechster Anker (fremdes Team, `modul`) kommt hinzu —
        // unterschreiben dürfen allein die alten Säulen.
        let mut eintraege = a.fuenf_saeulen();
        eintraege.push(a.pfosten(5, Zweck::Modul, false));
        let neu_bytes = a.baue(&eintraege, 2, 3, &[0, 2, 4]);
        let neu = lese_tafel(&neu_bytes).expect("format");
        assert_eq!(tausch_pruefen(&neu, &alt, None), Ok(3));
        let k6 = ed25519::public_key(a.saeule(5));
        assert!(neu.gaeltiger_anker(&k6, Zweck::Modul, None));
    }

    #[test]
    fn quorum_senkt_sich_nicht_selbst() {
        let a = Anlage::neu();
        let alt_bytes = a.baue(&a.fuenf_saeulen(), 1, 3, &[0, 2, 4]);
        let alt = lese_tafel(&alt_bytes).expect("Vorlage");
        // Die neue Tafel ruft N=1 aus und lässt sich nur vom Hinzukömmling
        // unterschreiben — Schwelle UND Grundlage bleiben die der ALTEN Tafel.
        let mut eintraege = a.fuenf_saeulen();
        eintraege.push(a.pfosten(5, Zweck::Tafel, true));
        let neu_bytes = a.baue(&eintraege, 2, 1, &[5]);
        let neu = lese_tafel(&neu_bytes).expect("format");
        assert_eq!(
            tausch_pruefen(&neu, &alt, None),
            Err(Tafelfehler::ZuWenigQuorum {
                gezahlt: 0,
                noetig: 3
            })
        );
    }

    #[test]
    fn gesperrter_zaehlt_nicht_mehr() {
        let a = Anlage::neu();
        // Säule 2 ist widerrufen — ihre Unterschrift ist echt, aber kraftlos.
        let mut eintraege = a.fuenf_saeulen();
        eintraege[2].gesperrt = true;
        let bytes = a.baue(&eintraege, 1, 3, &[0, 1, 2]);
        let t = lese_tafel(&bytes).expect("wohlgeformt");
        assert_eq!(t.quorumgrundlage(None), 4);
        let k = a.vertraut();
        assert!(!t.gaeltiger_anker(&k[2], Zweck::Tafel, None));
        assert_eq!(
            genesis_pruefen(&t, &k, 3, None),
            Err(Tafelfehler::ZuWenigQuorum {
                gezahlt: 2,
                noetig: 3
            })
        );
    }

    #[test]
    fn unechte_signatur_wird_benannt() {
        let a = Anlage::neu();
        // Signatur byte-weise kaputt: die Ablehnung nennt den Signaturen-
        // Grund, statt verpuffend „zu wenige Signaturen" zu melden.
        let mut bytes = a.baue(&a.fuenf_saeulen(), 1, 3, &[0, 2, 4]);
        let pos = bytes.len() - 1; // letztes Byte der letzten Signatur
        bytes[pos] ^= 0x01;
        let t = lese_tafel(&bytes).expect("Format bleibt wohlgeformt");
        let k = a.vertraut();
        assert_eq!(
            genesis_pruefen(&t, &k, 3, None),
            Err(Tafelfehler::SignaturFalsch(2))
        );
    }

    #[test]
    fn frist_prueft_nur_mit_echter_zeit() {
        let a = Anlage::neu();
        // Ross hat keine vertrauenswürdige Uhr: ohne mitgegebene Zeit
        // entscheidet allein die Zugehörigkeit, nie die Wanduhr (docs/39).
        let mut eintraege = a.fuenf_saeulen();
        eintraege[1].ab = 10;
        eintraege[1].bis = 100;
        let bytes = a.baue(&eintraege, 1, 3, &[0, 2, 4]);
        let t = lese_tafel(&bytes).expect("format");
        let k = a.vertraut();
        assert!(t.gaeltiger_anker(&k[1], Zweck::Tafel, None));
        assert!(t.gaeltiger_anker(&k[1], Zweck::Tafel, Some(50)));
        assert!(!t.gaeltiger_anker(&k[1], Zweck::Tafel, Some(200)));
    }

    #[test]
    fn format_streng_fail_closed() {
        let a = Anlage::neu();
        let gut = a.baue(&a.fuenf_saeulen(), 1, 3, &[0, 2, 4]);
        // Abschnitten.
        assert_eq!(
            lese_tafel(&gut[..gut.len() - 1]).err(),
            Some(Tafelfehler::Format)
        );
        // Restbytes.
        let mut mit_rest = gut.clone();
        mit_rest.push(0);
        assert_eq!(lese_tafel(&mit_rest).err(), Some(Tafelfehler::Format));
        // Fremde Magie.
        let mut fremd = gut.clone();
        fremd[0] = b'X';
        assert_eq!(lese_tafel(&fremd).err(), Some(Tafelfehler::Format));
        // Unbekannte Zweck-Kennung (zweiter Eintrag).
        let mut zweck = gut.clone();
        zweck[KOEPF_LEN + EINTRAG_LEN + E_OFF_ZWECK] = 9;
        assert_eq!(lese_tafel(&zweck).err(), Some(Tafelfehler::Format));
        // Unbekanntes Flag-Bit (erster Eintrag).
        let mut flags = gut.clone();
        flags[KOEPF_LEN + E_OFF_FLAGS] |= 1 << 7;
        assert_eq!(lese_tafel(&flags).err(), Some(Tafelfehler::Format));
        // Duplizierter Schlüssel (Eintrag 1 kopiert Eintrag 0).
        let mut dup = gut.clone();
        for n in 0..32 {
            dup[KOEPF_LEN + EINTRAG_LEN + n] = dup[KOEPF_LEN + n];
        }
        assert_eq!(lese_tafel(&dup).err(), Some(Tafelfehler::Format));
        // Quorum 0.
        let mut null = gut.clone();
        null[OFF_QUORUM] = 0;
        assert_eq!(lese_tafel(&null).err(), Some(Tafelfehler::Format));
    }

    #[test]
    fn doppelte_unterzeichner_und_widersprueche_im_format() {
        let a = Anlage::neu();
        // Derselbe Eintrag zweimal unterzeichnet — Format, nicht Auslegungssache.
        assert_eq!(
            lese_tafel(&a.baue(&a.fuenf_saeulen(), 1, 3, &[0, 0])).err(),
            Some(Tafelfehler::Format)
        );
        // N=4 auf nur 3 quorumfähige Säulen: toter Briefwechsel, kein Zustand.
        let drei: Vec<Eintragbau> = (0..3).map(|i| a.pfosten(i, Zweck::Tafel, true)).collect();
        assert_eq!(
            lese_tafel(&a.baue(&drei, 1, 4, &[0])).err(),
            Some(Tafelfehler::Format)
        );
        // Verdrehte Frist (ab >= bis).
        let mut frist = a.fuenf_saeulen();
        frist[1].ab = 50;
        frist[1].bis = 50;
        assert_eq!(
            lese_tafel(&a.baue(&frist, 1, 2, &[0, 1])).err(),
            Some(Tafelfehler::Format)
        );
    }
}
