//! Modul-Lifecycle (§15): Zustandsmaschine mit Quarantäne, Consent-Zwang
//! beim Erststart, A/B-Transaktion mit Slot-Wechsel. Ein Modul erreicht
//! `Enabled` ausschließlich über Signatur-Check + Consent — Abkürzungen gibt
//! es nicht; aus der Quarantäne führt kein Weg zurück.

use rosslib::{deinstallierbar, Class, Deinstall, Slot};

#[derive(PartialEq, Eq, Debug, Clone)]
pub enum State {
    /// Datei ist da, nichts geprüft.
    Downloaded,
    /// Signatur + Manifest + ABI ok, wartet auf Erststart-Consent (§17).
    Verified,
    /// Consent erteilt, Modul darf laufen.
    Enabled,
    /// Vom Nutzer deaktiviert (Consent bleibt gespeichert).
    Disabled,
    /// Signatur/ABI kaputt oder Auffälligkeit — kein Zugriff, kein Consent-
    /// Dialog; nur eine neue, geprüfte Installation heilt (§18 Quarantäne).
    Quarantined,
}

#[derive(PartialEq, Eq, Debug, Clone)]
pub enum Event {
    /// Prüflauf (Signatur + Manifest + ABI) war erfolgreich.
    CheckOk,
    /// Prüflauf fiel durch.
    CheckFailed,
    /// Nutzer hat beim Erststart zugestimmt (§17).
    ConsentGranted,
    /// Nutzer hat beim Erststart abgelehnt.
    ConsentDenied,
    Enable,
    Disable,
    /// Update auf dem inaktiven Slot staged (§8) — aktiver Zustand bleibt.
    UpdateStaged,
    /// Atomicer Slot-Wechsel A↔B (§8). Scheitert der Start: Broker ruft
    /// erneut ActivateUpdate auf (Rückwechsel) — nie state-Verlust.
    ActivateUpdate,
    Uninstall,
}

#[derive(PartialEq, Eq, Debug)]
pub enum LifecycleError {
    /// Ereignis passt nicht zum Zustand (z. B. Enable ohne Consent).
    Invalid { state: State, event: Event },
    /// Deinstall verweigert — core/system sind geschützt (§5).
    Refused,
}

/// Das Modul, wie der Broker es führt.
#[derive(Debug, Clone)]
pub struct Module {
    pub class: Class,
    pub state: State,
    /// Consent jemals erteilt? überlebt Disable (§17: einmal ist einmal).
    pub consent: bool,
    /// Slot der aktiven Fassung (A/B, §8).
    pub slot: Slot,
}

impl Module {
    pub fn new(class: Class) -> Module {
        Module {
            class,
            state: State::Downloaded,
            consent: false,
            slot: Slot::A,
        }
    }

    /// Ein Schritt der Maschine — die Regel wohnt hier, der Broker hält an.
    pub fn handle(&mut self, ev: Event) -> Result<(), LifecycleError> {
        use {Event::*, State::*};
        if let Uninstall = ev {
            return match deinstallierbar(self.class, false) {
                Deinstall::RefusedProtected => Err(LifecycleError::Refused),
                _ => Ok(()), // Broker löscht Eintrag + Ordner (§5)
            };
        }
        let next = match (&self.state, ev) {
            (Downloaded, CheckOk) => Verified,
            (Downloaded, CheckFailed)
            | (Verified, CheckFailed)
            | (Enabled, CheckFailed)
            | (Disabled, CheckFailed) => Quarantined,
            (Verified, ConsentGranted) => {
                self.consent = true;
                Enabled
            }
            (Verified, ConsentDenied) => Disabled,
            // Enable ohne je erteilten Consent: Sackgasse — erst neu prüfen
            // und den Dialog erneut durchlaufen lassen.
            (Disabled, Enable) if self.consent => Enabled,
            (Enabled, Disable) => Disabled,
            (Enabled, UpdateStaged) => Enabled,
            (Enabled, ActivateUpdate) => {
                self.slot = match self.slot {
                    Slot::A => Slot::B,
                    Slot::B => Slot::A,
                };
                Enabled
            }
            (state, event) => {
                return Err(LifecycleError::Invalid {
                    state: state.clone(),
                    event,
                })
            }
        };
        self.state = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sauberer_pfad_von_download_bis_enabled() {
        let mut m = Module::new(Class::Optional);
        assert_eq!(m.state, State::Downloaded);
        m.handle(Event::CheckOk).unwrap();
        assert_eq!(m.state, State::Verified);
        m.handle(Event::ConsentGranted).unwrap();
        assert_eq!(m.state, State::Enabled);
        assert!(m.consent);
    }

    #[test]
    fn ohne_consent_kein_enable() {
        let mut m = Module::new(Class::Optional);
        m.handle(Event::CheckOk).unwrap();
        m.handle(Event::ConsentDenied).unwrap();
        assert!(m.handle(Event::Enable).is_err()); // Ablehnung bleibt Ablehnung
        assert_eq!(m.state, State::Disabled);
    }

    #[test]
    fn disable_und_re_enable_mit_erhaltenem_consent() {
        let mut m = Module::new(Class::Optional);
        m.handle(Event::CheckOk).unwrap();
        m.handle(Event::ConsentGranted).unwrap();
        m.handle(Event::Disable).unwrap();
        m.handle(Event::Enable).unwrap();
        assert_eq!(m.state, State::Enabled);
    }

    #[test]
    fn quarantaene_ist_sackgasse() {
        let mut m = Module::new(Class::Optional);
        m.handle(Event::CheckFailed).unwrap();
        assert_eq!(m.state, State::Quarantined);
        // kein Weg raus: weder Enable noch erneuter Check
        assert!(m.handle(Event::Enable).is_err());
        assert!(m.handle(Event::CheckOk).is_err());
        // laufendes Modul, das nachtraeglich durchfaellt: sofort Quarantaene
        let mut m2 = Module::new(Class::Standard);
        m2.handle(Event::CheckOk).unwrap();
        m2.handle(Event::ConsentGranted).unwrap();
        m2.handle(Event::CheckFailed).unwrap();
        assert_eq!(m2.state, State::Quarantined);
    }

    #[test]
    fn update_wechselt_slot_und_bleibt_stets_aktiv() {
        let mut m = Module::new(Class::Standard);
        m.handle(Event::CheckOk).unwrap();
        m.handle(Event::ConsentGranted).unwrap();
        m.handle(Event::UpdateStaged).unwrap();
        assert_eq!(m.slot, Slot::A); // Staging aendert nichts am Aktiven
        m.handle(Event::ActivateUpdate).unwrap();
        assert_eq!(m.slot, Slot::B);
        assert_eq!(m.state, State::Enabled);
        // Rueckfall (Crash auf B): Broker dreht zurueck auf A
        m.handle(Event::ActivateUpdate).unwrap();
        assert_eq!(m.slot, Slot::A);
    }

    #[test]
    fn core_und_system_nicht_deinstallierbar() {
        for class in [Class::Core, Class::System] {
            let mut m = Module::new(class);
            assert!(matches!(
                m.handle(Event::Uninstall),
                Err(LifecycleError::Refused)
            ));
            m.handle(Event::CheckOk).unwrap();
            m.handle(Event::ConsentGranted).unwrap();
            assert!(matches!(
                m.handle(Event::Uninstall),
                Err(LifecycleError::Refused)
            ));
        }
        let mut o = Module::new(Class::Optional);
        o.handle(Event::Uninstall).expect("optional darf weg");
    }
}
