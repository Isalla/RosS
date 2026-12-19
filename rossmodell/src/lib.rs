//! Ross Modell-Store (M4-6): vom GGUF-Byte zur Auswahl, die Karte und
//! Konsole dasselbe Wort heisst.
//!
//! Die Ablage `/Modelle` auf der Btrfs-Root versorgt den [`lager`] mit
//! rohen Bildbytes; der Store liest davon nur den **Kopf** (Bauart,
//! Wortschatzlaenge, Groesse) — nie den Gewichtssatz. Was keinen
//! lesbaren Kopf traegt, faellt nicht um, sondern wird eine benannte
//! Warnung (§13-Politik: ein fremdes Byte ist ein Text, keine Panik).
//! Die [`Auswahl`] haelt das gewaehlte Bild — waehlen kann man nur ein
//! Modell, dessen Bauart Ross traegt (M4-4: llama). Das CLI-Gegenstueck
//! ([`befehle`]) sagt Wort fuer Wort dasselbe wie die Auswahl-Karte
//! (§18-Paritaet); das gemeinsame Wort kommt aus [`Auswahl::wort`].
//!
//! Wie bei `rosspaket` wohnt hier die reine Logik; das Lesen von der
//! Scheibe und das Malen der Karte dockt der Kernel an.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod befehle;
pub mod lager;

pub use befehle::ausfuehren;
pub use lager::{Auswahl, Lager, LagerFehler, ModellSicht, WahlFehler};
