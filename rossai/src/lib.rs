//! Ross KI-Kern (M4) — `ai.inference` CPU-only.
//!
//! Die Maschine ist selbst gebaut (docs/20): sie liest das
//! llama-kompatible **GGUF-Format** und fuehrt die llama-Architektur auf
//! der CPU aus — gleiche Modelle, gleicher Vertrag, eigener Kern. Wie im
//! ganzen Projekt gilt: keine Fremd-Crates, `no_std` + `alloc`, kein
//! `unsafe`, und jede Grenze wird vor dem ersten Byte geprueft. Der
//! Container-Leser (M4-1) verspricht, was die Depot-Leser seit M2
//! versprechen: **nie ein Panic auf fremden Bytes** — jeder Fehlschlag
//! ist ein benannter Fehler.
//!
//! Siehe docs/00-zielbild-de.md §13 (M4), §21 (Barrierefreiheit ab M4),
//! §22 (Andocken: Broker-Port + OpenAI-kompatibler Endpunkt) und
//! docs/20-m4-ki-modul.md (Arbeitspakete, Grenzen).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod bpe;
pub mod dienst;
pub mod endpunkt;
pub mod geraet;
pub mod gguf;
pub mod json;
pub mod math;
pub mod quanten;
pub mod sammler;
pub mod sprecher;
pub mod vorwaerts;

pub use bpe::{KodeFehler, Vokabel, Vokabelfehler};
pub use dienst::{Dienst, RedeFehler, Redner, DIENST};
pub use gguf::{lesen, GGUFehler, Kopf, TensorInfo, Typ, Wert};
pub use math::{hoch_e, ln, potenz, sin_cos, wurzel};
pub use quanten::{half_zu_f32, reihe_entpacken, QuantenFehler};
pub use vorwaerts::{Mass, Modell, ModellFehler, Schlauch};
