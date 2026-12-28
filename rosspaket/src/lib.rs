//! Ross Paketverwaltung (M3-9, §10/§15/§17): vom Paket-Byte zum App-Raster.
//!
//! Die Bruecke, die dem Desktop und der Konsole dasselbe Werkzeug gibt:
//! ein `.rpp`-Paket wird **geprueft** (Signatur → Struktur → Deskriptor,
//! feste Reihenfolge wie im Rescue, `rossrecovery::paket`), dann als
//! **Angebot** lesbar (Herausgeber aus der Verlegerliste §15 — nie aus
//! dem Dateinamen), dann nach den **§10-Regeln** installiert und nach dem
//! **§17-Konsent** startbereit. Jeder Abwehrgrund bleibt lesbar; die
//! Konsole sagt exakt dieselben Woerter wie der Desktop (§18-Paritaet,
//! Modul [`befehle`]).
//!
//! Das Crate ist reine `no_std`-Logik auf bestehenden Traits: Media- und
//! Netzwege legen Byte in den Vorrat ([`verwaltung`]), die Pruefung
//! bekommt digester/verifizierer von aussen (Platzhalter-Backend bis zur
//! Krypto-Freigabe, docs/08 — die MECHANIK ist real).

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod angebot;
pub mod befehle;
pub mod konsent;
pub mod pforte;
pub mod verlag;
pub mod verwaltung;

pub use angebot::{Angebot, AngebotFehler};
pub use befehle::ausfuehren;
pub use konsent::{Antwort, Konsentliste};
pub use pforte::{buergt, erlaube, verleger_aus_tafel, Abweisung, Freigabe};
pub use verlag::{Verlegerliste, VERLAG_SCHLUESSEL_MAX};
pub use verwaltung::{
    grund_text, verwalt_text, PaketSicht, PaketStatus, VerwaltFehler, Verwaltung,
};
