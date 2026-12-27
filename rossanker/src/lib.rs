//! Ross-Anker-Verwaltung (M21, S-10) — Vertrauen ist eine Tafel, keine Person.
//!
//! Seit M13 galt auf einem Ross-Gerät genau **ein** eingebrannter Verlags-
//! schlüssel (`VERLAG_ANKER`); seit M21-2 ist die eingebrannte Wurzel eine
//! **Starttafel**, die diesen Schlüssel als `update`-Anker trägt. Gelöst wird
//! die Einzelwurzel in die in [`docs/39`]
//! (`docs/39-m21-anker-tafel-und-pruefer-nachweis.md`) beschriebenen Teile:
//!
//! - [`tafel`] — die **Anker-Tafel**: eine zweckgebundene, fortlaufend
//!   nummerierte Liste von Public Keys. Eine neue Tafel gilt nur mit
//!   **Quorum N von M** echter Signaturen der *alten* Tafel — die neue kann
//!   ihre eigene Schwelle nicht senkend unterschreiben. Widerruf ist das
//!   Sperr-Flag eines Eintrags; ein gesperrter Anker entscheidet nichts mehr.
//! - [`urkunde`] — die **Prüfer-Urkunde**: jede Gegenprüfung eines Pakets
//!   legt eine unterschriebene Urkunde bei (Digest + Zweck + Zeitstempel +
//!   Prüfer-Signatur). Der Autor zählt nie als eigener Prüfer; zwei Urkunden
//!   desselben Schlüssels zählen als eine.
//!
//! # Die drei Fragen (docs/39) — und was davon Krypto ist
//!
//! 1. **Echtheit** (Maschine): Ed25519 über dieselbe M13-Wurzel
//!    [`rosslib::ed25519`].
//! 2. **Zulassung** (Menschen, vorher): die Tafel; Zweckbindung nutzt §17
//!    (Zweck ≠ Recht): ein `modul`-Anker signiert nie ein `update`, ein
//!    `pruefung`-Anker gibt nichts frei.
//! 3. **Gegenprüfung** (Reviewer, menschlich): die Urkunde macht sie
//!    **zuschreibbar und fälschungssicher** — nie **beweisbar**. Sie sagt:
//!    „Schlüssel X hat Inhalt Y gutgeheißen", nicht „X hat hingeschaut".
//!
//! Ehrlichkeit bis ins Design: Ross hat **keine vertrauenswürdige Uhr**.
//! Zeitstempel sind Behauptungen; Fristen prüft dieses Crate nur, wenn der
//! Aufrufer eine echte Zeit mitgibt (`zeit: Option<u64>` — `None` prüft die
//! Zugehörigkeit, nie die Wanduhr).
//!
//! Bewusst **kein I/O**: wie `rossjournal::akte` schreibt nichts auf Medien
//! und verschickt nichts (S-5). Tafel und Urkunden sind Bytes — wohin sie
//! gehören, entscheiden Kernel und ausdrücklicher Nutzerbefehl.
//!
//! `no_std` + `forbid(unsafe_code)`, keine Fremd-Crates (docs/39, §13-Tor 1).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod datei;
pub mod tafel;
pub mod urkunde;

/// Wozu ein Anker gilt. Unbekannte Kennungen sind ein **Formatfehler** —
/// es wird nie aus der Nähe gedeutet (§17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zweck {
    /// System-Update (die Rolle des ehemaligen `VERLAG_ANKER`).
    Update,
    /// Modul-/Paket-Auslieferung.
    Modul,
    /// Signierer von Beweisketten (M14-Akte).
    Akte,
    /// Gegenprüfer von Paketen (Urkunden-Inhaber).
    Pruefung,
    /// Tafel-Inhaber: darf Tafel-Wechsel mit unterschreiben.
    Tafel,
}

impl Zweck {
    /// Die Kennung im Bytesatz.
    pub fn als_u8(self) -> u8 {
        match self {
            Zweck::Update => 0,
            Zweck::Modul => 1,
            Zweck::Akte => 2,
            Zweck::Pruefung => 3,
            Zweck::Tafel => 4,
        }
    }

    /// Strict: nur bekannte Kennungen; alles andere `None` (kein Raten).
    pub fn aus_u8(wert: u8) -> Option<Self> {
        match wert {
            0 => Some(Zweck::Update),
            1 => Some(Zweck::Modul),
            2 => Some(Zweck::Akte),
            3 => Some(Zweck::Pruefung),
            4 => Some(Zweck::Tafel),
            _ => None,
        }
    }

    /// Klartextname für Meldungen.
    pub fn as_str(self) -> &'static str {
        match self {
            Zweck::Update => "update",
            Zweck::Modul => "modul",
            Zweck::Akte => "akte",
            Zweck::Pruefung => "pruefung",
            Zweck::Tafel => "tafel",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zweck_kennung_hin_und_zurck() {
        for z in [
            Zweck::Update,
            Zweck::Modul,
            Zweck::Akte,
            Zweck::Pruefung,
            Zweck::Tafel,
        ] {
            assert_eq!(Zweck::aus_u8(z.als_u8()), Some(z));
        }
        // Unbekanntes wird nicht gedeutet (§17).
        assert_eq!(Zweck::aus_u8(5), None);
        assert_eq!(Zweck::aus_u8(255), None);
    }
}
