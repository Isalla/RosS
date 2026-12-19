//! Der Fensterstapel: eine **geordnete** Liste von Fenstern, hinten liegt
//! das unterste, vorn das oberste. Nur ein Fenster hat den Fokus — und der
//! Fokus ist immer das vorderste Fenster (Ross kennt keinen Fokus im
//! Verborgenen: §21, was bedienbar sein soll, muss sichtbar sein).
//!
//! Zeichnen malt von hinten nach vorn; Überlappung entscheidet die Ordnung,
//! nicht die Zeit. Klick (Trefferprobe) trifft das **vorderste** Fenster,
//! das den Punkt enthält — was man sieht, trifft man.
//!
//! Multihead (M5-3): jedes Fenster **haengt an einem Kopf**
//! ([`crate::koepfe`]) und spricht logische Koordinaten *seines* Kopfes;
//! [`Stapel::zeichne_kopf`] malt nur die Fenster dieses Kopfes, in der
//! HiDPI-Stufe des Kopfes. Faellt der Kopf fort, holt [`Stapel::bergen`]
//! die Fenster auf den groessten verbleibenden — und der Fokus folgt
//! dem Sichtbaren, nie dem Besitzeintrag.

use alloc::string::String;
use alloc::vec::Vec;

use crate::flaeche::{Farbe, Flaeche, DUNKEL, FOKUS, KOERPER, RAND, TITEL};
use crate::koepfe::{Köpfe, KEIN_KOPF};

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

/// Ein Fenster: Ort, Größe, Titel, Körperfarbe — und der Kopf, an dem
/// es hängt (logische Koordinaten *seines* Kopfes; [`KEIN_KOPF`] =
/// obdachlos, unsichtbar bis zur Bergung). Der Inhalt kommt aus
/// `rossgui` (M3-3 malt ihn hier hinein); der Stapel trägt nur die Hülle.
#[derive(PartialEq, Eq, Debug, Clone)]
pub struct Fenster {
    pub id: u64,
    pub titel: String,
    /// Oberkante links auf dem Kopf (logisch).
    pub x: u32,
    pub y: u32,
    pub breite: u32,
    pub höhe: u32,
    /// Körperfarbe (der Inhalt liegt später darüber).
    pub körper: Farbe,
    /// Kopf-Id, an dem dieses Fenster haengt; [`KEIN_KOPF`] = obdachlos.
    pub kopf: u64,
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
            kopf: KEIN_KOPF,
        }
    }

    /// Fenster, das von vornherein an einem Kopf haengt (M5-3).
    pub fn auf_kopf(
        id: u64,
        titel: &str,
        x: u32,
        y: u32,
        breite: u32,
        höhe: u32,
        kopf: u64,
    ) -> Self {
        Self {
            kopf,
            ..Self::neu(id, titel, x, y, breite, höhe)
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
    /// **Grenze (M5-3, ehrlich benannt):** die Trefferprobe ist
    /// kopf-blind — sie vergleicht logische Koordinaten quer durch alle
    /// Fenster. Solange kein Zeiger-Treiber existiert (M6/M7), ruft sie
    /// nur der Einkopf-Pfad; mit dem Zeiger kommt die Kopf-Vorsonde
    /// (Wandpunkt → Kopf über [`crate::koepfe::Köpfe::punkt_auf_kopf`],
    /// dann Probe gegen dessen Fenster in dessen Logik).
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

    /// Grundfarbe über die ganze Fläche (Einkopf-Sitte; Multihead:
    /// erst das Tapet des Kopfes, dann [`zeichne_fenster`](Self::zeichne_fenster)).
    pub fn zeichne_grund(&self, fläche: &mut Flaeche) {
        fläche.rechteck(0, 0, fläche.breite(), fläche.höhe(), DUNKEL);
    }

    /// Fenster malen, von hinten nach vorn: `kopf = None` malt alle
    /// Fenster (Einkopf-Sitte), sonst nur die an diesem Kopf
    /// hängenden. `skala` ist die HiDPI-Stufe des Kopfes (0 zählt
    /// als 1). Jedes Fenster = Körper, Titelband mit Titel,
    /// Einfassung — Gold bei Fokus, Grau sonst.
    pub fn zeichne_fenster(&self, fläche: &mut Flaeche, kopf: Option<u64>, skala: u32) {
        let s = skala.max(1);
        for f in &self.fenster {
            if kopf.is_some_and(|k| f.kopf != k) {
                continue;
            }
            let (x, y) = (f.x.saturating_mul(s), f.y.saturating_mul(s));
            let (b, h) = (f.breite.saturating_mul(s), f.höhe.saturating_mul(s));
            fläche.rechteck(x, y, b, h, f.körper);
            fläche.rechteck(x, y, b, TITEL_BAND.saturating_mul(s), TITEL);
            let textx = f.x.saturating_add(2).saturating_mul(s);
            let texty = f.y.saturating_add(1).saturating_mul(s);
            fläche.text_geskaliert(textx, texty, &f.titel, crate::flaeche::TEXT, s);
            let ring = if self.fokus == Some(f.id) {
                FOKUS
            } else {
                RAND
            };
            // Linienstärke `s`: s konzentrische Ränder, je einer
            // eingerückt — bei s = 1 genau die eine Einfassung von jeher.
            for li in 0..s {
                let kante = 2 * li;
                if b <= kante || h <= kante {
                    break;
                }
                fläche.rand(
                    x.saturating_add(li),
                    y.saturating_add(li),
                    b - kante,
                    h - kante,
                    ring,
                );
            }
        }
    }

    /// Einkopf-Sitte: Grund + alle Fenster, Stufe 1.
    pub fn zeichne(&self, fläche: &mut Flaeche) {
        self.zeichne_grund(fläche);
        self.zeichne_fenster(fläche, None, 1);
    }

    /// Multihead (M5-3): Grund + nur die Fenster dieses Kopfes, in
    /// der HiDPI-Stufe des Kopfes. Die Fläche ist das physische
    /// Pixelmaß des Kopfes.
    pub fn zeichne_kopf(&self, fläche: &mut Flaeche, köpfe: &Köpfe, id: u64) {
        let skala = köpfe.kopf(id).map(|k| k.modus.hidpi).unwrap_or(1);
        self.zeichne_grund(fläche);
        self.zeichne_fenster(fläche, Some(id), skala);
    }

    /// Fenster an einen anderen Kopf (oder auf `KEIN_KOPF`) legen;
    /// die Koordinaten bleiben logisch — der neue Kopf gilt mit
    /// eigener Größe und Stufe.
    pub fn setze_kopf(&mut self, id: u64, kopf: u64) -> Result<(), Fehler> {
        let f = self
            .fenster
            .iter_mut()
            .find(|f| f.id == id)
            .ok_or(Fehler::FensterFehlt)?;
        f.kopf = kopf;
        Ok(())
    }

    /// Zahl obdachloser Fenster (ohne Kopf → nirgends sichtbar).
    pub fn obdachlose(&self) -> usize {
        self.fenster.iter().filter(|f| f.kopf == KEIN_KOPF).count()
    }

    /// Hotplug-Bergung: alle Fenster, deren Kopf fort ist (oder die
    /// nie einen hatten), wandern auf den groessten verbleibenden
    /// Kopf — geklemmt, damit sie passen. Gibt es keinen Kopf,
    /// bleiben sie obdachlos; der Wirt gibt die Sitzung an die
    /// Konsole zurueck. Rueckgabe: Zahl der Umgezogenen.
    /// §21: sitzt der Fokus auf einem obdachlosen Fenster, wandert
    /// er zum vordersten sichtbaren — bedienbar ist nur, was man sieht.
    pub fn bergen(&mut self, köpfe: &Köpfe) -> usize {
        let ziel = köpfe.grösster();
        let mut umzüge = 0usize;
        for f in &mut self.fenster {
            let obdachlos = f.kopf == KEIN_KOPF || köpfe.kopf(f.kopf).is_none();
            if !obdachlos {
                continue;
            }
            let (Some(z), Some(k)) = (ziel, ziel.and_then(|z| köpfe.kopf(z))) else {
                f.kopf = KEIN_KOPF;
                continue;
            };
            let lb = k.logik_breite().max(1);
            let lh = k.logik_höhe().max(1);
            f.breite = f.breite.min(lb);
            f.höhe = f.höhe.min(lh);
            f.x = f.x.min(lb - f.breite);
            f.y = f.y.min(lh - f.höhe);
            if f.kopf != z {
                umzüge += 1;
            }
            f.kopf = z;
        }
        let fokus_obdachlos = self
            .fokus
            .and_then(|id| self.fenster.iter().find(|f| f.id == id))
            .is_some_and(|f| f.kopf == KEIN_KOPF);
        if fokus_obdachlos {
            self.fokus = self
                .fenster
                .iter()
                .rev()
                .find(|f| f.kopf != KEIN_KOPF)
                .map(|f| f.id);
        }
        umzüge
    }
}
