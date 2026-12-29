//! Der feste Journal-Datensatz (M14-1) — die atomare Kette einer Kette.
//!
//! Ein [`Satz`] ist **immer exakt [`SATZ_GROESSE`] Bytes** groß und liegt in
//! der bestehenden State-Partition als ein Slot im Ring. Er trägt:
//!
//! - [`Art`] (was ist geschehen) und [`Quelle`] (wer meldet) — als **explizite
//!   Zahlen**, nie aus Text oder Byte-Enden gedeutet (§17: wer eine Zahl nicht
//!   kennt, bekommt [`Art::Unbekannt`] und schreibt sie **unverändert** zurück);
//! - einen optionalen Zeitstempel (nur gültig, wenn das Flag gesetzt ist —
//!   sonst blind 0, kein „Sieht alt aus, ist also alt");
//! - eine Text-Botschaft bis zu einer harten Kappe [`TEXT_KAPPE`], gekürzt mit
//!   **gekennzeichnetem** Kürzungs-Flag (ein gekürzter Text ist kein „endeter");
//! - die Kette selbst: `vor` (Fort des Vorgängers) und `fort` =
//!   `SHA-256(vor ‖ Kopf ‖ text)` über genau die M13-Wurzel ([`rosslib::sha`]).
//!
//! Die Kette ist so gebaut, dass sie **ohne den Rest** prüfbar ist: wer einen
//! alten Satz um ein Bit ändert, dessen `fort` stimmt nicht mehr mit dem
//! gespeicherten — die Vorwärtsprüfung nennt die Folge-Nummer der Bruchstelle.

use rosslib::sha::sha256;

/// Zahl der Bytes, die ein Satz **immer** belegt (Ring-Slot-Größe).
///
/// Aufgebaut aus: 26 Bytes Kopf + [`TEXT_KAPPE`] Bytes Text + 32 Bytes `vor`
/// = 224 Bytes Inhalt (das ist der gehashte Teil) + 32 Bytes `fort`.
pub const SATZ_GROESSE: usize = 256;

/// Harte Kappe für den Botschaftstext eines Satzes (Bytes). Ein längerer Text
/// wird **gekürzt und als gekürzt gekennzeichnet** — nie still verkürzt, nie
/// „endet" irgendwo mitten im UTF-8.
pub const TEXT_KAPPE: usize = 166;

/// Breite des Ketten-Digests: SHA-256 = 32 Bytes (M13).
pub const DIGEST: usize = 32;

/// Aktuelle Formatversion eines Satzes. Ein Satz mit anderer Version ist ein
/// Lese-Fehler, kein Ratetext (§17).
pub const VERSION: u8 = 1;

/// Der Anker am Anfang aller Ketten: `SHA-256(b"ROSS-JOURNAL-GENESIS-v1")`.
///
/// Der erste Satz einer Kette trägt diesen Wert in `vor`. Die Genesis ist
/// wohlbekannt, aber **nicht der Schlüssel** — sie ist der Startpunkt, den ein
/// geänderter erster Satz sichtbar verrät (sein `vor` wäre nicht mehr dieser).
pub fn genesis_vor() -> [u8; DIGEST] {
    sha256(b"ROSS-JOURNAL-GENESIS-v1")
}

// ——— Offsets innerhalb des gehashten Inhalts (Little-Endian-Felder) ———
const OFF_VERSION: usize = 0;
const OFF_FLAGS: usize = 1;
const OFF_ART: usize = 2;
const OFF_QUELLE: usize = 4;
const OFF_SEQ: usize = 6;
const OFF_ZEIT: usize = 14;
const OFF_TEXT_LEN: usize = 22;
const OFF_RESERVED: usize = 24;
const OFF_VOR: usize = 26;
const OFF_TEXT: usize = 58;
/// Länge des gehashten Inhalts = Kopf + `vor` + Text (ohne `fort`).
const INHALT_GROESSE: usize = OFF_TEXT + TEXT_KAPPE; // 58 + 166 = 224
const OFF_FORT: usize = INHALT_GROESSE; // 224; +32 = 256

// ——— Flag-Bits ———
/// Der Zeitstempel ist gültig gesetzt (sonst ist `zeit` Blindwert 0).
pub const FLAG_HAT_ZEIT: u8 = 1 << 0;
/// Der Text wurde an [`TEXT_KAPPE`] gekürzt — das Ende ist **künstlich**, kein
/// natürlicher Textabschluss (§17: nicht aus der Länge auf das Ende schließen).
pub const FLAG_GEKURZT: u8 = 1 << 1;

/// Was geschehen ist — ein **expliziter** Code. Unbekannte Zahlen laufen als
/// [`Art::Unbekannt`] unverändert mit; nichts wird aus Kontext gedeutet (§17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Art {
    /// Systemstart / Epoch-Anfang (der Zähler setzt nicht still).
    Systemstart,
    /// V1: eine Paket-Signatur wurde abgewiesen (ungültig / kein Verlag).
    SignaturAbgewiesen,
    /// V3: Start aus fremder Quelle verweigert (M15-Pforte).
    FremdeQuelle,
    /// V7: EPT-Verletzung eines Gastes (`rosshyp::ept`).
    EptVerletzung,
    /// S-2/S-6: Ransomware-/Lösch-Muster erkannt (M16).
    LoeschMuster,
    /// S-6: Das Köderfeld hat gesprochen (M16-2) — Lockvogel gelegt oder
    /// angetroffen, Tarpit gehemmt; jede Köder-Aktion bleibt so benannt.
    KoederTreffer,
    /// M16-3/V8: der Muster-Report hat aus mehreren Fund-Gruppen eine
    /// Anomalie erkannt und eine Karte gemalt — der Report selbst ist ein
    /// Ereignis (S-3), er zählt in [`crate::muster`] jedoch **nie** als
    /// Fund mit (kein Eigenfeuer).
    Musterbericht,
    /// Das Journal selbst meldet Not: Partition voll / unkalzbar, Ereignis nur
    /// flüchtig gemeldet (fail-closed, nie stummer Verlust).
    JournalNot,
    /// M21-2: eine Anker-Tafel hat gewechselt **oder** ein Wechsel/Stand wurde
    /// benannt abgelehnt — jede Vertrauensänderung und jeder Fehlweg dazu
    /// bleibt spürbar (S-3, docs/39).
    TafelWechsel,
    /// Alles Übrige, bewusst als solcher benannt.
    Sonstiges,
    /// Ein Code, den diese Version nicht kennt — unverändert aufbewahrt.
    Unbekannt(u16),
}

impl Art {
    /// Der stabile Zahlenwert dieser Art (für die Scheibe).
    pub const fn zahl(self) -> u16 {
        match self {
            Art::Systemstart => 0,
            Art::SignaturAbgewiesen => 1,
            Art::FremdeQuelle => 2,
            Art::EptVerletzung => 3,
            Art::LoeschMuster => 4,
            Art::JournalNot => 5,
            Art::Sonstiges => 6,
            Art::TafelWechsel => 7,
            Art::KoederTreffer => 8,
            Art::Musterbericht => 9,
            Art::Unbekannt(c) => c,
        }
    }

    /// Dekodiert einen Zahlenwert. Ein unbekannter Code wird **nicht** geraten,
    /// sondern als [`Art::Unbekannt`] aufbewahrt (§17).
    pub const fn von_zahl(c: u16) -> Art {
        match c {
            0 => Art::Systemstart,
            1 => Art::SignaturAbgewiesen,
            2 => Art::FremdeQuelle,
            3 => Art::EptVerletzung,
            4 => Art::LoeschMuster,
            5 => Art::JournalNot,
            6 => Art::Sonstiges,
            7 => Art::TafelWechsel,
            8 => Art::KoederTreffer,
            9 => Art::Musterbericht,
            o => Art::Unbekannt(o),
        }
    }
}

/// Wer meldet — ebenfalls ein **expliziter** Code, gleiche Regel wie [`Art`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quelle {
    Kern,
    RossModul,
    RossPaket,
    Rosshyp,
    RossDisplay,
    RossNet,
    RossBlk,
    RossJournal,
    /// M21-2: die Anker-Tafel und ihre Pforte (`rossanker` im Kernel).
    RossAnker,
    /// Ein Quellcode, den diese Version nicht kennt — unverändert aufbewahrt.
    Unbekannt(u16),
}

impl Quelle {
    pub const fn zahl(self) -> u16 {
        match self {
            Quelle::Kern => 0,
            Quelle::RossModul => 1,
            Quelle::RossPaket => 2,
            Quelle::Rosshyp => 3,
            Quelle::RossDisplay => 4,
            Quelle::RossNet => 5,
            Quelle::RossBlk => 6,
            Quelle::RossJournal => 7,
            Quelle::RossAnker => 8,
            Quelle::Unbekannt(c) => c,
        }
    }

    pub const fn von_zahl(c: u16) -> Quelle {
        match c {
            0 => Quelle::Kern,
            1 => Quelle::RossModul,
            2 => Quelle::RossPaket,
            3 => Quelle::Rosshyp,
            4 => Quelle::RossDisplay,
            5 => Quelle::RossNet,
            6 => Quelle::RossBlk,
            7 => Quelle::RossJournal,
            8 => Quelle::RossAnker,
            o => Quelle::Unbekannt(o),
        }
    }
}

/// Ein Journal-Datensatz nach dem Einhängen in die Kette.
///
/// `fort` ist **abgeleitet**, nicht gesetzt: er ist `SHA-256` über den Inhalt
/// (`vor ‖ Kopf ‖ text`). [`Satz::fort`] liefert ihn; [`Satz::serialisieren`]
/// schreibt ihn ans Ende. Man baut einen Satz nie von Hand mit falschem `fort`,
/// sondern hängt ihn über [`crate::Journal`] an oder liest ihn über
/// [`Satz::lesen`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Satz {
    /// Position in der Kette, beginnend bei 0; wächst streng monoton.
    pub seq: u64,
    /// Was geschehen ist.
    pub art: Art,
    /// Wer es meldet.
    pub quelle: Quelle,
    /// Zeitstempel; **nur** gültig, wenn `hat_zeit` gesetzt ist.
    pub zeit: u64,
    /// Zeitstempel liegt wirklich vor (sonst ist `zeit` Blindwert 0).
    pub hat_zeit: bool,
    /// Fort des Vorgängers; beim ersten Satz die Genesis ([`genesis_vor`]).
    pub vor: [u8; DIGEST],
    /// Der Botschaftstext, rechts mit Nullen aufgefüllt; die nutzbare Länge ist
    /// `text_len`.
    text: [u8; TEXT_KAPPE],
    /// Genutzte Textlänge (`≤ TEXT_KAPPE`).
    text_len: u16,
    /// Der Text war länger als die Kappe und wurde gekürzt.
    pub gekuerzt: bool,
    /// Der **gespeicherte** Fort, wie er auf der Scheibe steht. Bei einem
    /// frisch angehängten Satz gleich [`Satz::fort`]; nachträglich verändert
    /// (Bit-Kipp) weicht die Ableitung davon ab — genau das zeigt die Kette.
    pub(crate) fort_gespeichert: [u8; DIGEST],
}

impl Satz {
    /// Baut einen Satz mit frischem Inhalt und **berechnet** dessen `fort` aus
    /// `vor` und den Feldern. `text` wird an [`TEXT_KAPPE`] gekürzt (mit Flag).
    pub fn neu(
        seq: u64,
        art: Art,
        quelle: Quelle,
        vor: [u8; DIGEST],
        text: &[u8],
        zeit: Option<u64>,
    ) -> Satz {
        let mut f = [0u8; TEXT_KAPPE];
        let n = core::cmp::min(text.len(), TEXT_KAPPE);
        f[..n].copy_from_slice(&text[..n]);
        let mut s = Satz {
            seq,
            art,
            quelle,
            zeit: zeit.unwrap_or(0),
            hat_zeit: zeit.is_some(),
            vor,
            text: f,
            text_len: n as u16,
            gekuerzt: text.len() > TEXT_KAPPE,
            fort_gespeichert: [0u8; DIGEST],
        };
        // Der gespeicherte Fort ist die Ableitung — frisch angehängt sind sie
        // gleich; später kann eine Scheibenänderung sie auseinanderbringen.
        s.fort_gespeichert = s.berechne_fort();
        s
    }

    /// Der **wahre, abgeleitete** Fort dieses Satzes: `SHA-256(vor ‖ Kopf ‖
    /// text)`, stets aus dem aktuellen Inhalt neu berechnet.
    pub fn fort(&self) -> [u8; DIGEST] {
        self.berechne_fort()
    }

    /// Baut den gehashten Inhalt (224 Bytes): Kopf, `vor`, Text. Hängt **nicht**
    /// `fort` an — der ist gerade das Ergebnis.
    fn inhalt(&self) -> [u8; INHALT_GROESSE] {
        let mut b = [0u8; INHALT_GROESSE];
        b[OFF_VERSION] = VERSION;
        let mut flags = 0u8;
        if self.hat_zeit {
            flags |= FLAG_HAT_ZEIT;
        }
        if self.gekuerzt {
            flags |= FLAG_GEKURZT;
        }
        b[OFF_FLAGS] = flags;
        b[OFF_ART..OFF_ART + 2].copy_from_slice(&self.art.zahl().to_le_bytes());
        b[OFF_QUELLE..OFF_QUELLE + 2].copy_from_slice(&self.quelle.zahl().to_le_bytes());
        b[OFF_SEQ..OFF_SEQ + 8].copy_from_slice(&self.seq.to_le_bytes());
        b[OFF_ZEIT..OFF_ZEIT + 8].copy_from_slice(&self.zeit.to_le_bytes());
        b[OFF_TEXT_LEN..OFF_TEXT_LEN + 2].copy_from_slice(&self.text_len.to_le_bytes());
        // OFF_RESERVED..+2 bleibt 0 (bewusst reserviert, kein Ratefeld).
        b[OFF_VOR..OFF_VOR + DIGEST].copy_from_slice(&self.vor);
        b[OFF_TEXT..OFF_TEXT + TEXT_KAPPE].copy_from_slice(&self.text);
        b
    }

    fn berechne_fort(&self) -> [u8; DIGEST] {
        sha256(&self.inhalt())
    }

    /// Der nutzbare Text dieses Satzes (nur `text_len` Bytes, kein Auffüll-Null).
    pub fn text(&self) -> &[u8] {
        &self.text[..self.text_len as usize]
    }

    /// Schreibt den vollständigen, 256-Byte-Slot: Inhalt + **gespeicherter**
    /// Fort. Bei einem heilen Satz ist das die Ableitung; bei einem später
    /// veränderten Satz bleibt der alte Scheibenwert stehen und verrät den Bruch.
    pub fn serialisieren(&self) -> [u8; SATZ_GROESSE] {
        let mut out = [0u8; SATZ_GROESSE];
        let inhalt = self.inhalt();
        out[..INHALT_GROESSE].copy_from_slice(&inhalt);
        out[OFF_FORT..OFF_FORT + DIGEST].copy_from_slice(&self.fort_gespeichert);
        out
    }

    /// Liest einen 256-Byte-Slot zurück. Gibt `None` bei falscher Version oder
    /// unrealistischer Textlänge — ein fremder Slot wird **nicht** gedeutet
    /// (§17), er ist einfach kein Satz.
    pub fn lesen(bytes: &[u8]) -> Option<Satz> {
        if bytes.len() != SATZ_GROESSE {
            return None;
        }
        if bytes[OFF_VERSION] != VERSION {
            return None;
        }
        // Reservierte Bytes müssen 0 sein — ein gesetztes Reserved-Feld ist eine
        // unbekannte Erweiterung, kein Feld, das wir deuten (§17).
        if bytes[OFF_RESERVED] != 0 || bytes[OFF_RESERVED + 1] != 0 {
            return None;
        }
        let text_len = u16::from_le_bytes([bytes[OFF_TEXT_LEN], bytes[OFF_TEXT_LEN + 1]]);
        if text_len as usize > TEXT_KAPPE {
            return None;
        }
        let flags = bytes[OFF_FLAGS];
        // Reservierte Bits müssen 0 sein — ein Satz mit gesetztem Reserved-Bit
        // ist eine unbekannte Version, nicht etwas, das wir raten.
        let bekannte_flags = FLAG_HAT_ZEIT | FLAG_GEKURZT;
        if flags & !bekannte_flags != 0 {
            return None;
        }
        let art = Art::von_zahl(u16::from_le_bytes([bytes[OFF_ART], bytes[OFF_ART + 1]]));
        let quelle = Quelle::von_zahl(u16::from_le_bytes([
            bytes[OFF_QUELLE],
            bytes[OFF_QUELLE + 1],
        ]));
        let mut zeit = [0u8; 8];
        zeit.copy_from_slice(&bytes[OFF_ZEIT..OFF_ZEIT + 8]);
        let mut seq = [0u8; 8];
        seq.copy_from_slice(&bytes[OFF_SEQ..OFF_SEQ + 8]);
        let mut vor = [0u8; DIGEST];
        vor.copy_from_slice(&bytes[OFF_VOR..OFF_VOR + DIGEST]);
        let mut text = [0u8; TEXT_KAPPE];
        text.copy_from_slice(&bytes[OFF_TEXT..OFF_TEXT + TEXT_KAPPE]);
        let mut fort_gespeichert = [0u8; DIGEST];
        fort_gespeichert.copy_from_slice(&bytes[OFF_FORT..OFF_FORT + DIGEST]);

        // Wir bauen den Satz und bewahren den **gespeicherten** Fort, wie er auf
        // der Scheibe steht. Passt die Ableitung nicht dazu (Bit-Kipp im Text,
        // fremder Inhalt bei altem Fort), meldet das die Vorwärtsprüfung als
        // Bruchstelle — lesbar bleibt der Satz trotzdem.
        let mut s = Satz {
            seq: u64::from_le_bytes(seq),
            art,
            quelle,
            zeit: u64::from_le_bytes(zeit),
            hat_zeit: flags & FLAG_HAT_ZEIT != 0,
            vor,
            text,
            text_len,
            gekuerzt: flags & FLAG_GEKURZT != 0,
            fort_gespeichert,
        };
        // Auffüll-Nullen hinter text_len sind kein Inhalt — auf 0 normalisieren.
        for b in &mut s.text[s.text_len as usize..] {
            *b = 0;
        }
        Some(s)
    }

    /// Prüft, ob der **gespeicherte** Fort zum (rekonstruierten) Inhalt passt.
    /// `false` bedeutet: dieser Satz wurde nachträglich verändert (Bit-Kipp,
    /// Textaustausch, Kopf-Fälschung) — die Kette reißt genau hier.
    pub fn ist_unversehrt(&self) -> bool {
        self.fort() == self.fort_gespeichert
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn satz() -> Satz {
        Satz::neu(
            0,
            Art::Systemstart,
            Quelle::Kern,
            genesis_vor(),
            b"erster Hochlauf",
            Some(1000),
        )
    }

    #[test]
    fn groessen_stimmen() {
        // 224 Inhalt + 32 fort = 256; Textkappe geht exakt auf.
        assert_eq!(INHALT_GROESSE + DIGEST, SATZ_GROESSE);
        assert_eq!(SATZ_GROESSE, 256);
        assert_eq!(OFF_TEXT + TEXT_KAPPE, INHALT_GROESSE);
    }

    #[test]
    fn fort_haengt_am_inhalt() {
        let s = satz();
        // Identischer Inhalt ⇒ identischer Fort.
        assert_eq!(s.fort(), satz().fort());
        // Andere Zeit ⇒ anderer Fort.
        let s2 = Satz::neu(
            0,
            Art::Systemstart,
            Quelle::Kern,
            genesis_vor(),
            b"erster Hochlauf",
            Some(1001),
        );
        assert_ne!(s.fort(), s2.fort());
    }

    #[test]
    fn rundlauf_serialisieren_lesen() {
        let s = satz();
        let bytes = s.serialisieren();
        let r = Satz::lesen(&bytes).expect("selbstgeschriebener Satz liest sich");
        assert_eq!(s.seq, r.seq);
        assert_eq!(s.art, r.art);
        assert_eq!(s.quelle, r.quelle);
        assert_eq!(s.zeit, r.zeit);
        assert_eq!(s.vor, r.vor);
        assert_eq!(s.text(), r.text());
        assert!(r.ist_unversehrt());
    }

    #[test]
    fn textkappe_kuerzt_mit_flag() {
        let lang = [b'x'; TEXT_KAPPE + 40];
        let s = Satz::neu(0, Art::Sonstiges, Quelle::Kern, genesis_vor(), &lang, None);
        assert_eq!(s.text().len(), TEXT_KAPPE);
        assert!(s.gekuerzt);
        assert!(!s.hat_zeit);
        let r = Satz::lesen(&s.serialisieren()).unwrap();
        assert!(
            r.gekuerzt,
            "Kürzung muss überlebt haben, nicht aus Länge geraten werden"
        );
    }

    #[test]
    fn unbekannter_art_laeuft_mit() {
        let s = Satz::neu(
            0,
            Art::Unbekannt(4242),
            Quelle::Unbekannt(77),
            genesis_vor(),
            b"x",
            None,
        );
        let r = Satz::lesen(&s.serialisieren()).unwrap();
        assert_eq!(r.art, Art::Unbekannt(4242));
        assert_eq!(r.quelle, Quelle::Unbekannt(77));
    }

    #[test]
    fn bit_flip_erkannt_() {
        let s = satz();
        let mut bytes = s.serialisieren();
        // Ein Bit in einem alten Textfeld kippen, fort unangetastet lassen.
        bytes[OFF_TEXT] ^= 0x01;
        let r = Satz::lesen(&bytes).expect("liest noch als Satz");
        assert!(
            !r.ist_unversehrt(),
            "veränderter Inhalt muss Fort-Bruch zeigen"
        );
    }

    #[test]
    fn falsche_version_und_laenge_abgelehnt() {
        let mut bytes = satz().serialisieren();
        bytes[OFF_VERSION] = 99;
        assert!(
            Satz::lesen(&bytes).is_none(),
            "fremde Version wird nicht gedeutet"
        );

        let mut bytes2 = satz().serialisieren();
        bytes2[OFF_TEXT_LEN..OFF_TEXT_LEN + 2].copy_from_slice(&999u16.to_le_bytes());
        assert!(
            Satz::lesen(&bytes2).is_none(),
            "unrealistische Textlänge ist kein Satz"
        );

        // Falsche Länge überhaupt.
        assert!(Satz::lesen(&[0u8; 32]).is_none());
    }
}
