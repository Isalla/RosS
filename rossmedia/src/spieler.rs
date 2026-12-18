//! Der Spieler: zaehlt Rahmen durch ein [`Wav`] und liefert sie dem
//! Mischer als Stereo-Paare. Reiner Zustand — kein Geraet, kein Drucker.
//!
//! Abstrakte Abtastraten bis 192 kHz, Rahmen bis usize::MAX; der Spieler
//! haelt nur Position und meldepflichtige Zaehler.

use crate::wav::Wav;

/// Ein abspielbares Stueck mit Lesezeiger.
pub struct Spieler<'a> {
    stueck: &'a Wav,
    /// Naechster zu liefernder Rahmen.
    poz: usize,
    /// Aufgerufen, wenn hinter dem letzten Rahmen gelechzt wurde.
    fertig_gemeldet: bool,
}

impl<'a> Spieler<'a> {
    /// Spieler auf ein Stueck ansetzen (Position 0).
    pub fn neu(stueck: &'a Wav) -> Self {
        Self {
            stueck,
            poz: 0,
            fertig_gemeldet: false,
        }
    }

    /// Gesamtzahl der Rahmen.
    pub fn laenge(&self) -> usize {
        self.stueck.rahmen_zahl()
    }

    /// Noch zu spielende Rahmen.
    pub fn verbleibend(&self) -> usize {
        self.laenge().saturating_sub(self.poz)
    }

    /// Fortschritt in Promille (0..=1000).
    pub fn promille(&self) -> u16 {
        let gesamt = self.laenge();
        if gesamt == 0 {
            return 1000;
        }
        ((self.poz as u64 * 1000) / gesamt as u64).min(1000) as u16
    }

    /// Naechsten Stereo-Rahmen liefern. Am Ende: None und (einmalig)
    /// Fertig-Meldung.
    pub fn naechster(&mut self) -> Option<[i16; 2]> {
        if self.poz >= self.laenge() {
            self.fertig_gemeldet = true;
            return None;
        }
        let r = self.stueck.rahmen(self.poz);
        if r.is_some() {
            self.poz += 1;
        } else {
            self.fertig_gemeldet = true;
        }
        r
    }

    /// Das Stueck ist zu Ende (und es wurde mindestens einmal gelechzt).
    pub fn ist_fertig(&self) -> bool {
        self.fertig_gemeldet
    }

    /// Zurueck auf Position 0.
    pub fn sprung_an_den_anfang(&mut self) {
        self.poz = 0;
        self.fertig_gemeldet = false;
    }
}
