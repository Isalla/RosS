//! EDID-Lesung (M5-1): der Grundblock eines Gerätes, ehrlich geprüft.
//!
//! Ein Ausgang ohne gelesenes EDID ist für Ross ein Ausgang ohne Maß —
//! darum wird der Grundblock erst geprüft (Kopf, Quersumme), ehe ein
//! Wort daraus getragen wird. Das Vorzugsmaß kommt aus der ersten
//! brauchbaren Detailed Timing; ein `0xFC`-Descriptor-Feld trägt den
//! Namen des Gerätes. Zahlen nach VESA-EDID-1.x: Detailed-Timing-Block
//! bei Byte 54, je 18 Byte; Pixelklok little-endian in 10-kHz-Einheiten
//! (Null heißt: kein Timing, sondern ein Descriptor); aktive Breite in
//! Byte 2 mit den hohen vier Bit aus Byte 4, Höhe analog Byte 5/7.

/// Länge des Grundblocks.
pub const BLOCK_LEN: usize = 128;
/// Der Kopf, den nur ein EDID-Block trägt.
pub const KOPF: [u8; 8] = [0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00];
/// Descriptor-Kennung für den Gerätenamen.
const NAME_KENNER: u8 = 0xFC;

#[derive(Debug, PartialEq, Eq)]
pub enum Fehler {
    /// Zu kurz für einen Grundblock.
    Abgeschnitten,
    /// Kopfzeile `00 FF FF FF FF FF FF 00` fehlt.
    FremderKopf,
    /// Die Quersumme über 128 Byte ist nicht Null — der Block ist Müll.
    Pruefsumme,
    /// Keine brauchbare Detailed Timing im Block (Takt Null zählt nicht).
    KeinMass,
}

/// Ein Gerätename ohne Zeiger auf den Allocator: 13 Byte Platz, echte
/// Länge, Blank am Ende ist nicht Teil des Namens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Name {
    zeichen: [u8; 13],
    laenge: usize,
}

impl Name {
    /// Aus den dreizehn Descriptor-Bytes: Randzeichen (Blank, Zeilenvorschub,
    /// Null — EDID-Polster varyieren) sind nicht Teil des Namens, innere
    /// bleiben.
    fn aus(raw: &[u8]) -> Name {
        let polster = |b: u8| b == b' ' || b == b'\n' || b == 0;
        let mut zeichen = [b' '; 13];
        let mut laenge = 0usize;
        for (i, &b) in raw.iter().take(13).enumerate() {
            zeichen[i] = b;
            if !polster(b) {
                laenge = i + 1;
            }
        }
        // Fuehrende Polster abschneiden: der Name beginnt am ersten Inhalt.
        let anfang = zeichen[..laenge]
            .iter()
            .position(|&b| !polster(b))
            .unwrap_or(0);
        let mut geputzt = [b' '; 13];
        geputzt[..laenge - anfang].copy_from_slice(&zeichen[anfang..laenge]);
        Name {
            zeichen: geputzt,
            laenge: laenge - anfang,
        }
    }

    pub fn texte(&self) -> &str {
        core::str::from_utf8(&self.zeichen[..self.laenge]).unwrap_or("")
    }
}

/// Das Gelesene: Herstellerkürzel (drei Großbuchstaben aus dem 5+5+5-
/// Feld), Vorzugsmaß, sein Punkttakt in 10-kHz-Einheiten, Gerätename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edid {
    pub hersteller: [u8; 3],
    pub breite: u16,
    pub hoehe: u16,
    pub takt_10khz: u32,
    pub name: Option<Name>,
}

/// Liest den Grundblock: Kopf, Quersumme, Hersteller, Vorzugsmaß, Name.
pub fn lesen(block: &[u8]) -> Result<Edid, Fehler> {
    if block.len() < BLOCK_LEN {
        return Err(Fehler::Abgeschnitten);
    }
    if block[..8] != KOPF {
        return Err(Fehler::FremderKopf);
    }
    if block[..BLOCK_LEN]
        .iter()
        .fold(0u8, |a, b| a.wrapping_add(*b))
        != 0
    {
        return Err(Fehler::Pruefsumme);
    }
    // Herstellerkennung: 16 Bit big-endian, drei Fünfergruppen A=1.
    let k = u16::from_be_bytes([block[8], block[9]]);
    let hersteller = [
        b'A' + ((k >> 10) & 0x1f).saturating_sub(1) as u8,
        b'A' + ((k >> 5) & 0x1f).saturating_sub(1) as u8,
        b'A' + (k & 0x1f).saturating_sub(1) as u8,
    ];
    let mut edid = Edid {
        hersteller,
        breite: 0,
        hoehe: 0,
        takt_10khz: 0,
        name: None,
    };
    // Vier Descriptor-Schlitze ab Byte 54; der erste echte Takt gewinnt,
    // ein 0xFC-Feld liefert den Namen.
    for slot in 0..4 {
        let an = 54 + slot * 18;
        let feld = &block[an..an + 18];
        let takt = u16::from_le_bytes([feld[0], feld[1]]) as u32;
        if takt == 0 {
            // Descriptor: nur die Kennung 0xFC (Bytes 2/3 = 00 00) trägt
            // einen lesbaren Namen.
            if feld[2] == 0 && feld[3] == NAME_KENNER {
                edid.name = Some(Name::aus(&feld[5..18]));
            }
            continue;
        }
        if edid.takt_10khz == 0 {
            let breite = feld[2] as u16 | (((feld[4] & 0xF0) as u16) << 4);
            let hoehe = feld[5] as u16 | (((feld[7] & 0xF0) as u16) << 4);
            if breite == 0 || hoehe == 0 {
                continue;
            }
            edid.breite = breite;
            edid.hoehe = hoehe;
            edid.takt_10khz = takt;
        }
    }
    if edid.takt_10khz == 0 {
        return Err(Fehler::KeinMass);
    }
    Ok(edid)
}

/// Setzt die Quersumme eines selbstgebauten Blocks (Prüf- und
/// Testwerkzeug — ein Gerät würde niemals so geschrieben).
pub fn pruefsumme_setzen(block: &mut [u8]) {
    let summe = block[..BLOCK_LEN - 1]
        .iter()
        .fold(0u8, |a, b| a.wrapping_add(*b));
    block[BLOCK_LEN - 1] = 0u8.wrapping_sub(summe);
}
