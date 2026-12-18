//! Ross Video (M3-6): Frames dekodieren und nach dem Audio-Takt stellen —
//! no_std, ohne Allokator-Zwang (nur `alloc`), ohne `unsafe`.
//!
//! Der Decoder [`dekodieren`] beherrscht die MJPEG-Teilmenge: Baseline
//! sequentiell (SOF0), 8 Bit, ein Scan, drei Kanäle YCbCr mit Abtastung
//! 1×1 (4:4:4), keine Neustarts. Alles andere lehnt er mit benanntem
//! [`Fehler`] ab — progressiv, 12 Bit, 4:2:0, Neustartmarken,
//! Loch in den Tabellen. Der [`Takt`] rechnet aus dem Probenzähler des
//! Audio-DMA, welche Blende gerade gilt: Bild und Ton hängen an
//! demselben Zähler, nicht an zwei Wanduhren.
//!
//! Ross-Regeln gelten auch hier:
//!
//! * Jede Zahl sitzt einmal richtig: Marker-Ketten, Längenfelder,
//!   Block-Raster und Puffergrößen werden gegeneinander geprüft; ein
//!   Widerspruch ist ein Grund, kein Raten.
//! * Grenzen gegen böse Eingaben: [`GRENZE_KANTE`] und [`GRENZE_PIXEL`]
//!   begrenzen Bild und Rechenarbeit, bevor allociert wird.
//! * Der Kern andockt: dieses Crate kennt kein GOP, keinen Mischer und
//!   keine Datei — es dekodiert Bytes und rechnet Takte.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod jpeg;
mod takt;

pub use jpeg::{dekodieren, Bild, Fehler, GRENZE_KANTE, GRENZE_PIXEL};
pub use takt::Takt;
