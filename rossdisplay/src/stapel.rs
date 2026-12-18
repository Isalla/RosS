//! Der Fensterstapel: eine **geordnete** Liste von Fenstern, hinten liegt
//! das unterste, vorn das oberste. Nur ein Fenster hat den Fokus — und der
//! Fokus ist immer das vorderste Fenster (Ross kennt keinen Fokus im
//! Verborgenen: §21, was bedienbar sein soll, muss sichtbar sein).
//!
//! Zeichnen malt von hinten nach vorn; Überlappung entscheidet die Ordnung,
//! nicht die Zeit. Klick (Trefferprobe) trifft das **vorderste** Fenster,
//! das den Punkt enthält — was man sieht, trifft man.

use alloc::string::String;
use alloc::vec::Vec;

use crate::flaeche::{Farbe, Flaeche, DUNKEL, FOKUS, KOERPER, RAND, TITEL};

/// Höhe des Titelbands in Pixeln (eine Schriftzeile + Rand).
pub const TITEL_BAND: u32 = crate::font::ZELLE_HOEHE as u32 + 2;

#[derive(PartialEq, Eq, Debug, Clone)]
pub enum Fehler {
    /// Diese Id sitzt schon im Stapel — Fenster sind eindeutig.
    FensterVorhanden,
    /// Dieses Fenster gibt es nicht (mehr) im Stapel.
    FensterFehlt,
    /// Der Stapel ist leer; einen Fokus zu verteilen geht nicht.
    KeinFenster,
}

/// Ein Fenster: Ort, Größe, Titel, Körperfarbe. Der Inhalt kommt aus
/// `rossgui` (M3-3 malt ihn hier hinein); der Stapel trägt nur die Hülle.
#[derive(PartialEq, Eq, Debug, Clone)]
pub struct Fenster {
    pub id: u64,
    pub titel: String,
    /// Oberkante links auf der Fläche.
    pub x: u32,
    pub y: u32,
    pub breite: u32,
    pub höhe: u32,
    /// Körperfarbe (der Inhalt liegt später darüber).
    pub körper: Farbe,
}

impl Fenster {
    pub fn neu(id: u64, titel: &str, x: u32, y: u32, breite: u32, höhe: u32) -> Self {
        Self {
            id,
            titel: String::from(titel),
            x,
            y,
            breite,
            höhe,
            körper: KOERPER,
        }
    }

    /// Enthält dieses Fenster den Punkt (Trefferprobe)?
    pub fn enthält(&self, px: u32, py: u32) -> bool {
        px >= self.x
            && py >= self.y
            && px < self.x.saturating_add(self.breite)
            && py < self.y.saturating_add(self.höhe)
    }

    /// Die freie Körperfläche unter dem Titelband (wo M3-3 den Inhalt malt).
    pub fn körper_rect(&self) -> (u32, u32, u32, u32) {
        (
            self.x,
            self.y.saturating_add(TITEL_BAND),
            self.breite,
            self.höhe.saturating_sub(TITEL_BAND),
        )
    }
}

/// Der Stapel. Index 0 = unterstes, letzter Index = vorderstes Fenster.
#[derive(Default)]
pub struct Stapel {
    fenster: Vec<Fenster>,
    fokus: Option<u64>,
}

impl Stapel {
    pub fn neu() -> Self {
        Self::default()
    }

    /// Hinten einreihen; Ids sind eindeutig (sonst `FensterVorhanden`).
    /// Ein neues Fenster bekommt den Fokus.
    pub fn öffnen(&mut self, fenster: Fenster) -> Result<(), Fehler> {
        if self.fenster.iter().any(|f| f.id == fenster.id) {
            return Err(Fehler::FensterVorhanden);
        }
        self.fokus = Some(fenster.id);
        self.fenster.push(fenster);
        Ok(())
    }

    /// Schließen; das vorderste verbleibende Fenster erbt den Fokus.
    pub fn schließen(&mut self, id: u64) -> Result<Fenster, Fehler> {
        let idx = self
            .fenster
            .iter()
            .position(|f| f.id == id)
            .ok_or(Fehler::FensterFehlt)?;
        let fenster = self.fenster.remove(idx);
        if self.fokus == Some(id) {
            self.fokus = self.fenster.last().map(|f| f.id);
        }
        Ok(fenster)
    }

    /// Nach vorn holen (ohne Fokuswechsel, wenn ein anderer fokussiert ist —
    /// Anheften ist kein Klick).
    pub fn nach_vorne(&mut self, id: u64) -> Result<(), Fehler> {
        let idx = self
            .fenster
            .iter()
            .position(|f| f.id == id)
            .ok_or(Fehler::FensterFehlt)?;
        let fenster = self.fenster.remove(idx);
        self.fenster.push(fenster);
        Ok(())
    }

    /// Klick: vorderstes Fenster mit Punkt bekommt Fokus, `None` wenn
    /// keines trifft (Klick ins Leere löst den Fokus nicht — Ross hält
    /// den Fokus, wo er ist, bis ein Fenster ihn verdient).
    pub fn klicke(&mut self, px: u32, py: u32) -> Option<u64> {
        let idx = self.fenster.iter().rposition(|f| f.enthält(px, py))?;
        let id = self.fenster[idx].id;
        let fenster = self.fenster.remove(idx);
        self.fenster.push(fenster);
        self.fokus = Some(id);
        Some(id)
    }

    pub fn fokussiert(&self) -> Option<&Fenster> {
        let id = self.fokus?;
        self.fenster.iter().find(|f| f.id == id)
    }

    /// Fokus weiterschalten (Tab-Reihenfolge = Stapelordnung von hinten
    /// nach vorn; §21: ein Bedienweg ohne Maus).
    pub fn fokus_weiter(&mut self) -> Result<u64, Fehler> {
        if self.fenster.is_empty() {
            return Err(Fehler::KeinFenster);
        }
        let nächster = match self.fokus {
            Some(aktuell) => {
                let idx = self.fenster.iter().position(|f| f.id == aktuell);
                match idx {
                    Some(i) if i + 1 < self.fenster.len() => self.fenster[i + 1].id,
                    // Vom Vordersten wieder zum Hintersten — der Ring schließt.
                    _ => self.fenster[0].id,
                }
            }
            None => self.fenster[0].id,
        };
        self.fokus = Some(nächster);
        Ok(nächster)
    }

    /// Fenster bewegen; die Oberkante wird nie negativ (u32 kennt keine
    /// Welt hinter dem Rand).
    pub fn schieben(&mut self, id: u64, x: u32, y: u32) -> Result<(), Fehler> {
        let f = self
            .fenster
            .iter_mut()
            .find(|f| f.id == id)
            .ok_or(Fehler::FensterFehlt)?;
        f.x = x;
        f.y = y;
        Ok(())
    }

    pub fn fenster(&self) -> &[Fenster] {
        &self.fenster
    }

    pub fn finde(&self, id: u64) -> Option<&Fenster> {
        self.fenster.iter().find(|f| f.id == id)
    }

    pub fn zahl(&self) -> usize {
        self.fenster.len()
    }

    /// Malen: von hinten nach vorn. Jedes Fenster = Körper, Titelband mit
    /// Titel, Einfassung — Gold bei Fokus, Grau sonst.
    pub fn zeichne(&self, fläche: &mut Flaeche) {
        fläche.rechteck(0, 0, fläche.breite(), fläche.höhe(), DUNKEL);
        for f in &self.fenster {
            fläche.rechteck(f.x, f.y, f.breite, f.höhe, f.körper);
            fläche.rechteck(f.x, f.y, f.breite, TITEL_BAND, TITEL);
            let textx = f.x.saturating_add(2);
            let texty = f.y.saturating_add(1);
            fläche.text(textx, texty, &f.titel, crate::flaeche::TEXT);
            let ring = if self.fokus == Some(f.id) {
                FOKUS
            } else {
                RAND
            };
            fläche.rand(f.x, f.y, f.breite, f.höhe, ring);
        }
    }
}
