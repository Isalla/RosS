//! Der echte Redner (M4-8, Schienenweg M5-4): der [`Redner`] des Dienstes,
//! der auf einem GGUF-Bild steht — Vokabel, Vorwaertspfad und Sammler aus
//! diesem Crate, aneinandergelegt durch die Schleife aus [`sammler`].
//!
//! Der Sprecher ist die Antwort auf die Frage, was der Dienst tut,
//! wenn kein Pruef-Echo mehr reicht: er zerlegt die Bitte in Token,
//! leert den Schlauch, legt den Anfang vor und sammelt gierig — bis
//! eine der fuenf Grenzen ruft. Gierig gewählt heißt: dieselbe Bitte
//! auf demselben Bild ergibt dieselbe Rede, immer. Die Zaelung, die
//! er zurueckmeldet, zaehlt nur die **gesammelten** Token — der
//! Anfang ist geliehene Rede des Fragenden.
//!
//! Zwei Wege tragen die Rede: der **direkte** Vorwaertspfad (`neu`)
//! und die **Schiene** (`mit_rechner`, M5-4) — auf der Schiene fuehrt
//! eine [`Rechner`]-Maschine jeden Schritt als Zug aus. Beide Wege
//! rechnen bitgleich (von der M5-2-Randwacht gehalten), also muss
//! auch die Rede bitgleich sein; die Maschine benennt sich, damit die
//! Meldung ehrlich sagt, wer gerechnet hat.
//!
//! Keine Uhr, kein Takt: die Schleife haelt ein stehender Zeiger, die
//! Grenzen sind Schritt- und Schlauchzahl (die Quota des Dienstes
//! begrenzt das Schrittbudget von oben). Ein Fehlerpfad benennt sich;
//! der Sprecher ruft nie ein Panic.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use core::sync::atomic::AtomicBool;

use crate::bpe::Vokabel;
use crate::dienst::{RedeFehler, Redner};
use crate::geraet::{Rechner, Schlauchwerk};
use crate::sammler::{generiere, generiere_schiene, Grenze, Sammler, SammlerArt, Zufall};
use crate::vorwaerts::{Modell, Schlauch};

/// Ein Redner auf einem GGUF-Bild: Modell, Vokabel und ein Schlauch
/// (direkter Pfad) oder ein Schienen-Werk samt Maschine, der ueber alle
/// Bitten desselben Dienstlebens wandert (jede Rede beginnt mit leerem
/// Schlauch — keine Rede steckt der naechsten in den Kopf).
pub struct Sprecher {
    modell: Modell,
    vokabel: Vokabel,
    /// Direkter Pfad: der Rust-`Schlauch`. Auf der Schiene lebt der
    /// Schlauch in den Maschinen-Puffern — dieser hier bleibt fort.
    schlauch: Option<Schlauch>,
    /// Schienenweg (M5-4): Maschine und ihr Schlauch-Werk; beim
    /// direkten Pfad beide `None`.
    rechner: Option<Box<dyn Rechner>>,
    werk: Option<Schlauchwerk>,
}

impl Sprecher {
    /// Ein Bild (volle GGUF-Bytes) als Redner aufrichten — direkter
    /// Vorwaertspfad. Jeder Widerspruch — Kopf, Gewichte, Vokabel,
    /// Schlauch — wird ein benannter Text, nie ein Panic. `kapazitaet`
    /// ist die Zahl der Schlauch-Stellungen (Kontextgrenze ueber alle
    /// Bitten).
    pub fn neu(bild: &[u8], kapazitaet: usize) -> Result<Sprecher, String> {
        let (modell, vokabel) = aufrichten(bild)?;
        let schlauch = modell
            .schlauch(kapazitaet)
            .map_err(|f| format!("der Schlauch spricht ab — {f:?}"))?;
        Ok(Sprecher {
            modell,
            vokabel,
            schlauch: Some(schlauch),
            rechner: None,
            werk: None,
        })
    }

    /// Dasselbe Bild, aber die Rede laeuft ueber die **Schiene** (M5-4):
    /// die Maschine fuehrt jeden Vorwaertsschritt als Zug aus und legt
    /// die Gewichte in ihre eigenen Puffer. Der Schlauch lebt in der
    /// Maschine, nicht im Rust-`Schlauch` — darum wird hier keiner
    /// angelegt. Die Maschine benennt sich selbst — so sagt die Meldung,
    /// wer wirklich gerechnet hat.
    pub fn mit_rechner(
        bild: &[u8],
        kapazitaet: usize,
        mut rechner: Box<dyn Rechner>,
    ) -> Result<Sprecher, String> {
        let (modell, vokabel) = aufrichten(bild)?;
        let werk = modell
            .schiene(&mut *rechner, kapazitaet)
            .map_err(|f| format!("die Schiene spricht ab — {f:?}"))?;
        Ok(Sprecher {
            modell,
            vokabel,
            schlauch: None,
            rechner: Some(rechner),
            werk: Some(werk),
        })
    }

    /// Die Vokabel-Ansicht (für den Karten-/Protokoll-Blick des Kernels).
    pub fn vokabel(&self) -> &Vokabel {
        &self.vokabel
    }

    /// Laeuft die Rede ueber die Schiene (ein Geraet traegt sie)?
    pub fn auf_schiene(&self) -> bool {
        self.rechner.is_some()
    }

    /// Wer traegt die Rede: der Name der Maschine oder der direkte Pfad.
    /// Fuer die Beweis-Zeile des Kernels — sie nennt die Wahrheit, nicht
    /// einen Wunsch.
    pub fn maschine(&self) -> &str {
        match &self.rechner {
            Some(r) => r.maschine(),
            None => "direkter Vorwaertspfad",
        }
    }
}

/// Die gemeinsame Aufrichtung beider Wege: Kopf lesen, Gewichte und
/// Vokabel darauflegen. Der Schlauch (je nach Weg Rust-`Schlauch` oder
/// Maschinen-Werk) kommt beim Aufrufer. Jeder Schritt benennt seinen
/// Grund; ein Panic kommt nicht vor.
fn aufrichten(bild: &[u8]) -> Result<(Modell, Vokabel), String> {
    let kopf = crate::gguf::lesen(bild).map_err(|f| format!("der Kopf spricht ab — {f:?}"))?;
    let modell =
        Modell::aus_kopf(&kopf, bild).map_err(|f| format!("die Gewichte sprechen ab — {f:?}"))?;
    let vokabel =
        Vokabel::aus_kopf(&kopf).map_err(|f| format!("die Vokabel spricht ab — {f:?}"))?;
    Ok((modell, vokabel))
}

impl Redner for Sprecher {
    fn rede(
        &mut self,
        _wer: u64,
        bitte: &str,
        randen: usize,
    ) -> Result<(String, usize), RedeFehler> {
        let anfang = self
            .vokabel
            .kode(bitte)
            .map_err(|f| RedeFehler(format!("die Bitte ist nicht zahlbar — {f:?}")))?;
        if anfang.is_empty() {
            return Err(RedeFehler(String::from(
                "die Bitte traegt kein Token — ohne Anfang keine Rede.",
            )));
        }
        let mut sammler = Sammler {
            art: SammlerArt::Gierig,
            zufall: Zufall::neu(0),
        };
        let grenze = Grenze {
            schritte: randen,
            takte: u64::MAX,
        };
        let abbruch = AtomicBool::new(false);
        let mut uhr = || 0u64; // stehende Uhr — Grenzen sind Zahl und Schlauch
        let wurf = match (&mut self.rechner, &mut self.werk) {
            (Some(rechner), Some(werk)) => {
                werk.fuellen = 0; // der Maschinen-Schlauch leert sich je Rede
                generiere_schiene(
                    &self.modell,
                    &self.vokabel,
                    werk,
                    &mut **rechner,
                    &anfang,
                    &mut sammler,
                    &grenze,
                    &mut uhr,
                    &abbruch,
                )
            }
            _ => {
                let Some(schlauch) = self.schlauch.as_mut() else {
                    return Err(RedeFehler(String::from(
                        "der direkte Pfad traegt keinen Schlauch — Sprecher-Bau fehlerhaft.",
                    )));
                };
                schlauch.leeren();
                generiere(
                    &self.modell,
                    &self.vokabel,
                    schlauch,
                    &anfang,
                    &mut sammler,
                    &grenze,
                    &mut uhr,
                    &abbruch,
                )
            }
        };
        match wurf {
            Ok(auswurf) => Ok((auswurf.texte, auswurf.folgen.len())),
            Err(f) => Err(RedeFehler(format!("der Vorwärtspfad sprach ab — {f:?}"))),
        }
    }
}
