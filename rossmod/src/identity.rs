//! Identitäten (§6) und Ordner-Scopes (§5): Nutzer, Rollen, und die Regel
//! „Binaries einmal, alles Persönliche strikt pro Nutzer". Pfadbau wohnt
//! hier — wer eigene Pfade zusammenbaut, kann die Trennung umgehen.

use alloc::string::{String, ToString};

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub enum Role {
    Admin,
    Standard,
}

#[derive(PartialEq, Eq, Debug, Clone)]
pub struct User {
    pub name: String,
    pub role: Role,
}

impl User {
    pub fn new(name: &str, role: Role) -> Result<User, IdentityError> {
        if !valid_user(name) {
            return Err(IdentityError::BadName);
        }
        Ok(User {
            name: name.to_string(),
            role,
        })
    }
}

#[derive(PartialEq, Eq, Debug)]
pub enum IdentityError {
    BadName,
}

/// Nutzername: klein, 1..=32, Anfang Buchstabe, danach [a-z0-9_-].
/// `.` und `/` sind verboten — Nutzernamen landen in Pfaden.
fn valid_user(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_'))
}

/// Wurzel des System-Trees (read-only-Root, §2).
pub struct Tree<'a> {
    pub root: &'a str,
}

impl Tree<'_> {
    /// Modulpfade bauen wir nur für gültige Modulnamen — sonst wäre der
    /// Pfadbaudienst selbst die Einfallstelle. Der Manifest-Parser lehnt
    /// `..` zwar schon ab, aber defense in depth: hier gilt die Regel erneut.
    fn modul_ok(module: &str) -> bool {
        crate::manifest::valid_name(module)
    }

    /// Geteilte Binaries — EINMAL, read-only (§5: „Binaries bleiben einmal
    /// vorhanden"). Nutzer schreiben hier nie hin.
    pub fn shared_bin(&self, module: &str) -> Option<String> {
        if !Self::modul_ok(module) {
            return None;
        }
        Some(alloc::format!("{}/shared/{}", self.root, module))
    }

    /// Persönlicher Ordner eines Nutzers (Saves, Einstellungen, Kennungen).
    pub fn user_home(&self, user: &User) -> String {
        alloc::format!("{}/users/{}", self.root, user.name)
    }

    /// App-Ordner eines Nutzers: Saves/Einstellungen strikt pro Nutzer (§5).
    pub fn user_app(&self, user: &User, module: &str) -> Option<String> {
        if !Self::modul_ok(module) {
            return None;
        }
        Some(alloc::format!(
            "{}/users/{}/apps/{}",
            self.root,
            user.name,
            module
        ))
    }
}

/// §5 Teilen: ein geladener Nutzer bekommt den Lesezugriff auf die Binaries —
/// nie einen der Rechte-/Consent-/Save-Stände des Besitzers. Der Broker setzt
/// das aus policy::share_rules + user_app zusammen.
pub fn shared_target_of(owner: &User, module: &str, tree: &Tree) -> Option<SharedTarget> {
    Some(SharedTarget {
        binaries: tree.shared_bin(module)?,
        // Sparleben zeigt in das Home des Betrachtenden, nie in das des Besitzers.
        saves: tree.user_app(owner, module)?,
        read_only_binaries: true,
    })
}

pub struct SharedTarget {
    pub binaries: String,
    pub saves: String,
    pub read_only_binaries: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn baum() -> Tree<'static> {
        Tree { root: "/ross" }
    }

    #[test]
    fn namen_strikt() {
        assert!(User::new("ana", Role::Standard).is_ok());
        assert!(User::new("ana-linus_2", Role::Admin).is_ok());
        for bad in [
            "",
            "A",
            "o.b",
            "a b",
            "a/b",
            "..",
            ".",
            "x".repeat(33).as_str(),
        ] {
            assert!(
                User::new(bad, Role::Standard).is_err(),
                "Name {bad:?} akzeptiert"
            );
        }
    }

    #[test]
    fn saves_pro_nutzer_getrennt() {
        let t = baum();
        let a = User::new("ana", Role::Standard).unwrap();
        let b = User::new("ben", Role::Standard).unwrap();
        assert_ne!(t.user_app(&a, "game.raider"), t.user_app(&b, "game.raider"));
        assert!(t.user_app(&a, "game.raider").unwrap().contains("ana"));
        // Binaries liegen EINMAL und auerhalb der Homes
        let s = t.shared_bin("game.raider").unwrap();
        assert!(!s.contains("users"));
        assert_eq!(s, "/ross/shared/game.raider");
    }

    #[test]
    fn modulnamen_mit_pfadtricks_erreichen_den_pfadbauer_nicht() {
        let t = baum();
        let a = User::new("ana", Role::Standard).unwrap();
        for bad in ["../evil", "a b", "MIT.LEER", "x"] {
            assert_eq!(t.shared_bin(bad), None, "{bad:?} durchgelassen");
            assert_eq!(t.user_app(&a, bad), None, "{bad:?} durchgelassen");
        }
    }

    #[test]
    fn teilen_zeigt_nur_binaries_read_only() {
        let t = baum();
        let gast = User::new("gast", Role::Standard).unwrap();
        let s = shared_target_of(&gast, "share.app", &t).expect("gueltiger Modulname");
        assert!(s.read_only_binaries);
        assert_eq!(s.binaries, "/ross/shared/share.app");
        // Sparleben zeigt in das Home des Gastes, nie in das des Besitzers.
        assert_eq!(s.saves, "/ross/users/gast/apps/share.app");
        // und fuer bose Namen gibt es gar keinen Ziel-Eintrag
        assert!(shared_target_of(&gast, "../share", &t).is_none());
    }
}
