//! GGUF-Container-Leser (M4-1).
//!
//! GGUF ist das Rumpfformat der llama-Welt: Magie `GGUF`, eine Fassung,
//! eine Zahlentafel aus Schluessel/Wert-Paaren (Metadaten, Vokabel,
//! Hyperparameter) und eine Tensor-Tafel (Name, Form, Typ, Abstand in den
//! Datenblock). Gelesen wird Fassung 2 und 3 — die einzigen, die die
//! werkzeuguebliche Welt schreibt.
//!
//! Das Versprechen ist dasselbe wie bei Depot und Paketpfad seit M2:
//! **fremde Bytes erzeugen benannte Fehler, nie ein Panic.** Dafuer gilt
//! durchgehend: jede Laenge wird gegen den Rest geprueft, BEVOR sie
//! angeschnitten wird; es wird nie nach einer gezaehlten Zahl reserviert —
//! Listen wachsen mit den Bytes, die sie wirklich lesen; und jede
//! Ungueltigkeit (UTF-8, Bool jenseits 0/1, Form ohne Achse) ist ein
//! Fehler mit Grund.

use alloc::string::String;
use alloc::vec::Vec;
use core::str;

/// Die Vier-Byte-Magie eines GGUF-Bildes.
pub const MAGIE: &[u8; 4] = b"GGUF";
/// Aeltere (1) und neuere Fassungen werden abgewiesen, nicht geraten.
pub const FASSUNG_VON: u32 = 2;
pub const FASSUNG_BIS: u32 = 3;

/// Hoechste Listentiefe, die der Leser mitgeht — ein feindliches Bild
/// stapelt sonst Listen bis zum Stackumlauf.
const TIEFE_MAX: usize = 16;
/// Wertetat des ganzen Bildes: Die Byte-Deckung allein genuegt nicht,
/// denn eine Liste wandelt ein Eingabebyte in einen 32-Byte-`Wert` um
/// — ein 60-MiB-Bild koennte so ~2 GiB Speicher fordern. Der Etat
/// (1 Mi Werte) deckelt die Gesamtzahl aller Werte, Tensor-Eintraege
/// und Metadatumpaare; ein ueberzuegiges Bild wird abgelehnt, nicht
/// teuer gelesen.
const WERT_ETAT: u64 = 1 << 20;
/// Achsenzahl je Tensor: llama nutzt 1..=4, die Kappe 8 ist Groesse fuer
/// alles Werkzeuguebliche — mehr ist ein benannter Widerspruch.
const ACHSEN_MAX: u32 = 8;

/// Was ein Tensor im Datenblock als Blockspeicher belegt (GGML-Typen).
#[derive(PartialEq, Eq, Debug, Clone, Copy)]
// Die Faelle heissen bei Ross camelCase; die Schreibweise des
// GGML-Formats lebt in der Zuordnung von_u32 — dort, wo sie haengt.
pub enum Typ {
    F32,
    F16,
    Q4_0,
    Q4_1,
    Q5_0,
    Q5_1,
    Q8_0,
    Q8_1,
    Q2K,
    Q3K,
    Q4K,
    Q5K,
    Q6K,
    Iq2Xxs,
    Iq2Xs,
    Iq1S,
    Iq4Nl,
    Iq3S,
    Iq2S,
    Iq4Xs,
    Iq1M,
}

impl Typ {
    /// Strikt: unbekannt ist unbekannt — geraten wird kein Blockformat.
    pub fn von_u32(zahl: u32) -> Option<Typ> {
        Some(match zahl {
            0 => Typ::F32,
            1 => Typ::F16,
            2 => Typ::Q4_0,
            3 => Typ::Q4_1,
            4 => Typ::Q5_0,
            5 => Typ::Q5_1,
            6 => Typ::Q8_0,
            7 => Typ::Q8_1,
            8 => Typ::Q2K,
            9 => Typ::Q3K,
            10 => Typ::Q4K,
            11 => Typ::Q5K,
            12 => Typ::Q6K,
            13 => Typ::Iq2Xxs,
            14 => Typ::Iq2Xs,
            15 => Typ::Iq1S,
            16 => Typ::Iq4Nl,
            17 => Typ::Iq3S,
            18 => Typ::Iq2S,
            19 => Typ::Iq4Xs,
            20 => Typ::Iq1M,
            _ => return None,
        })
    }
}

/// Ein Metadaten-Wert, exakt so, wie GGUF ihn kennt (Kennungen 0..=12).
#[derive(Debug, Clone)]
pub enum Wert {
    U8(u8),
    I8(i8),
    U16(u16),
    I16(i16),
    U32(u32),
    I32(i32),
    U64(u64),
    I64(i64),
    F32(f32),
    F64(f64),
    Wahr(bool),
    Text(String),
    Liste(Vec<Wert>),
}

// Handgeschrieben, damit die Fließkommazahlen nach Bitmustern vergleichen
// — so bleibt Gleichheit entscheidbar und NaN erfindet keine Nachbarschaft.
impl PartialEq for Wert {
    fn eq(&self, anderer: &Wert) -> bool {
        match (self, anderer) {
            (Wert::U8(a), Wert::U8(b)) => a == b,
            (Wert::I8(a), Wert::I8(b)) => a == b,
            (Wert::U16(a), Wert::U16(b)) => a == b,
            (Wert::I16(a), Wert::I16(b)) => a == b,
            (Wert::U32(a), Wert::U32(b)) => a == b,
            (Wert::I32(a), Wert::I32(b)) => a == b,
            (Wert::U64(a), Wert::U64(b)) => a == b,
            (Wert::I64(a), Wert::I64(b)) => a == b,
            (Wert::F32(a), Wert::F32(b)) => a.to_bits() == b.to_bits(),
            (Wert::F64(a), Wert::F64(b)) => a.to_bits() == b.to_bits(),
            (Wert::Wahr(a), Wert::Wahr(b)) => a == b,
            (Wert::Text(a), Wert::Text(b)) => a == b,
            (Wert::Liste(a), Wert::Liste(b)) => a == b,
            _ => false,
        }
    }
}

/// Warum ein Bild kein GGUF ist — jeder Fall nennt seinen Grund.
#[derive(PartialEq, Eq, Debug)]
pub enum GGUFehler {
    /// Die ersten vier Bytes sind nicht `GGUF`.
    FremdeMagie,
    /// Fassung ausserhalb {2, 3} — nicht geraten, sondern benannt.
    FassungUnbekannt(u32),
    /// Das Bild hoert auf, wo sein Kopf noch Bytes verspricht.
    Abgeschnitten,
    /// Widerspruechliches Detail: UTF-8, Bool, Form, Typkennung.
    Ungueltig(&'static str),
}

/// Ein Schluessel/Wert-Paar der Metadatentafel.
#[derive(PartialEq, Debug, Clone)]
pub struct Eintrag {
    pub schluessel: String,
    pub wert: Wert,
}

/// Ein Zeile der Tensor-Tafel: Name, Form (Achsen), Blocktyp und der
/// Abstand vom Anfang des Datenblocks — der Block selbst wird spaeter
/// gelesen (M4-2), hier nur seine Stellenangabe.
#[derive(PartialEq, Debug, Clone)]
pub struct TensorInfo {
    pub name: String,
    /// Achsenlaengen, innerste zuerst (llama-Sitte: [spalten, zeilen, ...]).
    pub form: Vec<u64>,
    pub typ: Typ,
    pub abweichung: u64,
}

/// Der gelesene Kopf eines GGUF-Bildes.
#[derive(PartialEq, Debug, Clone)]
pub struct Kopf {
    pub fassung: u32,
    pub eintraege: Vec<Eintrag>,
    pub tensoren: Vec<TensorInfo>,
    /// Ende des Kopfes, auf die Bild-Ausrichtung aufgerundet — ab hier
    /// liegen die Tensor-Bytes.
    pub daten_anfang: usize,
    /// Ende der Tensor-Tafel vor der Ausrichtung — die letzte von einem
    /// wohlgeformten Bild wirklich verbrauchte Bytestelle.
    pub kopf_ende: usize,
    /// `general.alignment`, sonst 32.
    pub ausrichtung: u32,
}

impl Kopf {
    pub fn finden(&self, schluessel: &str) -> Option<&Wert> {
        self.eintraege
            .iter()
            .find(|e| e.schluessel == schluessel)
            .map(|e| &e.wert)
    }

    /// Freitext-Metadatum (z. B. `general.architecture`).
    pub fn text(&self, schluessel: &str) -> Option<&str> {
        match self.finden(schluessel) {
            Some(Wert::Text(t)) => Some(t.as_str()),
            _ => None,
        }
    }

    /// Ganzzahl-Metadatum, egal welche Breite das Bild waehlt.
    pub fn zahl(&self, schluessel: &str) -> Option<i64> {
        match self.finden(schluessel) {
            Some(Wert::U8(v)) => Some(i64::from(*v)),
            Some(Wert::I8(v)) => Some(i64::from(*v)),
            Some(Wert::U16(v)) => Some(i64::from(*v)),
            Some(Wert::I16(v)) => Some(i64::from(*v)),
            Some(Wert::U32(v)) => Some(i64::from(*v)),
            Some(Wert::I32(v)) => Some(i64::from(*v)),
            Some(Wert::U64(v)) => i64::try_from(*v).ok(),
            Some(Wert::I64(v)) => Some(*v),
            _ => None,
        }
    }

    /// Listen-Metadatum (z. B. `tokenizer.ggml.tokens`).
    pub fn liste(&self, schluessel: &str) -> Option<&[Wert]> {
        match self.finden(schluessel) {
            Some(Wert::Liste(l)) => Some(l.as_slice()),
            _ => None,
        }
    }
}

/// Der wandernde Zeiger: nimmt nur Bytes, die garantiert da sind.
struct Zeiger<'a> {
    d: &'a [u8],
    pos: usize,
}

impl<'a> Zeiger<'a> {
    fn ruhe(&self) -> usize {
        self.d.len() - self.pos
    }

    fn nimmt(&mut self, n: usize) -> Result<&'a [u8], GGUFehler> {
        if n > self.ruhe() {
            return Err(GGUFehler::Abgeschnitten);
        }
        let scheibe = &self.d[self.pos..self.pos + n];
        self.pos += n;
        Ok(scheibe)
    }

    fn u8(&mut self) -> Result<u8, GGUFehler> {
        Ok(self.nimmt(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, GGUFehler> {
        let fest: [u8; 2] = self
            .nimmt(2)?
            .try_into()
            .map_err(|_| GGUFehler::Abgeschnitten)?;
        Ok(u16::from_le_bytes(fest))
    }

    fn u32(&mut self) -> Result<u32, GGUFehler> {
        let fest: [u8; 4] = self
            .nimmt(4)?
            .try_into()
            .map_err(|_| GGUFehler::Abgeschnitten)?;
        Ok(u32::from_le_bytes(fest))
    }

    fn i32(&mut self) -> Result<i32, GGUFehler> {
        let fest: [u8; 4] = self
            .nimmt(4)?
            .try_into()
            .map_err(|_| GGUFehler::Abgeschnitten)?;
        Ok(i32::from_le_bytes(fest))
    }

    fn f32(&mut self) -> Result<f32, GGUFehler> {
        let fest: [u8; 4] = self
            .nimmt(4)?
            .try_into()
            .map_err(|_| GGUFehler::Abgeschnitten)?;
        Ok(f32::from_le_bytes(fest))
    }

    fn u64(&mut self) -> Result<u64, GGUFehler> {
        let fest: [u8; 8] = self
            .nimmt(8)?
            .try_into()
            .map_err(|_| GGUFehler::Abgeschnitten)?;
        Ok(u64::from_le_bytes(fest))
    }

    fn i64(&mut self) -> Result<i64, GGUFehler> {
        let fest: [u8; 8] = self
            .nimmt(8)?
            .try_into()
            .map_err(|_| GGUFehler::Abgeschnitten)?;
        Ok(i64::from_le_bytes(fest))
    }

    fn f64(&mut self) -> Result<f64, GGUFehler> {
        let fest: [u8; 8] = self
            .nimmt(8)?
            .try_into()
            .map_err(|_| GGUFehler::Abgeschnitten)?;
        Ok(f64::from_le_bytes(fest))
    }

    /// Typkennung: Fassung 2 zaehlt sie 32 Bit breit, Fassung 3 64 Bit.
    fn kennung(&mut self, fassung: u32) -> Result<u64, GGUFehler> {
        Ok(match fassung {
            2 => u64::from(self.u32()?),
            _ => self.u64()?,
        })
    }

    /// Eine GGUF-Zeichenkette: Laenge (u64), dann UTF-8. Die Laenge muss
    /// durch den Rest gedeckt sein, ehe auch nur ein Byte folgt.
    fn zeichenkette(&mut self) -> Result<String, GGUFehler> {
        let laenge = self.u64()?;
        if laenge > self.ruhe() as u64 {
            return Err(GGUFehler::Abgeschnitten);
        }
        let laenge = usize::try_from(laenge).map_err(|_| GGUFehler::Abgeschnitten)?;
        let bytes = self.nimmt(laenge)?;
        str::from_utf8(bytes)
            .map(String::from)
            .map_err(|_| GGUFehler::Ungueltig("Zeichenkette ist kein UTF-8"))
    }
}

/// Ein Wert nach Kennung; Listen fallen durch denselben Zeiger, deren
/// Tiefe nach oben gedeckelt ist.
fn wert_lesen(
    z: &mut Zeiger<'_>,
    kennung: u64,
    fassung: u32,
    tiefe: usize,
    etat: &mut u64,
) -> Result<Wert, GGUFehler> {
    if *etat == 0 {
        return Err(GGUFehler::Ungueltig("Wertvorrat des Bildes ist erschopft"));
    }
    *etat -= 1;
    Ok(match kennung {
        0 => Wert::U8(z.u8()?),
        1 => Wert::I8(z.u8()? as i8),
        2 => Wert::U16(z.u16()?),
        3 => Wert::I16(z.u16()? as i16),
        4 => Wert::U32(z.u32()?),
        5 => Wert::I32(z.i32()?),
        6 => Wert::F32(z.f32()?),
        7 => match z.u8()? {
            0 => Wert::Wahr(false),
            1 => Wert::Wahr(true),
            _ => return Err(GGUFehler::Ungueltig("Wahrheitswert ist nicht 0 oder 1")),
        },
        8 => Wert::Text(z.zeichenkette()?),
        9 => {
            if tiefe >= TIEFE_MAX {
                return Err(GGUFehler::Ungueltig("Liste ist zu tief verschachtelt"));
            }
            let element = z.kennung(fassung)?;
            let anzahl = z.u64()?;
            // Jedes Element kostet mindestens ein Byte — verspricht die
            // Zahl mehr, als der Rest traegt, ist das Abschneiden, kein
            // Wagnis: es wird NIE nach der Zahl reserviert.
            if anzahl > z.ruhe() as u64 {
                return Err(GGUFehler::Abgeschnitten);
            }
            let anzahl = usize::try_from(anzahl).map_err(|_| GGUFehler::Abgeschnitten)?;
            if anzahl as u64 > *etat {
                return Err(GGUFehler::Ungueltig("Wertvorrat des Bildes ist erschopft"));
            }
            let mut liste = Vec::new();
            for _ in 0..anzahl {
                liste.push(wert_lesen(z, element, fassung, tiefe + 1, etat)?);
            }
            Wert::Liste(liste)
        }
        10 => Wert::U64(z.u64()?),
        11 => Wert::I64(z.i64()?),
        12 => Wert::F64(z.f64()?),
        _ => return Err(GGUFehler::Ungueltig("Wertkennung ist unbekannt")),
    })
}

/// Liest den GGUF-Kopf streng. Jedes Versprechen des Bildes wird gegen
/// den wirklichen Rest geprueft, ehe Bytes folgen — ein Fehlerpfad ist
/// stets benannt, ein Panic liegt ausserhalb dieses Lesers.
pub fn lesen(bytes: &[u8]) -> Result<Kopf, GGUFehler> {
    let mut z = Zeiger { d: bytes, pos: 0 };
    if z.ruhe() < 4 {
        return Err(GGUFehler::Abgeschnitten);
    }
    if &bytes[..4] != MAGIE {
        return Err(GGUFehler::FremdeMagie);
    }
    z.pos = 4;
    let fassung = z.u32()?;
    if !(FASSUNG_VON..=FASSUNG_BIS).contains(&fassung) {
        return Err(GGUFehler::FassungUnbekannt(fassung));
    }
    let anzahl_tensor = z.u64()?;
    let anzahl_paare = z.u64()?;

    // Zahlen werden nie geglaubt, nur gegen den Rest gerechnet: jedes
    // Paar kostet mindestens Schluessel-Laenge + Kennung + ein Wertbyte.
    if anzahl_paare > z.ruhe() as u64 {
        return Err(GGUFehler::Abgeschnitten);
    }
    // Und keiner Zahl wird mehr versprochen, als der Wertetat traegt:
    // erklaerte Paare werden hier, Tensoren an ihrer eigenen Stelle
    // (nach deren Byte-Deckung) vom Etat abgebucht — die genauere Meldung
    // `Abgeschnitten` hat Vorrang, wo beide zutraefen.
    if anzahl_paare > WERT_ETAT {
        return Err(GGUFehler::Ungueltig(
            "Bild verspricht mehr Werte, als der Etat traegt",
        ));
    }
    let mut etat: u64 = WERT_ETAT - anzahl_paare;
    let mut eintraege = Vec::new();
    for _ in 0..anzahl_paare {
        let schluessel = z.zeichenkette()?;
        if schluessel.is_empty() {
            return Err(GGUFehler::Ungueltig("Schluessel ist leer"));
        }
        let kennung = z.kennung(fassung)?;
        let wert = wert_lesen(&mut z, kennung, fassung, 0, &mut etat)?;
        eintraege.push(Eintrag { schluessel, wert });
    }

    if anzahl_tensor > z.ruhe() as u64 {
        return Err(GGUFehler::Abgeschnitten);
    }
    if anzahl_tensor > etat {
        return Err(GGUFehler::Ungueltig(
            "Bild verspricht mehr Werte, als der Etat traegt",
        ));
    }
    let mut tensoren = Vec::new();
    for _ in 0..anzahl_tensor {
        let name = z.zeichenkette()?;
        if name.is_empty() {
            return Err(GGUFehler::Ungueltig("Tensorname ist leer"));
        }
        let achsen = z.u32()?;
        if achsen == 0 || achsen > ACHSEN_MAX {
            return Err(GGUFehler::Ungueltig(
                "Tensorform hat keine tragfahige Achsenzahl",
            ));
        }
        let achsen = achsen as usize;
        if (achsen as u64) * 8 > z.ruhe() as u64 {
            return Err(GGUFehler::Abgeschnitten);
        }
        let mut form = Vec::new();
        for _ in 0..achsen {
            let achse = z.u64()?;
            if achse == 0 {
                return Err(GGUFehler::Ungueltig("Tensorform hat eine leere Achse"));
            }
            form.push(achse);
        }
        let typ = Typ::von_u32(z.u32()?).ok_or(GGUFehler::Ungueltig("Tensor-Typ ist unbekannt"))?;
        let abweichung = z.u64()?;
        tensoren.push(TensorInfo {
            name,
            form,
            typ,
            abweichung,
        });
    }

    // Die Ausrichtung kommt aus den Metadaten (u32, Zweierpotenz), sonst 32.
    let ausrichtung = match eintraege
        .iter()
        .find(|e| e.schluessel == "general.alignment")
        .map(|e| &e.wert)
    {
        Some(Wert::U32(a)) if a.is_power_of_two() && *a >= 1 && *a <= (1 << 30) => *a,
        Some(Wert::U32(_)) => {
            return Err(GGUFehler::Ungueltig("Ausrichtung ist keine Zweierpotenz"))
        }
        Some(_) => return Err(GGUFehler::Ungueltig("Ausrichtung ist keine 32-Bit-Zahl")),
        None => 32,
    };
    let polster = (ausrichtung - 1) as usize;
    let daten_anfang = z
        .pos
        .checked_add(polster)
        .map(|gerundet| gerundet & !polster)
        .ok_or(GGUFehler::Abgeschnitten)?;

    Ok(Kopf {
        fassung,
        eintraege,
        tensoren,
        daten_anfang,
        kopf_ende: z.pos,
        ausrichtung,
    })
}
