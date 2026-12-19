//! Compute-Schiene (M5-2) — der Vertrag, dem eine Rechenmaschine
//! genuegen muss, die den Vorwaertspfad uebernimmt.
//!
//! Drei Stuecke, wie sie jede Maschine (CPU, ICD, Passthrough-GPU)
//! bieten kann: **Puffer** (Gastgeber fuer Gewichte, Zustande,
//! Ergebnisse), **Kommando-Zug** (die Schaar fester Rechenbefehle, in
//! Reihenfolge ausgefuehrt) und **Ruecklesepfad** (was der Wirt
//! zurueckfordert). Der Zahlweg ist in jedem Befehl auf Ross' Sitte
//! festgenagelt: Summen laufen links nach rechts, Zwischenschritt ist
//! f32, Transzendentes traegt Bitgleichheit mit `math` — eine
//! Maschine, die dem nicht bitgenau folgt, meldet es benannt, statt
//! zu raten.
//!
//! Die `CpuRechner` erfuellt den Vertrag als **Referenz**: sie ruft
//! dieselben Hilfswerke wie der direkte Pfad, nur ueber Puffernummern
//! und Zug. Das ist die Messlatte — echte Geraete (M6) muessen gegen
//! sie bitgenau bestehen, und ein Fehlwurf bleibt ein benannter
//! Fehlerpfad, nie ein halbes Ergebnis. Ein Fehlerplan laesst die
//! Maschine an einer bestimmten Zugstelle abbrechen — die Probe der
//! Fehlerpfade, ohne dass dafuer eine zweite Maschine noetig waere.

use alloc::vec;
use alloc::vec::Vec;

/// Nummer eines Puffers bei der Maschine.
pub type Puffer = usize;

/// Warum eine Maschine ablehnt — jeder Fall benannt, kein Raten.
#[derive(PartialEq, Eq, Debug, Clone)]
pub enum RechnerFehler {
    /// Die Maschine rechnet nicht (kein Geraet, kein ICD, Probe falsch)
    /// — der Grund nennt die Abtastung.
    KeinGeraet(&'static str),
    /// Ein Befehl nennt eine Puffer-Nummer, die die Maschine nie gab.
    PufferFehlt(Puffer),
    /// Der Befehl will weiter lesen oder schreiben, als der Puffer traegt.
    PufferZuKlein {
        puffer: Puffer,
        gebraucht: usize,
        hat: usize,
    },
    /// Felder des Befehls widersprechen einander (Nullweite, Nullreihe,
    /// fremdes Mass).
    Masse(&'static str),
    /// Die Maschine sagt beim Anlegen Nein (Platte voll).
    Speicher,
    /// Die Maschine bricht einen Zug ab (Geraet fort, Takt verloren) —
    /// benannt, damit der Pfad auf die Referenz zurueckfaellt.
    Abgerissen(&'static str),
}

/// Ein Rechenbefehl. Jede Teilung traegt ihre Laenge im Befehl — die
/// Maschine prueft sie gegen ihre Puffer, bevor sie ruehrt. Die
/// Rechenordnung ist Vorgabe: jedes Glied entspricht genau einem
/// Schritt des direkten Vorwaertspfads, damit die Gleichheit am Bit
/// haelt.
#[derive(PartialEq, Debug, Clone)]
pub enum Befehl {
    /// ziel[0..zeilen] = matte[matte_ab..] (zeilen Reihen zu spalten
    /// Spalten, zeilenweise) · x[x_ab..].
    ZeilenProdukt {
        matte: Puffer,
        matte_ab: usize,
        zeilen: usize,
        spalten: usize,
        x: Puffer,
        x_ab: usize,
        ziel: Puffer,
    },
    /// ziel[0..zeilen] = (matte[matte_ab + t*schritt .. +spalten] ·
    /// x[x_ab..]) * kehr — die Anschlagzeile des Schlauchs: Reihen mit
    /// Abstand, ohne Umweg ueber eine Kopie.
    ZeigerFenster {
        matte: Puffer,
        matte_ab: usize,
        schritt: usize,
        zeilen: usize,
        spalten: usize,
        x: Puffer,
        x_ab: usize,
        kehr: f32,
        ziel: Puffer,
    },
    /// ziel[0..laenge] = x · rsqrt(mean(x²) + rand) · gewicht —
    /// llama-Sitte, Summe links nach rechts.
    MittelRms {
        x: Puffer,
        gewicht: Puffer,
        gewicht_ab: usize,
        laenge: usize,
        rand: f32,
        ziel: Puffer,
    },
    /// ziel[2j], ziel[2j+1] = sin/cos(stellung · stufe[j]) — die
    /// Drehung einer Stellung; bitgleich zu `math::sin_cos`.
    Drehung {
        stellung: f32,
        stufen: Puffer,
        anzahl: usize,
        ziel: Puffer,
    },
    /// RoPE ueber `rotate_half`: werte[ab..ab+laenge] wird gedreht und
    /// nach ziel[0..laenge] gelegt; die Drehungstafel traegt halbe
    /// Sinus/Cosinus-Paare.
    Drehe {
        werte: Puffer,
        ab: usize,
        laenge: usize,
        halbe: usize,
        drehung: Puffer,
        ziel: Puffer,
    },
    /// Weichmax ueber werte[ab..ab+laenge] (Ortsbrauch des direkten
    /// Pfads: Spitze, e-Reihe, Norm).
    Weichmax {
        werte: Puffer,
        ab: usize,
        laenge: usize,
    },
    /// ziel[0..laenge] = silu(tor) · heben, Element fuer Element.
    SwiGlu {
        tor: Puffer,
        heben: Puffer,
        laenge: usize,
        ziel: Puffer,
    },
    /// ziel[ziel_ab..] += kehr · quelle[quelle_ab..]; die Zahl kehr
    /// liest die Maschine bei der Arbeit aus kehr_aus[kehr_ab] — ein
    /// Wert, den der Wirt nicht kennen kann, weil die Rechnung ihn
    /// selbst erzeugte (die Anschlag-Gewichte nach dem Weichmax).
    AnteilAdd {
        quelle: Puffer,
        quelle_ab: usize,
        kehr_aus: Puffer,
        kehr_ab: usize,
        laenge: usize,
        ziel: Puffer,
        ziel_ab: usize,
    },
    /// ziel[ziel_ab..ziel_ab+laenge] += quelle[ab..] — der Restadder.
    Addier {
        quelle: Puffer,
        ab: usize,
        laenge: usize,
        ziel: Puffer,
        ziel_ab: usize,
    },
    /// ziel[ziel_ab..ziel_ab+laenge] = quelle[quelle_ab..] — Reihe
    /// umheben (Einbettung, Schlauchzeile).
    Kopieren {
        quelle: Puffer,
        quelle_ab: usize,
        laenge: usize,
        ziel: Puffer,
        ziel_ab: usize,
    },
    /// puffer[ab..ab+laenge] = 0 — den Satz vor neuer Stellung leeren.
    Leeren {
        puffer: Puffer,
        ab: usize,
        laenge: usize,
    },
    /// Zaun des Zug-Endes: nichts fuehrt mehr, was nicht hier steht —
    /// der Ruecklesepfad darf erst dahinter lesen.
    Warten,
}

/// Eine Rechenmaschine: Puffer, Kommando-Zug, Ruecklesepfad.
pub trait Rechner {
    /// Name der Maschine fuer jede Meldung ("cpu-referenz", spaeter
    /// das Geraet).
    fn maschine(&self) -> &str;
    /// Puffer mit `elemente` Plaetzen anlegen; die Maschine nennt die
    /// Nummer.
    fn puffer_anlegen(&mut self, elemente: usize) -> Result<Puffer, RechnerFehler>;
    /// Wirt → Maschine.
    fn uebergeben(&mut self, puffer: Puffer, ab: usize, daten: &[f32])
        -> Result<(), RechnerFehler>;
    /// Den Zug in Reihenfolge ausfuehren; der erste Fehlgriff haelt
    /// ein und wird benannt.
    fn ausfuehren(&mut self, zug: &[Befehl]) -> Result<(), RechnerFehler>;
    /// Maschine → Wirt (Ruecklesepfad).
    fn ruecklesen(&mut self, puffer: Puffer, laenge: usize) -> Result<Vec<f32>, RechnerFehler>;
}

/// Puffer-Plan eines Vorwaertslaufs: reine Nummern, Reihenfolge
/// festgelegt, damit Aufbau und Befehle dieselbe Sprache reden.
#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub struct SchienenPlan {
    pub einbettung: Puffer,
    pub end_norm: Puffer,
    pub ausgabe: Puffer,
    pub stufen: Puffer,
    pub norm_att: Puffer,
    pub norm_ffn: Puffer,
    pub frage: Puffer,
    pub schluessel: Puffer,
    pub wert: Puffer,
    pub antwort: Puffer,
    pub tor: Puffer,
    pub heben: Puffer,
    pub senken: Puffer,
    pub schlauch_k: Puffer,
    pub schlauch_v: Puffer,
    pub x: Puffer,
    pub h: Puffer,
    pub q: Puffer,
    pub k: Puffer,
    pub v: Puffer,
    pub satz: Puffer,
    pub u: Puffer,
    pub g: Puffer,
    pub scores: Puffer,
    pub drehung: Puffer,
    pub ausgang: Puffer,
    pub logits: Puffer,
}

/// Der laufende Schlauch der Maschine: Puffer-Plan, Fuellstand und
/// bestelltes Mass. Die Schiene haelt keine Rechenwerke — die liegen
/// bei der Maschine, die sie bedient.
#[derive(Debug, Clone)]
pub struct Schlauchwerk {
    pub plan: SchienenPlan,
    pub fuellen: usize,
    pub kapazitaet: usize,
}

/// Die Referenz-Maschine: fuehrt jeden Befehl mit denselben
/// Hilfswerken aus wie der direkte Vorwaertspfad — bitgenau per Bau.
#[derive(Default)]
pub struct CpuRechner {
    puffer: Vec<Vec<f32>>,
    /// (Zaehler-Stand, Fehler): beim Befehl mit dieser Nummer bricht
    /// die Maschine ab — nur fuer Proben der Fehlerpfade.
    fehlerplan: Option<(usize, RechnerFehler)>,
    zaehler: usize,
}

impl CpuRechner {
    /// Die blanke Referenz.
    pub fn neu() -> Self {
        Self::default()
    }

    /// Maschine mit Fehlerplan: der `n`-te Befehl (0 gezaehlt) wird
    /// mit `grund` abgewiesen, als waere das Geraet fort.
    pub fn mit_fehlerplan(n: usize, grund: RechnerFehler) -> Self {
        CpuRechner {
            fehlerplan: Some((n, grund)),
            ..Self::default()
        }
    }

    /// Anzahl ausgefuehrter Befehle (ueber alle Zuege) — Beweismittel
    /// dafuer, dass der Zug wirklich lief.
    pub fn gearbeiten(&self) -> usize {
        self.zaehler
    }

    /// Pruefen, dass `puffer[ab..ab+laenge]` innerhalb liegt.
    fn rand(&self, puffer: Puffer, ab: usize, laenge: usize) -> Result<usize, RechnerFehler> {
        let hat = self
            .puffer
            .get(puffer)
            .map(Vec::len)
            .ok_or(RechnerFehler::PufferFehlt(puffer))?;
        let ende = ab
            .checked_add(laenge)
            .ok_or(RechnerFehler::Masse("Puffer-Ende uebersteigt"))?;
        if ende > hat {
            return Err(RechnerFehler::PufferZuKlein {
                puffer,
                gebraucht: ende,
                hat,
            });
        }
        Ok(ende)
    }

    /// Zahl aus einer Pufferstelle lesen (die Anschlag-Gewichte).
    fn zahl(&self, puffer: Puffer, ab: usize) -> Result<f32, RechnerFehler> {
        self.rand(puffer, ab, 1)?;
        Ok(self.puffer[puffer][ab])
    }

    /// Einen Befehl ausfuehren — jeder Pfad erst durch die Randwacht.
    /// Quellen werden stets zuerst als eigene Werte gesichert, damit
    /// quellgleiche Ziel-Puffer (Drehe auf sich selbst) nicht ins
    /// Leere greifen.
    fn einzel(&mut self, befehl: &Befehl) -> Result<(), RechnerFehler> {
        match befehl {
            Befehl::ZeilenProdukt {
                matte,
                matte_ab,
                zeilen,
                spalten,
                x,
                x_ab,
                ziel,
            } => {
                if *spalten == 0 || *zeilen == 0 {
                    return Err(RechnerFehler::Masse("ZeilenProdukt ohne Mass"));
                }
                self.rand(*x, *x_ab, *spalten)?;
                self.rand(*matte, *matte_ab, zeilen.saturating_mul(*spalten))?;
                self.rand(*ziel, 0, *zeilen)?;
                let mattd = self.puffer[*matte][*matte_ab..*matte_ab + zeilen * spalten].to_vec();
                let xd = self.puffer[*x][*x_ab..*x_ab + *spalten].to_vec();
                let mut out = vec![0.0f32; *zeilen];
                crate::vorwaerts::zeilen_prod(&mattd, *zeilen, *spalten, &xd, &mut out);
                self.puffer[*ziel][..*zeilen].copy_from_slice(&out);
                Ok(())
            }
            Befehl::ZeigerFenster {
                matte,
                matte_ab,
                schritt,
                zeilen,
                spalten,
                x,
                x_ab,
                kehr,
                ziel,
            } => {
                if *spalten == 0 || *zeilen == 0 {
                    return Err(RechnerFehler::Masse("ZeigerFenster ohne Mass"));
                }
                self.rand(*x, *x_ab, *spalten)?;
                let strecke = (zeilen - 1)
                    .checked_mul(*schritt)
                    .and_then(|g| g.checked_add(*spalten))
                    .ok_or(RechnerFehler::Masse("Fenster-Ende uebersteigt"))?;
                self.rand(*matte, *matte_ab, strecke)?;
                self.rand(*ziel, 0, *zeilen)?;
                let fen = self.puffer[*matte][*matte_ab..*matte_ab + strecke].to_vec();
                let xd = self.puffer[*x][*x_ab..*x_ab + *spalten].to_vec();
                let mut out = vec![0.0f32; *zeilen];
                for (t, wertung) in out.iter_mut().enumerate() {
                    let grund = t * *schritt;
                    *wertung =
                        crate::vorwaerts::malnahme(&fen[grund..grund + *spalten], &xd) * *kehr;
                }
                self.puffer[*ziel][..*zeilen].copy_from_slice(&out);
                Ok(())
            }
            Befehl::MittelRms {
                x,
                gewicht,
                gewicht_ab,
                laenge,
                rand,
                ziel,
            } => {
                if *laenge == 0 {
                    return Err(RechnerFehler::Masse("MittelRms ohne Breite"));
                }
                self.rand(*x, 0, *laenge)?;
                self.rand(*gewicht, *gewicht_ab, *laenge)?;
                self.rand(*ziel, 0, *laenge)?;
                let xd = self.puffer[*x][..*laenge].to_vec();
                let gd = self.puffer[*gewicht][*gewicht_ab..*gewicht_ab + *laenge].to_vec();
                let mut out = vec![0.0f32; *laenge];
                crate::vorwaerts::mittel_rms(&xd, &gd, *rand, &mut out);
                self.puffer[*ziel][..*laenge].copy_from_slice(&out);
                Ok(())
            }
            Befehl::Drehung {
                stellung,
                stufen,
                anzahl,
                ziel,
            } => {
                self.rand(*stufen, 0, *anzahl)?;
                self.rand(*ziel, 0, anzahl.saturating_mul(2))?;
                let sd = self.puffer[*stufen][..*anzahl].to_vec();
                let mut out = vec![0.0f32; anzahl * 2];
                for (j, stufe) in sd.iter().enumerate() {
                    let (s, c) = crate::math::sin_cos(*stellung * *stufe);
                    out[2 * j] = s;
                    out[2 * j + 1] = c;
                }
                self.puffer[*ziel][..out.len()].copy_from_slice(&out);
                Ok(())
            }
            Befehl::Drehe {
                werte,
                ab,
                laenge,
                halbe,
                drehung,
                ziel,
            } => {
                if *halbe == 0 || *laenge == 0 || *laenge % (halbe * 2) != 0 {
                    return Err(RechnerFehler::Masse("Drehe ohne gleiches Paar"));
                }
                self.rand(*drehung, 0, halbe * 2)?;
                self.rand(*werte, *ab, *laenge)?;
                self.rand(*ziel, 0, *laenge)?;
                let wd = self.puffer[*werte][*ab..*ab + *laenge].to_vec();
                let dd: Vec<(f32, f32)> = (0..*halbe)
                    .map(|j| {
                        (
                            self.puffer[*drehung][2 * j],
                            self.puffer[*drehung][2 * j + 1],
                        )
                    })
                    .collect();
                let mut out = wd;
                crate::vorwaerts::drehe(&mut out, *halbe, &dd);
                self.puffer[*ziel][..*laenge].copy_from_slice(&out);
                Ok(())
            }
            Befehl::Weichmax { werte, ab, laenge } => {
                if *laenge == 0 {
                    return Err(RechnerFehler::Masse("Weichmax ohne Werte"));
                }
                let ende = self.rand(*werte, *ab, *laenge)?;
                let mut f = self.puffer[*werte][*ab..ende].to_vec();
                crate::vorwaerts::weichmax(&mut f);
                self.puffer[*werte][*ab..ende].copy_from_slice(&f);
                Ok(())
            }
            Befehl::SwiGlu {
                tor,
                heben,
                laenge,
                ziel,
            } => {
                if *laenge == 0 {
                    return Err(RechnerFehler::Masse("SwiGlu ohne Breite"));
                }
                self.rand(*tor, 0, *laenge)?;
                self.rand(*heben, 0, *laenge)?;
                self.rand(*ziel, 0, *laenge)?;
                let gd = self.puffer[*tor][..*laenge].to_vec();
                let ud = self.puffer[*heben][..*laenge].to_vec();
                let out: Vec<f32> = gd
                    .iter()
                    .zip(&ud)
                    .map(|(g, u)| crate::vorwaerts::silu(*g) * *u)
                    .collect();
                self.puffer[*ziel][..*laenge].copy_from_slice(&out);
                Ok(())
            }
            Befehl::AnteilAdd {
                quelle,
                quelle_ab,
                kehr_aus,
                kehr_ab,
                laenge,
                ziel,
                ziel_ab,
            } => {
                if *laenge == 0 {
                    return Err(RechnerFehler::Masse("AnteilAdd ohne Breite"));
                }
                let kehr = self.zahl(*kehr_aus, *kehr_ab)?;
                self.rand(*quelle, *quelle_ab, *laenge)?;
                self.rand(*ziel, *ziel_ab, *laenge)?;
                let qd = self.puffer[*quelle][*quelle_ab..*quelle_ab + *laenge].to_vec();
                let za = *ziel_ab;
                for (z, q) in self.puffer[*ziel][za..za + *laenge]
                    .iter_mut()
                    .zip(qd.iter())
                {
                    *z += kehr * *q;
                }
                Ok(())
            }
            Befehl::Addier {
                quelle,
                ab,
                laenge,
                ziel,
                ziel_ab,
            } => {
                self.rand(*quelle, *ab, *laenge)?;
                self.rand(*ziel, *ziel_ab, *laenge)?;
                let qd = self.puffer[*quelle][*ab..*ab + *laenge].to_vec();
                let za = *ziel_ab;
                for (z, q) in self.puffer[*ziel][za..za + *laenge]
                    .iter_mut()
                    .zip(qd.iter())
                {
                    *z += *q;
                }
                Ok(())
            }
            Befehl::Kopieren {
                quelle,
                quelle_ab,
                laenge,
                ziel,
                ziel_ab,
            } => {
                self.rand(*quelle, *quelle_ab, *laenge)?;
                self.rand(*ziel, *ziel_ab, *laenge)?;
                let qd = self.puffer[*quelle][*quelle_ab..*quelle_ab + *laenge].to_vec();
                let za = *ziel_ab;
                self.puffer[*ziel][za..za + *laenge].copy_from_slice(&qd);
                Ok(())
            }
            Befehl::Leeren { puffer, ab, laenge } => {
                let ende = self.rand(*puffer, *ab, *laenge)?;
                for z in &mut self.puffer[*puffer][*ab..ende] {
                    *z = 0.0;
                }
                Ok(())
            }
            Befehl::Warten => Ok(()),
        }
    }
}

impl Rechner for CpuRechner {
    fn maschine(&self) -> &str {
        "cpu-referenz"
    }

    fn puffer_anlegen(&mut self, elemente: usize) -> Result<Puffer, RechnerFehler> {
        self.puffer
            .try_reserve(1)
            .map_err(|_| RechnerFehler::Speicher)?;
        let mut p = Vec::new();
        if p.try_reserve_exact(elemente).is_err() {
            return Err(RechnerFehler::Speicher);
        }
        p.resize(elemente, 0.0);
        self.puffer.push(p);
        Ok(self.puffer.len() - 1)
    }

    fn uebergeben(
        &mut self,
        puffer: Puffer,
        ab: usize,
        daten: &[f32],
    ) -> Result<(), RechnerFehler> {
        let ende = self.rand(puffer, ab, daten.len())?;
        self.puffer[puffer][ab..ende].copy_from_slice(daten);
        Ok(())
    }

    fn ausfuehren(&mut self, zug: &[Befehl]) -> Result<(), RechnerFehler> {
        for befehl in zug {
            if let Some((n, grund)) = &self.fehlerplan {
                if *n == self.zaehler {
                    return Err(grund.clone());
                }
            }
            self.einzel(befehl)?;
            self.zaehler += 1;
        }
        Ok(())
    }

    fn ruecklesen(&mut self, puffer: Puffer, laenge: usize) -> Result<Vec<f32>, RechnerFehler> {
        let ende = self.rand(puffer, 0, laenge)?;
        Ok(self.puffer[puffer][..ende].to_vec())
    }
}
