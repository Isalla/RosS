//! Sammler und Schleife (M4-5) — aus Logits wird eine Tokenfolge.
//!
//! Zwei Sammler traegt Ross: **gierig** (groesster Logit, bei Gleichheit
//! die niedrigste Kennung) und **temperatur-getopft** (Weichmax bei
//! gewaehlter Stufe, Wahl durch die Verteilungsfunktion). Beide sind
//! festgelegt: gleiche Logits, gleiche Saat, gleiches Ergebnis — die
//! Pinnproben der Tests verzeihen kein Raten. Die Stufe 0 ist die
//! gierige Wahl (llama-Sitte), NaN und Negative sind benannter Unsinn.
//!
//! Die **Schleife** fuettert den Vorwaertspfad Token um Token und endet
//! an einer von fuenf Grenzen, die immer erreichbar sind: Abschieds-
//! token (Fertig), Abbruch-Winkeleisen, Schrittbudget, Zeitbudget,
//! voller Schlauch. Dafuer gilt:
//!
//! - Die Taktuhr kommt als Geber vom Aufrufer (Kernel: System-Ticker,
//!   Pruefstand: Host-Zeit) — die Bibliothek kennt keine Uhr.
//! - Das Winkeleisen ist ein `AtomicBool`, das jeder draussen heben
//!   kann, auch zwischen zwei Tokens.
//! - Die Schrittzahl ist hart gekappt (`SCHRITTE_KAPPE`) — selbst mit
//!   groesster Grenze und stehender Uhr kehrt `generiere` zurueck.
//!
//! Der Zahlweg bleibt der M4-4: Links nach rechts, f32, eigenes
//! Werkzeug. Das Wurfelwerk ist xorshift64 — eine festgelegte Folge
//! aus einer Saat, kein Betriebssystem-Rauschen.

use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::bpe::Vokabel;
use crate::geraet::{Rechner, RechnerFehler, Schlauchwerk};
use crate::math::hoch_e;
use crate::vorwaerts::{Modell, ModellFehler, Schlauch};

/// Hartes Dach je Folge: auch mit `usize::MAX` als Grenze und einer Uhr,
/// die nie weiterlaeuft, zaehlt die Schleife hoechstens so viele Tokens.
pub const SCHRITTE_KAPPE: usize = 1 << 20;

// ------------------------------------------------------------------ Zufall
/// Festgelegtes Wurfelwerk: xorshift64. Gleiche Saat, gleiche Folge —
/// auf jeder Maschine, ohne Betriebssystem-Rauschen.
#[derive(PartialEq, Eq, Debug, Clone)]
pub struct Zufall {
    zustand: u64,
}

impl Zufall {
    /// Saat null ist kein Zustand — sie wird auf eine feste Zahl gewandt.
    pub fn neu(saat: u64) -> Zufall {
        Zufall {
            zustand: if saat == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                saat
            },
        }
    }

    /// Naechste 64 Bit. Die drei Schiebe-Wende sind der ganze Apparat.
    pub fn naechster(&mut self) -> u64 {
        self.zustand ^= self.zustand << 13;
        self.zustand ^= self.zustand >> 7;
        self.zustand ^= self.zustand << 17;
        self.zustand
    }

    /// Gleichmaessiger Wurf in [0, 1): die hoechsten 53 Bit, durch 2^53.
    pub fn einheit(&mut self) -> f64 {
        (self.naechster() >> 11) as f64 / 9_007_199_254_740_992.0
    }
}

// ----------------------------------------------------------------- Sammler
/// Warum keine Wahl moeglich ist — jeder Fall benannt.
#[derive(PartialEq, Eq, Debug)]
pub enum SammlerFehler {
    /// Keine Logits — ueber einer leeren Liste waehlt niemand.
    ListeLeer,
    /// Jeder Logit ist Undendlich oder Undenklich — keine Spitze,
    /// von der aus man rechnen koennte.
    KeineWahl,
    /// Die Temperaturstufe ist Undenklich oder negativ. Null ist
    /// erlaubt und bedeutet gierig.
    StufeUngeeignet,
}

/// Die Sammler-Art.
#[derive(PartialEq, Debug, Clone)]
pub enum SammlerArt {
    /// Groesster Logit; bei Gleichheit die niedrigste Kennung.
    Gierig,
    /// Weichmax ueber die geteilte Spitze, Wahl durch die Verteilung.
    Temperatur { stufe: f32 },
}

/// Sammler mit seinem Wurfelwerk. Der Wuerfel lebt nur fuer die
/// Temperaturstufe — gieriges Waehlen veraendert ihn nicht.
#[derive(PartialEq, Debug, Clone)]
pub struct Sammler {
    pub art: SammlerArt,
    pub zufall: Zufall,
}

impl Sammler {
    /// Die gierige Wahl: der erste streng groesste endliche Logit.
    pub fn gierig(logits: &[f32]) -> Result<u32, SammlerFehler> {
        if logits.is_empty() {
            return Err(SammlerFehler::ListeLeer);
        }
        let mut beste: Option<(f32, u32)> = None;
        for (stelle, &wert) in logits.iter().enumerate() {
            // Der Kennungsraum der Vokabel ist u32 — was darueber
            // hinausliegt, kann Ross nicht sprechen; es zaehlt nicht.
            let Ok(kennung) = u32::try_from(stelle) else {
                break;
            };
            if !wert.is_finite() {
                continue;
            }
            match beste {
                Some((bester, _)) if bester >= wert => {}
                _ => beste = Some((wert, kennung)),
            }
        }
        beste
            .map(|(_, kennung)| kennung)
            .ok_or(SammlerFehler::KeineWahl)
    }

    /// Eine Token-Kennung aus den Logits sammeln.
    pub fn waehle(&mut self, logits: &[f32]) -> Result<u32, SammlerFehler> {
        match self.art {
            SammlerArt::Gierig => Self::gierig(logits),
            SammlerArt::Temperatur { stufe } => {
                if stufe.is_nan() || stufe < 0.0 {
                    return Err(SammlerFehler::StufeUngeeignet);
                }
                if stufe == 0.0 {
                    return Self::gierig(logits);
                }
                self.getempert(logits, stufe)
            }
        }
    }

    /// Die Temperaturwahl: p[i] verhaelt sich zu exp((l[i] − spitze) / stufe), dann
    /// ein Wurf und die Verteilungsfunktion lang ablaufen. Undendliche
    /// Logits erhalten Null — sie koennen nicht gewinnen. Der Wurf
    /// wird gegen die normierte Summe geprueft; wo Rundung ihn jenseits
    /// aller Haufchen wirft, faellt die Wahl auf die Spitze zurueck.
    fn getempert(&mut self, logits: &[f32], stufe: f32) -> Result<u32, SammlerFehler> {
        if logits.is_empty() {
            return Err(SammlerFehler::ListeLeer);
        }
        let mut spitze: Option<(f32, u32)> = None;
        for (stelle, &wert) in logits.iter().enumerate() {
            let Ok(kennung) = u32::try_from(stelle) else {
                break;
            };
            if !wert.is_finite() {
                continue;
            }
            match spitze {
                Some((bester, _)) if bester >= wert => {}
                _ => spitze = Some((wert, kennung)),
            }
        }
        let (spitze, spitze_kennung) = spitze.ok_or(SammlerFehler::KeineWahl)?;
        // Erste Runde: die Masse. Die Spitze selbst tragt genau 1 bei —
        // die Summe ist nie Null, nie Undendlich (jedes Glied ≤ 1).
        let mut summe = 0.0f32;
        for &wert in logits {
            if !wert.is_finite() {
                continue;
            }
            summe += hoch_e((wert - spitze) / stufe);
        }
        let wurf = self.zufall.einheit() as f32;
        // Zweite Runde: die Verteilung langlaufen.
        let mut haufchen = 0.0f32;
        for (stelle, &wert) in logits.iter().enumerate() {
            let Ok(kennung) = u32::try_from(stelle) else {
                break;
            };
            if !wert.is_finite() {
                continue;
            }
            haufchen += hoch_e((wert - spitze) / stufe) / summe;
            if wurf < haufchen {
                return Ok(kennung);
            }
        }
        Ok(spitze_kennung)
    }
}

// ---------------------------------------------------------------- Schleife
/// Die Grenzen einer Folge: Schritt- und Zeitbudget zusammen.
#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub struct Grenze {
    /// Hoechstzahl neuer Tokens (nach dem Anfang).
    pub schritte: usize,
    /// Hoechstzahl Takte an der Uhr; Null haelt jede Folge an.
    pub takte: u64,
}

/// Warum eine Folge endete — eine von fuenf Grenzen, immer erreichbar.
#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub enum Ende {
    /// Das Abschieds-Token der Vokabel wurde gesammelt; es gehoert
    /// nicht zur Folge.
    Fertig,
    /// Das Winkeleisen war gehoben — vor diesem Schritt brach Ross ab.
    Abbruch,
    /// Das Schrittbudget ist verbraucht.
    Schrittbudget,
    /// Die Wandzeit ist um.
    Zeitbudget,
    /// Der Schlauch hat keine Stellung mehr — der Kontext ist voll.
    Vollschlauch,
}

/// Warum keine Folge wurde — der Vorwaertspfad oder der Sammler sprach.
#[derive(PartialEq, Eq, Debug)]
pub enum Schleifenfehler {
    /// Der Anfang war leer — ohne Token gibt es keine ersten Logits.
    AnfangLeer,
    /// Der Vorwaertspfad verweigerte mit seinem benannten Grund.
    Vorwaerts(ModellFehler),
    /// Die Maschine auf der Schiene verweigerte mit ihrem benannten
    /// Grund (M5-4) — derselbe Fall, andere Strecke.
    Rechner(RechnerFehler),
    /// Der Sammler fand keine Wahl (undendliche Logits, leere Liste).
    Sammler(SammlerFehler),
}

/// Das Ergebnis einer Folge: Tokens, der entgebbte Text und die Grenze,
/// an der Ross endete.
#[derive(PartialEq, Eq, Debug)]
pub struct Auswurf {
    pub texte: String,
    pub folgen: Vec<u32>,
    pub ende: Ende,
}

fn abschliessen(vokabel: &Vokabel, folgen: Vec<u32>, ende: Ende) -> Auswurf {
    Auswurf {
        texte: vokabel.text_aus(&folgen),
        folgen,
        ende,
    }
}

/// Eine Folge erzeugen: erst den Anfang Token um Token durch den
/// Vorwaertspfad (nur der letzte liefert Logits), dann sammeln,
/// vorwaerts, sammeln — bis eine der fuenf Grenzen ruft.
///
/// Der Taktgeber liefert den aktuellen Stand einer Uhr, deren Schritt
/// Ross nichts angeht (Ticker, Millisekunden, was der Aufrufer zaehlt).
/// Zuruecklaufende Uhren zaehlen als Stillstand, nie als Ueberschreitung.
#[allow(clippy::too_many_arguments)]
pub fn generiere(
    modell: &Modell,
    vokabel: &Vokabel,
    schlauch: &mut Schlauch,
    anfang: &[u32],
    sammler: &mut Sammler,
    grenze: &Grenze,
    zeit: &mut dyn FnMut() -> u64,
    abbruch: &AtomicBool,
) -> Result<Auswurf, Schleifenfehler> {
    if anfang.is_empty() {
        return Err(Schleifenfehler::AnfangLeer);
    }
    let start = zeit();
    let schritte = grenze.schritte.min(SCHRITTE_KAPPE);
    let vergangen = |zeit: &mut dyn FnMut() -> u64| zeit().saturating_sub(start);
    let mut folgen: Vec<u32> = Vec::new();

    // 1. Der Anfang: jedes Token bekommt eine Stellung, nur der
    //    letzte Schritt traegt die Logits fuer den ersten Wurf.
    let mut letztere: Vec<f32> = Vec::new();
    for &kennung in anfang {
        if abbruch.load(Ordering::Relaxed) {
            return Ok(abschliessen(vokabel, folgen, Ende::Abbruch));
        }
        if vergangen(zeit) >= grenze.takte {
            return Ok(abschliessen(vokabel, folgen, Ende::Zeitbudget));
        }
        if schlauch.frei() == 0 {
            return Ok(abschliessen(vokabel, folgen, Ende::Vollschlauch));
        }
        letztere = modell
            .vorwaerts(schlauch, kennung)
            .map_err(Schleifenfehler::Vorwaerts)?;
    }

    // 2. Die Folge: jede Runde schiebt genau ein Token voran oder
    //    endet an einer Grenze — nach hoechstens `schritte` Runden
    //    (hart gekappt) ist in jedem Fall Schluss.
    loop {
        if abbruch.load(Ordering::Relaxed) {
            return Ok(abschliessen(vokabel, folgen, Ende::Abbruch));
        }
        if vergangen(zeit) >= grenze.takte {
            return Ok(abschliessen(vokabel, folgen, Ende::Zeitbudget));
        }
        if folgen.len() >= schritte {
            return Ok(abschliessen(vokabel, folgen, Ende::Schrittbudget));
        }
        if schlauch.frei() == 0 {
            return Ok(abschliessen(vokabel, folgen, Ende::Vollschlauch));
        }
        let kennung = sammler
            .waehle(&letztere)
            .map_err(Schleifenfehler::Sammler)?;
        if vokabel.eos() == Some(kennung) {
            return Ok(abschliessen(vokabel, folgen, Ende::Fertig));
        }
        letztere = modell
            .vorwaerts(schlauch, kennung)
            .map_err(Schleifenfehler::Vorwaerts)?;
        folgen.push(kennung);
    }
}

/// Eine Folge ueber die **Schiene** erzeugen (M5-4): dieselbe Schleife,
/// dieselben fuenf Grenzen, derselbe Sammler — nur holt die Schleife
/// ihre Logits nicht vom direkten Vorwaertspfad, sondern fuehrt jeden
/// Schritt als Zug auf der Maschine aus (`schiene_vorwaerts`). Die
/// Schlauch-Fuellung lebt im `Schlauchwerk`, unabhaengig vom Rust-
/// `Schlauch`. Da jeder Zug bitgenau dem direkten Pfad folgt (M5-2),
/// muss auch die Rede bitgleich sein — das ist der Beweis, nicht eine
/// Aehnlichkeit.
#[allow(clippy::too_many_arguments)]
pub fn generiere_schiene(
    modell: &Modell,
    vokabel: &Vokabel,
    werk: &mut Schlauchwerk,
    rechner: &mut dyn Rechner,
    anfang: &[u32],
    sammler: &mut Sammler,
    grenze: &Grenze,
    zeit: &mut dyn FnMut() -> u64,
    abbruch: &AtomicBool,
) -> Result<Auswurf, Schleifenfehler> {
    if anfang.is_empty() {
        return Err(Schleifenfehler::AnfangLeer);
    }
    let start = zeit();
    let schritte = grenze.schritte.min(SCHRITTE_KAPPE);
    let vergangen = |zeit: &mut dyn FnMut() -> u64| zeit().saturating_sub(start);
    let voll = |werk: &Schlauchwerk| werk.fuellen >= werk.kapazitaet;
    let mut folgen: Vec<u32> = Vec::new();

    // 1. Der Anfang: jedes Token fuellt eine Stellung auf der Maschine,
    //    nur der letzte Zug traegt die Logits fuer den ersten Wurf.
    let mut letztere: Vec<f32> = Vec::new();
    for &kennung in anfang {
        if abbruch.load(Ordering::Relaxed) {
            return Ok(abschliessen(vokabel, folgen, Ende::Abbruch));
        }
        if vergangen(zeit) >= grenze.takte {
            return Ok(abschliessen(vokabel, folgen, Ende::Zeitbudget));
        }
        if voll(werk) {
            return Ok(abschliessen(vokabel, folgen, Ende::Vollschlauch));
        }
        letztere = modell
            .schiene_vorwaerts(werk, rechner, kennung)
            .map_err(Schleifenfehler::Rechner)?;
    }

    // 2. Die Folge: jede Runde schiebt genau ein Token voran oder endet
    //    an einer Grenze — Wortwahl und Ende sind mit `generiere` identisch.
    loop {
        if abbruch.load(Ordering::Relaxed) {
            return Ok(abschliessen(vokabel, folgen, Ende::Abbruch));
        }
        if vergangen(zeit) >= grenze.takte {
            return Ok(abschliessen(vokabel, folgen, Ende::Zeitbudget));
        }
        if folgen.len() >= schritte {
            return Ok(abschliessen(vokabel, folgen, Ende::Schrittbudget));
        }
        if voll(werk) {
            return Ok(abschliessen(vokabel, folgen, Ende::Vollschlauch));
        }
        let kennung = sammler
            .waehle(&letztere)
            .map_err(Schleifenfehler::Sammler)?;
        if vokabel.eos() == Some(kennung) {
            return Ok(abschliessen(vokabel, folgen, Ende::Fertig));
        }
        letztere = modell
            .schiene_vorwaerts(werk, rechner, kennung)
            .map_err(Schleifenfehler::Rechner)?;
        folgen.push(kennung);
    }
}
