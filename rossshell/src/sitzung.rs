//! Sitzung und Targets (§18). Die Desktop-Shell existiert nur im
//! Desktop-Target; im Kopflosen gibt es sie nicht — Griffe dorthin werden
//! benannt verweigert, nicht still ignoriert.

use rossmod::User;

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub enum Ziel {
    Desktop,
    Headless,
}

/// Eine angemeldete Sitzung: Nutzer, Ziel, Sperre.
#[derive(PartialEq, Eq, Debug)]
pub struct Sitzung {
    pub nutzer: User,
    pub ziel: Ziel,
    /// Entsperrt heisst: Griffe sind möglich. Sperren ist jederzeit.
    pub entsperrt: bool,
}

impl Sitzung {
    pub fn neu(nutzer: User, ziel: Ziel) -> Self {
        Self {
            nutzer,
            ziel,
            entsperrt: true,
        }
    }

    pub fn sperren(&mut self) {
        self.entsperrt = false;
    }

    pub fn entsperren(&mut self) {
        self.entsperrt = true;
    }

    /// Umschaltbar bei Ersteinrichtung/Installer/Rescue und in den
    /// Einstellungen (§18) — die Hülle hält Schema und Sitzung nach.
    pub fn ziel_wechseln(&mut self, ziel: Ziel) {
        self.ziel = ziel;
    }

    pub fn desktop(&self) -> bool {
        self.ziel == Ziel::Desktop
    }
}
