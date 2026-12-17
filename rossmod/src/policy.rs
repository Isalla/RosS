//! Broker-Policy (§17/§22): Rechte entstehen ausschliesslich aus der
//! Allowliste pro Schutzklasse. Anfragen ist nicht Bekommen —
//! „Andocken ≠ Hochprivilegierung" ist hier als Teilmengen-Regel implementiert.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use rosslib::{Class, Scope};

/// Was welche Klasse andocken darf. Der Broker (spaeter im Kernel) fuehrt
/// eine Liste davon pro Identitaet; hier wohnt die Rechenregel.
#[derive(Default, Debug)]
pub struct AllowList {
    rules: Vec<(Class, String)>,
}

impl AllowList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn allow(mut self, class: Class, caps: &[&str]) -> Self {
        for c in caps {
            self.rules.push((class, (*c).to_string()));
        }
        self
    }

    pub fn allows(&self, class: Class, cap: &str) -> bool {
        self.rules.iter().any(|(c, v)| *c == class && v == cap)
    }
}

/// Ergebnis einer Rechte-Anfrage: was bekam, was nicht — getrennt und
/// nachvollziehbar (Consent-Dialog §17 zeigt genau diese Liste).
#[derive(PartialEq, Eq, Debug, Default)]
pub struct Grant {
    pub granted: Vec<String>,
    pub denied: Vec<String>,
}

/// Die Teilmengen-Regel: `granted ⊆ angefragt ∩ Allowliste`. Niemals mehr,
/// niemals still — alles Landet in `denied` und damit im Protokoll.
pub fn broker_grant(class: Class, requested: &[&str], list: &AllowList) -> Grant {
    let mut g = Grant::default();
    let mut seen: Vec<&str> = Vec::new();
    for &cap in requested {
        if seen.contains(&cap) {
            continue; // Duplikate still zusammenfassen
        }
        seen.push(cap);
        if list.allows(class, cap) {
            g.granted.push(cap.to_string());
        } else {
            g.denied.push(cap.to_string());
        }
    }
    g
}

/// §5 Install-Scope: systemweit nur durch den Admin, im Nutzerordner jeder.
pub fn install_scope_ok(scope: Scope, is_admin: bool) -> bool {
    match scope {
        Scope::System => is_admin,
        Scope::User => true,
    }
}

/// §5 Teilen: geteilt werden nur Dateien, nie Rechte. Die Werte sind Regeln,
/// keine Einstellungen — drum als Funktion mit fixen Werten gebaut.
#[derive(PartialEq, Eq, Debug)]
pub struct ShareGrant {
    /// Binaries bleiben einmal vorhanden, read-only fuers Home des Besitzers.
    pub binaries_once_read_only: bool,
    /// Kein Recht des Besitzers geht auf die nutzende Person ueber.
    pub rights_transferred: bool,
    /// Erste Nutzung = eigener Erststart-Consent (§17).
    pub own_consent_required: bool,
    /// Spielstaende und Einstellungen bleiben strikt pro Nutzer.
    pub saves_per_user: bool,
}

pub fn share_rules() -> ShareGrant {
    ShareGrant {
        binaries_once_read_only: true,
        rights_transferred: false,
        own_consent_required: true,
        saves_per_user: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn liste() -> AllowList {
        AllowList::new()
            .allow(Class::Optional, &["display", "audio"])
            .allow(Class::System, &["display", "audio", "fs", "network"])
    }

    #[test]
    fn andocken_ist_keine_eskalation() {
        // Standard-App frag fs + network an — beides steht ihr laut Liste nicht zu.
        let g = broker_grant(Class::Standard, &["fs", "network"], &liste());
        assert!(g.granted.is_empty());
        assert_eq!(
            g.denied,
            alloc::vec!["fs".to_string(), "network".to_string()]
        );
    }

    #[test]
    fn systemklasse_erlaubt_ihr_freigegebenes() {
        let g = broker_grant(Class::System, &["fs", "display"], &liste());
        assert_eq!(
            g.granted,
            alloc::vec!["fs".to_string(), "display".to_string()]
        );
        assert!(g.denied.is_empty());
    }

    #[test]
    fn teilmenge_nur_angefragtes_und_kein_doppeltes() {
        let g = broker_grant(Class::System, &["audio", "audio", "ki"], &liste());
        assert_eq!(g.granted, alloc::vec!["audio".to_string()]);
        assert_eq!(g.denied, alloc::vec!["ki".to_string()]);
    }

    #[test]
    fn system_scope_verlangt_admin() {
        assert!(!install_scope_ok(Scope::System, false));
        assert!(install_scope_ok(Scope::System, true));
        assert!(install_scope_ok(Scope::User, false));
    }

    #[test]
    fn teilen_gibt_nur_dateien() {
        let s = share_rules();
        assert!(s.binaries_once_read_only && s.own_consent_required && s.saves_per_user);
        assert!(!s.rights_transferred);
    }
}
