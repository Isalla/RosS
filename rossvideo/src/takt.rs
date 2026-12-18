//! Bild-Takt am Audio-Zähler (M3-6).
//!
//! Der Kern zählt die Proben, die der Audio-DMA wirklich verzehrt hat,
//! und dieser Rechner sagt dazu, welche Blende gilt: Blende `i` läuft
//! von Probe `i·schritt` bis `(i+1)·schritt`, mit `schritt = rate / fps`
//! (Ganzzahldivision — der Takt hinkt nie nach vorn, nur höchstens eine
//! Probe je Blende zurück). Ein Zähler, zwei Ausgänge: was man hört,
//! ist genau so weit wie das, was man sieht.
//!
//! Kein Panik, kein Raten: [`Takt::neu`] verwirft leere Filme und
//! unmögliche Raten mit `None`, und [`Takt::rahmen`] bleibt immer im
//! Film — auch bei Counter-Werten jenseits des Abspanns.

/// Blendensteller nach Probenzähler.
#[derive(Debug, Clone, Copy)]
pub struct Takt {
    /// Proben je Blende.
    schritt: u64,
    /// Zahl der Blenden des Films.
    anzahl: usize,
}

impl Takt {
    /// Takt aus Audio-Abtastrate (Proben/s), Bildrate (Blenden/s) und
    /// Blendenzahl. Nichts unter `1` ist ein Takt; wer `fps > rate`
    /// verlangt, bekommt keinen (None).
    pub fn neu(rate_hz: u32, fps: u32, rahmen: usize) -> Option<Takt> {
        if rate_hz == 0 || fps == 0 || rahmen == 0 {
            return None;
        }
        let schritt = u64::from(rate_hz) / u64::from(fps);
        if schritt == 0 {
            return None;
        }
        Some(Takt {
            schritt,
            anzahl: rahmen,
        })
    }

    /// Proben je Blende.
    pub fn schritt(&self) -> u64 {
        self.schritt
    }

    /// Blendenzahl des Films.
    pub fn anzahl(&self) -> usize {
        self.anzahl
    }

    /// Die Blende, die bei `proben` verzehrten Proben gilt — die letzte,
    /// wenn der Zähler über den Film hinausläuft.
    pub fn rahmen(&self, proben: u64) -> usize {
        let i = proben / self.schritt;
        if i >= self.anzahl as u64 {
            self.anzahl - 1
        } else {
            i as usize
        }
    }

    /// Gesamtdauer des Films in Proben.
    pub fn dauer_proben(&self) -> u64 {
        self.schritt.saturating_mul(self.anzahl as u64)
    }

    /// Ist der Film bei `proben` durch?
    pub fn fertig(&self, proben: u64) -> bool {
        proben >= self.dauer_proben()
    }

    /// Fortschritt in Promille der Dauer (für Anzeigen; nie über 1000).
    pub fn promille(&self, proben: u64) -> u32 {
        let dauer = self.dauer_proben().max(1);
        let p = u128::from(proben.min(dauer)) * 1000 / u128::from(dauer);
        p.min(1000) as u32
    }
}
