//! Intra-Frame-Decoder für die MJPEG-Teilmenge (M3-6).
//!
//! Was hier steht, ist bewusst eng: Baseline sequentiell (SOF0/SOF1),
//! 8 Bit, ein Scan, genau drei Kanäle mit Abtastung 1×1 (4:4:4), ohne
//! Neustarts. Der eigene Schreibpartner `scripts/mkmjpeg.py` erzeugt
//! genau diese Teilmenge; alles andere lehnt [`dekodieren`] mit
//! benanntem [`Fehler`] ab — ein Bild zu raten ist kein Decoder.
//!
//! Die Mathematik ist selbst gebaut: kanonische Huffman-Tafeln nach Art
//! des Referenzdecoders (mincode/maxcode/valptr), IDCT als Doppelsumme
//! mit einer per Taylor-Reihe berechneten Cosinus-Tafel. Lang, aber
//! ohne `unsafe`, ohne Fremdcode und ohne libm.

use alloc::vec;
use alloc::vec::Vec;

/// Obergrenze für Breite und Höhe — ein Bild darf keinen Puffer sprengen.
pub const GRENZE_KANTE: u16 = 2048;
/// Obergrenze für die Gesamtzahl der Pixel (grenzt Ebenen und Rechenarbeit).
pub const GRENZE_PIXEL: usize = 1 << 20;

/// Ein dekodiertes Bild: RGB, drei Byte je Pixel, Zeile für Zeile.
#[derive(Debug)]
pub struct Bild {
    /// Breite in Pixeln.
    pub breite: u16,
    /// Höhe in Pixeln.
    pub hoehe: u16,
    /// `breite * hoehe * 3` Bytes: r, g, b je Pixel.
    pub rgb: Vec<u8>,
}

impl Bild {
    /// Der Farbwert eines Pixels; außerhalb des Bildes Schwarz.
    pub fn pixel(&self, x: u16, y: u16) -> (u8, u8, u8) {
        if x >= self.breite || y >= self.hoehe {
            return (0, 0, 0);
        }
        let o = (usize::from(y) * usize::from(self.breite) + usize::from(x)) * 3;
        (self.rgb[o], self.rgb[o + 1], self.rgb[o + 2])
    }

    /// Mittlere Kanalabweichung zweier Bilder gleicher Größe — der
    /// Bewegungsnachweis: zwei Rahmen eines Films unterscheiden sich.
    pub fn unterschied(&self, other: &Bild) -> Option<u64> {
        if self.breite != other.breite || self.hoehe != other.hoehe {
            return None;
        }
        let summe: u64 = self
            .rgb
            .iter()
            .zip(other.rgb.iter())
            .map(|(&a, &b)| u64::from(a.abs_diff(b)))
            .sum();
        let n = (self.rgb.len() as u64).max(1);
        Some(summe / n)
    }
}

/// Jede Ablehnung nennt Grund und Art — niemals nur „ungültig“.
#[derive(Debug, PartialEq, Eq)]
pub enum Fehler {
    /// Die Datei beginnt nicht mit der SOI-Marke.
    KeineSoi,
    /// Der Strom bricht mitten in Marke, Tabelle oder Daten ab.
    Abgeschnitten,
    /// Ein Fremdbyte steht zwischen den Marken.
    Marke(u8),
    /// Eigenschaften, die diese Teilmenge nicht deckt (mit Grund).
    Profil(&'static str),
    /// DQT/DHT widersprechen sich oder ihrem Alphabet (mit Grund).
    Tabelle(&'static str),
    /// Ein Huffman-Wort ist länger als 16 Bit oder zeigt ins Leere.
    Huffman,
    /// Ein Block widerspricht: Lauf über Blockende, Symbol außer Rang.
    Block(&'static str),
    /// Vor den erwarteten Blöcken kam das Ende des Datenstroms.
    DatenStromEnde,
    /// Bild zu groß für die Grenzen dieses Decoders.
    ZuGross,
}

impl core::fmt::Display for Fehler {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Fehler::KeineSoi => f.write_str("keine SOI-Marke am Anfang"),
            Fehler::Abgeschnitten => f.write_str("Strom bricht ab"),
            Fehler::Marke(b) => write!(f, "fremdes Byte {b:#04x} zwischen Marken"),
            Fehler::Profil(s) => write!(f, "Profil: {s}"),
            Fehler::Tabelle(s) => write!(f, "Tabelle: {s}"),
            Fehler::Huffman => f.write_str("Huffman-Wort ungueltig"),
            Fehler::Block(s) => write!(f, "Block: {s}"),
            Fehler::DatenStromEnde => f.write_str("Datenstrom endet zu frueh"),
            Fehler::ZuGross => f.write_str("Bild ueber der Groessengrenze"),
        }
    }
}

/// ZigZag-Reihenfolge (ITU-T.81 Anhang F): natuerliche Stelle des
/// i-ten Schritts der Folge.
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

// ------------------------------------------------------------------ Cosinus
// no_std kennt keine libm-Funktionen. Der Cosinus entsteht aus einer
// Taylor-Reihe nach exaktem Quadrantenfalten — auf f64 genau genug,
// dass die IDCT-Pixel weit unter einem Halbtreffchen bleiben.

const PI: f64 = core::f64::consts::PI;

fn cos(x: f64) -> f64 {
    // Auf [0, 2π) holen; `rem` ist Kern-Operation, kein libm.
    let tau = 2.0 * PI;
    let mut x = x % tau;
    if x < 0.0 {
        x += tau;
    }
    if x <= PI / 2.0 {
        taylor(x)
    } else if x < 3.0 * PI / 2.0 {
        -taylor(PI - x)
    } else {
        taylor(tau - x)
    }
}

fn taylor(x: f64) -> f64 {
    // cos(x) = Σ (-1)^k x^(2k)/(2k)! — für |x| ≤ π/2 nach acht Gliedern
    // unter 1e-12 Rest; jedes Glied folgt aus seinem Vorgänger.
    let x2 = x * x;
    let mut glied = 1.0;
    let mut summe = 1.0;
    for k in 1..8 {
        glied *= -x2 / ((2 * k - 1) as f64 * (2 * k) as f64);
        summe += glied;
    }
    summe
}

/// COS[u * 8 + x] = cos((2x+1)·u·π/16); die 64 Werte der IDCT-Kerne.
fn cosinus_tafel() -> [f64; 64] {
    let mut t = [0.0f64; 64];
    for u in 0..8 {
        for x in 0..8 {
            t[u * 8 + x] = cos((2 * x + 1) as f64 * u as f64 * PI / 16.0);
        }
    }
    t
}

// ------------------------------------------------------------------ Huffman

/// Kanonische Huffman-Tafel (mincode/maxcode/valptr wie im Referenz-
/// decoder): Dekodieren kostet nur Bit-Schritte, keine Suche.
struct HuffTab {
    mincode: [i32; 17],
    maxcode: [i32; 17],
    valptr: [i32; 17],
    vals: Vec<u8>,
}

impl HuffTab {
    /// Tafel aus BITS + HUFFVAL; prüft Menge und Alphabet mit.
    fn aus_bits(bits: &[u8], werte: &[u8], ac: bool) -> Result<HuffTab, Fehler> {
        if bits.len() != 16 {
            return Err(Fehler::Tabelle("Bits-Feld zu kurz"));
        }
        let gesamt: usize = bits.iter().map(|&b| b as usize).sum();
        if gesamt != werte.len() {
            return Err(Fehler::Tabelle("BITS und HUFFVAL verschieden"));
        }
        if gesamt < 1 {
            return Err(Fehler::Tabelle("Tafel ohne Woerter"));
        }
        if gesamt > 256 {
            return Err(Fehler::Tabelle("ueber 256 Woerter"));
        }
        if ac {
            for &s in werte {
                let k = s & 15;
                if s != 0x00 && s != 0xF0 && k == 0 {
                    return Err(Fehler::Tabelle("AC-Symbol ohne Kategorie"));
                }
                if k > 10 {
                    return Err(Fehler::Tabelle("AC-Symbol ausserhalb"));
                }
            }
        } else {
            for &s in werte {
                if s > 11 {
                    return Err(Fehler::Tabelle("DC-Kategorie ueber 11"));
                }
            }
        }
        let mut tab = HuffTab {
            mincode: [-1; 17],
            maxcode: [-1; 17],
            valptr: [-1; 17],
            vals: werte.to_vec(),
        };
        let mut code: i32 = 0;
        let mut idx = 0usize;
        for laenge in 1..=16 {
            let anzahl = bits[laenge - 1] as usize;
            if anzahl > 0 {
                tab.mincode[laenge] = code;
                tab.valptr[laenge] = idx as i32;
                tab.maxcode[laenge] = code + anzahl as i32 - 1;
            }
            idx += anzahl;
            code += anzahl as i32;
            // Ein Wort darf nie länger als 16 Bit werden: wer über die
            // letzte Länge hinauswächst, hat eine kaputte Tafel.
            if laenge == 16 && code > 65536 {
                return Err(Fehler::Tabelle("Wort laenger als 16 Bit"));
            }
            code <<= 1;
        }
        Ok(tab)
    }

    fn symbol(&self, leser: &mut Leser<'_>) -> Result<u8, Fehler> {
        let mut code: i32 = 0;
        for laenge in 1..=16 {
            code = (code << 1) | leser.bit()? as i32;
            if self.maxcode[laenge] >= 0 && code <= self.maxcode[laenge] {
                let idx = (self.valptr[laenge] + (code - self.mincode[laenge])) as usize;
                return self.vals.get(idx).copied().ok_or(Fehler::Huffman);
            }
        }
        Err(Fehler::Huffman)
    }
}

// ------------------------------------------------------------------ Leser

/// Bit-Leser über dem entropy-codierten Datenstrom: löst das Füllbyte
/// 0xFF00 auf und meldet jede echte Marke mitten im Strom als Abbruch.
struct Leser<'a> {
    daten: &'a [u8],
    pos: usize,
    vorrat: u32,
    bits: u32,
}

impl<'a> Leser<'a> {
    fn neu(daten: &'a [u8], pos: usize) -> Leser<'a> {
        Leser {
            daten,
            pos,
            vorrat: 0,
            bits: 0,
        }
    }

    fn bit(&mut self) -> Result<u32, Fehler> {
        if self.bits == 0 {
            self.holen()?;
        }
        self.bits -= 1;
        Ok((self.vorrat >> self.bits) & 1)
    }

    /// n Bit als Betrag.
    fn wert(&mut self, n: u32) -> Result<u32, Fehler> {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | self.bit()?;
        }
        Ok(v)
    }

    /// extend (ITU-T.81 F.2.2.3): Werte der Kategorie k, negative als
    /// Einerkomplement des gelesenen Betrags.
    fn erweitere(&mut self, kategorie: u32) -> Result<i32, Fehler> {
        if kategorie == 0 {
            return Ok(0);
        }
        let v = self.wert(kategorie)?;
        if v < (1u32 << (kategorie - 1)) {
            Ok(v as i32 - (1i32 << kategorie) + 1)
        } else {
            Ok(v as i32)
        }
    }

    fn holen(&mut self) -> Result<(), Fehler> {
        if self.pos >= self.daten.len() {
            return Err(Fehler::Abgeschnitten);
        }
        let b = self.daten[self.pos];
        self.pos += 1;
        if b == 0xFF {
            if self.pos >= self.daten.len() {
                return Err(Fehler::Abgeschnitten);
            }
            let n = self.daten[self.pos];
            if n != 0x00 {
                // Echte Marke mitten im Strom: hier ist das Bild zu Ende.
                return Err(match n {
                    0xD0..=0xD7 => Fehler::Profil("Neustartmarke im Datenstrom"),
                    _ => Fehler::DatenStromEnde,
                });
            }
            self.pos += 1;
            self.vorrat = 0;
        } else {
            self.vorrat = u32::from(b);
        }
        self.bits = 8;
        Ok(())
    }
}

// ------------------------------------------------------------------ Kopf

/// Ein Kanal aus dem SOF: Ebene (0=Y,1=Cb,2=Cr) und Quantisierungsnummer.
#[derive(Clone, Copy)]
struct Kanal {
    ebene: usize,
    q: usize,
}

struct Sof {
    breite: u16,
    hoehe: u16,
    /// Kanäle in SOF-Reihenfolge.
    kanale: [Kanal; 3],
}

/// Ein Feld Quantisierungswerte, in ZigZag-Reihenfolge (wie im DQT).
type QFeld = [u16; 64];

/// Der Scan (SOS): Reihenfolge der Ebenen und ihre Tafelnummern.
struct Sos {
    reihenfolge: [usize; 3],
    dc: [usize; 3],
    ac: [usize; 3],
}

fn zwei(daten: &[u8], pos: &mut usize) -> Result<u16, Fehler> {
    if *pos + 2 > daten.len() {
        return Err(Fehler::Abgeschnitten);
    }
    let v = (u16::from(daten[*pos]) << 8) | u16::from(daten[*pos + 1]);
    *pos += 2;
    Ok(v)
}

/// Segmentgrenze aus Längenfeld: Ende absolut, nie hinter dem Strom.
fn segment_ende(daten: &[u8], pos: &mut usize) -> Result<usize, Fehler> {
    let laenge = usize::from(zwei(daten, pos)?);
    if laenge < 2 {
        return Err(Fehler::Tabelle("Laengensfeld zu klein"));
    }
    let ende = pos.checked_add(laenge - 2).ok_or(Fehler::ZuGross)?;
    if ende > daten.len() {
        return Err(Fehler::Abgeschnitten);
    }
    Ok(ende)
}

fn sof0(daten: &[u8], pos: &mut usize) -> Result<Sof, Fehler> {
    let ende = segment_ende(daten, pos)?;
    if ende - *pos < 6 + 3 * 3 {
        return Err(Fehler::Tabelle("SOF zu kurz"));
    }
    let genau = &daten[*pos..ende];
    *pos = ende;
    if genau[0] != 8 {
        return Err(Fehler::Profil("nur 8 Bit je Abtastwert"));
    }
    let hoehe = (u16::from(genau[1]) << 8) | u16::from(genau[2]);
    let breite = (u16::from(genau[3]) << 8) | u16::from(genau[4]);
    if breite == 0 || hoehe == 0 || breite > GRENZE_KANTE || hoehe > GRENZE_KANTE {
        return Err(Fehler::ZuGross);
    }
    if usize::from(breite) * usize::from(hoehe) > GRENZE_PIXEL {
        return Err(Fehler::ZuGross);
    }
    if genau[5] != 3 {
        return Err(Fehler::Profil("nur drei Kanale (YCbCr)"));
    }
    let mut gesehen = [false; 3];
    let mut kanale = [Kanal { ebene: 0, q: 0 }; 3];
    for i in 0..3 {
        let k = &genau[6 + i * 3..9 + i * 3];
        let ebene = match k[0] {
            1 => 0,
            2 => 1,
            3 => 2,
            _ => return Err(Fehler::Profil("Kanalkennung ausserhalb 1..3")),
        };
        if gesehen[ebene] {
            return Err(Fehler::Profil("Kanal doppelt"));
        }
        gesehen[ebene] = true;
        if k[1] != 0x11 {
            return Err(Fehler::Profil("Abtastung ausserhalb 1x1 (4:4:4)"));
        }
        if k[2] > 3 {
            return Err(Fehler::Profil("Quantisierungsnummer ueber 3"));
        }
        kanale[i] = Kanal {
            ebene,
            q: k[2] as usize,
        };
    }
    Ok(Sof {
        breite,
        hoehe,
        kanale,
    })
}

fn dqt_eins(daten: &[u8], pos: &mut usize, dqt: &mut [Option<QFeld>; 4]) -> Result<(), Fehler> {
    let ende = segment_ende(daten, pos)?;
    let mut p = *pos;
    while p + 65 <= ende {
        let kennung = daten[p];
        if kennung >> 4 != 0 {
            return Err(Fehler::Profil("16-Bit-Quantisierung"));
        }
        let id = (kennung & 0x0F) as usize;
        if id > 3 {
            return Err(Fehler::Tabelle("DQT-Nummer ueber 3"));
        }
        let mut feld = [0u16; 64];
        for (i, &v) in daten[p + 1..p + 65].iter().enumerate() {
            if v == 0 {
                return Err(Fehler::Tabelle("Quantisierung mit Null"));
            }
            feld[i] = u16::from(v);
        }
        dqt[id] = Some(feld);
        p += 65;
    }
    if p != ende {
        return Err(Fehler::Tabelle("DQT bricht im Feld ab"));
    }
    *pos = ende;
    Ok(())
}

fn dht_eins(daten: &[u8], pos: &mut usize, dht: &mut [Option<HuffTab>; 8]) -> Result<(), Fehler> {
    let ende = segment_ende(daten, pos)?;
    let mut p = *pos;
    while p + 17 <= ende {
        let kennung = daten[p];
        let klasse = (kennung >> 4) as usize;
        let id = (kennung & 0x0F) as usize;
        if klasse > 1 || id > 3 {
            return Err(Fehler::Tabelle("DHT-Nummer ausserhalb"));
        }
        let bits = &daten[p + 1..p + 17];
        let gesamt: usize = bits.iter().map(|&b| b as usize).sum();
        if p + 17 + gesamt > ende {
            return Err(Fehler::Tabelle("HUFFVAL ueber das Segmentende"));
        }
        let werte = &daten[p + 17..p + 17 + gesamt];
        dht[klasse * 4 + id] = Some(HuffTab::aus_bits(bits, werte, klasse == 1)?);
        p += 17 + gesamt;
    }
    if p != ende {
        return Err(Fehler::Tabelle("DHT bricht ab"));
    }
    *pos = ende;
    Ok(())
}

fn lese_sos(daten: &[u8], pos: &mut usize) -> Result<Sos, Fehler> {
    let ende = segment_ende(daten, pos)?;
    if ende - *pos < 1 + 2 * 3 + 3 {
        return Err(Fehler::Tabelle("SOS zu kurz"));
    }
    if daten[*pos] != 3 {
        return Err(Fehler::Profil("SOS mit anderer Kanalzahl"));
    }
    let mut reihenfolge = [0usize; 3];
    let mut dc = [0usize; 3];
    let mut ac = [0usize; 3];
    let mut gesehen = [false; 3];
    for i in 0..3 {
        let cs = daten[*pos + 1 + i * 2];
        let ebene = match cs {
            1 => 0,
            2 => 1,
            3 => 2,
            _ => return Err(Fehler::Profil("SOS-Kennung ausserhalb 1..3")),
        };
        if gesehen[ebene] {
            return Err(Fehler::Profil("SOS-Kanal doppelt"));
        }
        gesehen[ebene] = true;
        let td = daten[*pos + 2 + i * 2];
        let (d, a) = ((td >> 4) as usize, (td & 0x0F) as usize);
        if d > 3 || a > 3 {
            return Err(Fehler::Tabelle("SOS-Tafelnummer ueber 3"));
        }
        reihenfolge[i] = ebene;
        dc[ebene] = d;
        ac[ebene] = a;
    }
    // Spektum 0..63, ohne Grund und ohne Folge — die Teilmenge.
    if daten[ende - 3] != 0 || daten[ende - 2] != 63 || daten[ende - 1] != 0 {
        return Err(Fehler::Profil("SOS mit Spektrum, Grund oder Folge"));
    }
    *pos = ende;
    Ok(Sos {
        reihenfolge,
        dc,
        ac,
    })
}

// ------------------------------------------------------------------ Bild

/// Ein JPEG-Bild der Teilmenge dekodieren. Stehen hinter dem EOI noch
/// weitere Bilder (ein aneinandergehängter MJPEG-Strom), werden sie
/// ignoriert: zurück kommt das erste Bild.
pub fn dekodieren(daten: &[u8]) -> Result<Bild, Fehler> {
    if daten.len() < 2 || daten[0] != 0xFF || daten[1] != 0xD8 {
        return Err(Fehler::KeineSoi);
    }
    let mut dqt: [Option<QFeld>; 4] = [None, None, None, None];
    let mut dht: [Option<HuffTab>; 8] = [None, None, None, None, None, None, None, None];
    let mut sof: Option<Sof> = None;
    let mut pos = 2;
    let sos: Sos;
    loop {
        // Zwischen Marken stehen nur Füll-0xFF; das letzte einer Folge
        // gehört zur nächsten Marke.
        if pos >= daten.len() {
            return Err(Fehler::Abgeschnitten);
        }
        while daten[pos] == 0xFF && pos + 1 < daten.len() && daten[pos + 1] == 0xFF {
            pos += 1;
        }
        if daten[pos] != 0xFF {
            return Err(Fehler::Marke(daten[pos]));
        }
        if pos + 1 >= daten.len() {
            return Err(Fehler::Abgeschnitten);
        }
        let marke = daten[pos + 1];
        pos += 2;
        match marke {
            0xD8 => return Err(Fehler::Profil("zweite SOI vor dem Ende")),
            0xD9 => return Err(Fehler::DatenStromEnde),
            0xC0 | 0xC1 => sof = Some(sof0(daten, &mut pos)?),
            0xC2 => return Err(Fehler::Profil("progressives JPEG (SOF2)")),
            0xC3 => return Err(Fehler::Profil("verlustfreies JPEG (SOF3)")),
            0xC8 | 0xCC => return Err(Fehler::Profil("reservierte Marke")),
            0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => {
                return Err(Fehler::Profil("JPEG-Profil ausserhalb der Teilmenge"))
            }
            0xC4 => dht_eins(daten, &mut pos, &mut dht)?,
            0xDB => dqt_eins(daten, &mut pos, &mut dqt)?,
            0xDD => return Err(Fehler::Profil("Restart-Intervall (DRI)")),
            0x01 | 0xD0..=0xD7 => return Err(Fehler::Profil("Neustartmarke")),
            0xDA => {
                sos = lese_sos(daten, &mut pos)?;
                break;
            }
            _ => {
                // Alle übrigen Marker mit Längenfeld (COM, APPn …)
                // werden übersprungen.
                let ende = segment_ende(daten, &mut pos)?;
                pos = ende;
            }
        }
    }
    let sof = sof.ok_or(Fehler::Profil("kein SOF vor dem SOS"))?;
    dekodiere_bild(daten, pos, &sof, &sos, &dqt, &dht)
}

fn dekodiere_bild(
    daten: &[u8],
    start: usize,
    sof: &Sof,
    sos: &Sos,
    dqt: &[Option<QFeld>; 4],
    dht: &[Option<HuffTab>; 8],
) -> Result<Bild, Fehler> {
    // Ebene → Tafeln; der SOF sagt, welche DQT-Nummer zu welchem Kanal
    // gehört. Fehlende Tafeln sind ein Grund, kein Raten.
    let mut q: [QFeld; 3] = [[1; 64]; 3];
    for k in &sof.kanale {
        q[k.ebene] = dqt[k.q].ok_or(Fehler::Tabelle("Quantisierung fehlt"))?;
    }
    let mut dc: [&HuffTab; 3] = [&KEIN_TAB, &KEIN_TAB, &KEIN_TAB];
    let mut ac: [&HuffTab; 3] = [&KEIN_TAB, &KEIN_TAB, &KEIN_TAB];
    for &ebene in &sos.reihenfolge {
        dc[ebene] = dht[sos.dc[ebene]]
            .as_ref()
            .ok_or(Fehler::Tabelle("DC-Tafel fehlt"))?;
        ac[ebene] = dht[4 + sos.ac[ebene]]
            .as_ref()
            .ok_or(Fehler::Tabelle("AC-Tafel fehlt"))?;
    }

    let (mbx, mby) = (
        usize::from(sof.breite).div_ceil(8),
        usize::from(sof.hoehe).div_ceil(8),
    );
    let stride = mbx * 8;
    let feldlaenge = stride * mby * 8;
    let mut ebenen: [Vec<f32>; 3] = [
        Vec::with_capacity(feldlaenge),
        Vec::with_capacity(feldlaenge),
        Vec::with_capacity(feldlaenge),
    ];
    for e in ebenen.iter_mut() {
        e.resize(feldlaenge, 0.0);
    }

    let cos = cosinus_tafel();
    let mut leser = Leser::neu(daten, start);
    let mut vorher = [0i32; 3];
    for by in 0..mby {
        for bx in 0..mbx {
            for &ebene in &sos.reihenfolge {
                let koef = block(
                    &mut leser,
                    dc[ebene],
                    ac[ebene],
                    &q[ebene],
                    &mut vorher[ebene],
                )?;
                idct(&koef, &mut ebenen[ebene], stride, bx * 8, by * 8, &cos);
            }
        }
    }
    Ok(farben(sof, &ebenen, stride))
}

/// Belegplatz für die Nachprüfung, bis der erste Scan echte Tafeln zeigt.
static KEIN_TAB: HuffTab = HuffTab {
    mincode: [-1; 17],
    maxcode: [-1; 17],
    valptr: [-1; 17],
    vals: Vec::new(),
};

/// Einen 8×8-Block entschlüsseln: DC als Differenz, AC in ZigZag-Folge;
/// zurück kommt das Koeffizientenfeld in natürlicher Ordnung, bereits
/// dequantisiert.
fn block(
    leser: &mut Leser<'_>,
    dc: &HuffTab,
    ac: &HuffTab,
    q: &QFeld,
    vorher: &mut i32,
) -> Result<[f32; 64], Fehler> {
    let mut koef = [0.0f32; 64];
    let kategorie = dc.symbol(leser)?;
    *vorher = vorher.wrapping_add(leser.erweitere(u32::from(kategorie))?);
    koef[0] = *vorher as f32 * f32::from(q[0]);
    let mut i = 1usize;
    while i < 64 {
        let s = ac.symbol(leser)?;
        let (r, k) = (usize::from(s >> 4), u32::from(s & 15));
        if s == 0x00 {
            break; // EOB: der Rest des Blocks ist Null.
        }
        if s == 0xF0 {
            i += 16; // ZRL: 16 Nullen überspringen.
            if i > 64 {
                // Ein ZRL darf den Block abschließen (i == 64), aber
                // nicht über ihn hinausreichen.
                return Err(Fehler::Block("ZRL ueber Blockende"));
            }
            continue;
        }
        if i + r >= 64 {
            return Err(Fehler::Block("AC-Lauf ueber Blockende"));
        }
        let wert = leser.erweitere(k)?;
        koef[ZIGZAG[i + r]] = wert as f32 * f32::from(q[i + r]);
        i += r + 1;
    }
    Ok(koef)
}

/// IDCT als Doppelsumme (Schulform), Ergebnis gleich in der Ebene —
/// vorzeichenzurückgeholt und auf 0..=255 begrenzt.
fn idct(koef: &[f32; 64], ebene: &mut [f32], stride: usize, x0: usize, y0: usize, cos: &[f64; 64]) {
    for y in 0..8 {
        for x in 0..8 {
            let mut s = 0.0f64;
            for v in 0..8 {
                let av = if v == 0 { SQRT_HALF } else { 1.0 };
                for u in 0..8 {
                    let f = f64::from(koef[v * 8 + u]);
                    if f == 0.0 {
                        continue;
                    }
                    let au = if u == 0 { SQRT_HALF } else { 1.0 };
                    s += au * av * f * cos[u * 8 + x] * cos[v * 8 + y];
                }
            }
            s *= 0.25;
            let v = (s + 128.0).clamp(0.0, 255.0);
            ebene[(y0 + y) * stride + x0 + x] = v as f32;
        }
    }
}

const SQRT_HALF: f64 = 0.7071_0678_1186_5475;

/// YCbCr → RGB, auf die echte Bildgröße beschnitten; Rundung zur
/// nächsten Ganzzahl, Grenzen hart geklemmt.
fn farben(sof: &Sof, ebenen: &[Vec<f32>; 3], stride: usize) -> Bild {
    let (w, h) = (usize::from(sof.breite), usize::from(sof.hoehe));
    let mut rgb = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let o = y * stride + x;
            let yy = ebenen[0][o];
            let cb = ebenen[1][o] - 128.0;
            let cr = ebenen[2][o] - 128.0;
            let r = yy + 1.402 * cr;
            let g = yy - 0.344_136 * cb - 0.714_136 * cr;
            let b = yy + 1.772 * cb;
            let p = (y * w + x) * 3;
            rgb[p] = klemm(r);
            rgb[p + 1] = klemm(g);
            rgb[p + 2] = klemm(b);
        }
    }
    Bild {
        breite: sof.breite,
        hoehe: sof.hoehe,
        rgb,
    }
}

fn klemm(v: f32) -> u8 {
    if v <= 0.0 {
        0
    } else if v >= 255.0 {
        255
    } else {
        (v + 0.5) as u8
    }
}
