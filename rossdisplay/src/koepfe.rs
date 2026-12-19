//! Köpfe (M5-3): das Kopf-Register des Compositors — N Ausgänge,
//! jeder mit Maß und HiDPI-Stufe, an der Wand links nach rechts
//! aufgereiht. Fenster **hängen an genau einem Kopf**: sie sprechen
//! logische Koordinaten *ihres* Kopfes (physik ÷ HiDPI), und der
//! Compositor malt jedes Fenster nur dorthin. Ein Fenster, das über
//! den Rand seines Kopfes wächst, verliert Pixel — nie den Kopf.
//!
//! Hotplug ist der Alltag des Registers: `anlegen` meldet einen
//! gefundenen Ausgang an (auch spaet, nach der Konsole), `abmelden`
//! nimmt ihn fort; die Fenster des verlorenen Kopfes wandern auf den
//! grössten verbleibenden ([`crate::stapel::Stapel::bergen`]). Ist
//! kein Kopf mehr da, meldet das Register leer — der Wirt gibt die
//! Sitzung ehrlich an die Konsole zurück (§18), statt in eine
//! unsichtbare Wand zu malen.

use alloc::string::String;
use alloc::vec::Vec;

/// Obergrenze der Köpfe je Compositor — Ressourcenschutz, benannt.
pub const KOPF_OBERGRENZE: usize = 8;

/// Kein Kopf: ein obdachloses Fenster ist unsichtbar, bis eine
/// Bergung (`Stapel::bergen`) ihm einen gibt.
pub const KEIN_KOPF: u64 = u64::MAX;

/// Warum das Register ablehnt — jeder Fall benannt, kein Raten.
#[derive(PartialEq, Eq, Debug, Clone)]
pub enum KopfFehler {
    /// Diese Id sitzt schon an der Wand — Köpfe sind eindeutig.
    KopfVorhanden(u64),
    /// Diesen Kopf gibt es (nicht mehr) an der Wand.
    KopfFehlt(u64),
    /// Maß oder HiDPI-Stufe ist Null — ein Nichts-Kopf hängt nicht.
    Nullmaß(u64),
    /// `KOPF_OBERGRENZE` erreicht — der Compositor stapelt nicht unendlich.
    Obergrenze,
    /// Wandrechnung läuft über 32 Bit aus — so breite Tische nicht.
    Masse,
}

/// Modus eines Ausgangs: physisches Maß und ganzzahlige
/// Verstärkung. Logische Fläche ist `breite/hidpi × höhe/hidpi`.
#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub struct Modus {
    pub breite: u32,
    pub höhe: u32,
    /// HiDPI-Stufe: 1 = eins zu eins, 2 = doppelte Verstärkung …
    pub hidpi: u32,
}

/// Ein angemeldeter Ausgang: Id, Name, Modus und Wand-Ursprung.
/// Die Wand setzt der Registrator fest — Zeile von links nach rechts.
#[derive(PartialEq, Eq, Debug, Clone)]
pub struct Ausgang {
    pub id: u64,
    pub name: String,
    pub modus: Modus,
    /// linke Kante des Kopfes auf der virtuellen Wand.
    pub wand_x: u32,
    /// obere Kante (alle Köpfe hängen Kante an Kante auf Zeile 0).
    pub wand_y: u32,
}

impl Ausgang {
    /// Logische Breite: was ein Fenster an Koordinaten haben darf.
    pub fn logik_breite(&self) -> u32 {
        self.modus.breite / self.modus.hidpi
    }

    /// Logische Höhe, siehe [`logik_breite`](Self::logik_breite).
    pub fn logik_höhe(&self) -> u32 {
        self.modus.höhe / self.modus.hidpi
    }

    /// Trägt dieser Kopf ein logisches Fenster `x,y,breite×höhe`
    /// ganz? (Bergung klemmt sonst — hier wird nur gefragt.)
    pub fn trägt(&self, x: u32, y: u32, breite: u32, höhe: u32) -> bool {
        x.saturating_add(breite) <= self.logik_breite()
            && y.saturating_add(höhe) <= self.logik_höhe()
    }

    /// Punkt auf der Wand → liegt er auf diesem Kopf?
    fn deckt(&self, wx: u32, wy: u32) -> bool {
        wx >= self.wand_x
            && wx < self.wand_x.saturating_add(self.modus.breite)
            && wy >= self.wand_y
            && wy < self.wand_y.saturating_add(self.modus.höhe)
    }
}

/// Das Kopf-Register. Indexordnung = Wandordnung (links nach rechts).
#[derive(Default)]
pub struct Köpfe {
    köpfe: Vec<Ausgang>,
}

impl Köpfe {
    pub fn neu() -> Self {
        Self::default()
    }

    pub fn anzahl(&self) -> usize {
        self.köpfe.len()
    }

    /// Kein Kopf mehr — der Wirt weiss: Sitzung an die Konsole.
    pub fn ist_leer(&self) -> bool {
        self.köpfe.is_empty()
    }

    /// Ausgang anmelden; die Wand wird neu gesetzt (Zeile, Kante an
    /// Kante). Ids sind eindeutig, Maß muss maßvoll sein.
    pub fn anlegen(
        &mut self,
        id: u64,
        name: &str,
        breite: u32,
        höhe: u32,
        hidpi: u32,
    ) -> Result<(), KopfFehler> {
        if self.köpfe.iter().any(|k| k.id == id) {
            return Err(KopfFehler::KopfVorhanden(id));
        }
        if self.köpfe.len() >= KOPF_OBERGRENZE {
            return Err(KopfFehler::Obergrenze);
        }
        if breite == 0 || höhe == 0 || hidpi == 0 {
            return Err(KopfFehler::Nullmaß(id));
        }
        let mut wand_x = 0u32;
        for k in &self.köpfe {
            wand_x = wand_x
                .checked_add(k.modus.breite)
                .ok_or(KopfFehler::Masse)?;
        }
        self.köpfe.push(Ausgang {
            id,
            name: String::from(name),
            modus: Modus {
                breite,
                höhe,
                hidpi,
            },
            wand_x,
            wand_y: 0,
        });
        Ok(())
    }

    /// Ausgang abmelden (Hotplug fort); die Wand rückt zusammen.
    /// Der abgemeldete Kopf geht an den Wirt zurück.
    pub fn abmelden(&mut self, id: u64) -> Result<Ausgang, KopfFehler> {
        let idx = self
            .köpfe
            .iter()
            .position(|k| k.id == id)
            .ok_or(KopfFehler::KopfFehlt(id))?;
        let abgemeldet = self.köpfe.remove(idx);
        self.setze_wand();
        Ok(abgemeldet)
    }

    pub fn kopf(&self, id: u64) -> Option<&Ausgang> {
        self.köpfe.iter().find(|k| k.id == id)
    }

    /// Gesamtbreite der virtuellen Wand.
    pub fn wand_breite(&self) -> u32 {
        self.köpfe
            .iter()
            .fold(0u32, |summe, k| summe.saturating_add(k.modus.breite))
    }

    /// Höhe der Wand: die höchste Kante.
    pub fn wand_höhe(&self) -> u32 {
        self.köpfe.iter().map(|k| k.modus.höhe).max().unwrap_or(0)
    }

    /// Wandpunkt → Kopf-Id (fuer Maus und Leiste: wem gehoert dieser Punkt?).
    pub fn punkt_auf_kopf(&self, wx: u32, wy: u32) -> Option<u64> {
        self.köpfe.iter().find(|k| k.deckt(wx, wy)).map(|k| k.id)
    }

    /// Der grösste Kopf (logische Fläche); bei Gleichstand bleibt
    /// der zuerst angemeldete — festgelegt, damit Bergung wiederkehrt.
    pub fn grösster(&self) -> Option<u64> {
        let mut beste: Option<(u64, u64)> = None;
        for k in &self.köpfe {
            let fläche = u64::from(k.logik_breite()) * u64::from(k.logik_höhe());
            let taugt = beste.is_none_or(|(_, bisher)| fläche > bisher);
            if taugt {
                beste = Some((k.id, fläche));
            }
        }
        beste.map(|(id, _)| id)
    }

    /// Wand nach jeder Änderung neu setzen: Zeile, Kante an Kante.
    fn setze_wand(&mut self) {
        let mut wand_x = 0u32;
        for k in &mut self.köpfe {
            k.wand_x = wand_x;
            k.wand_y = 0;
            wand_x = wand_x.saturating_add(k.modus.breite);
        }
    }

    /// Kopf-Namen für Meldungen.
    pub fn namen(&self) -> Vec<String> {
        self.köpfe.iter().map(|k| k.name.clone()).collect()
    }
}
