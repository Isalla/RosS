//! Ross-Speicherschonung (M2, §7): „zRAM zuerst" — komprimierter RAM-Swap,
//! und wenn sein Budget voll ist, Overflow in die Scratch-Partition.
//!
//! Drei Schichten, jede ohne Fremd-Crates und ohne Vertrauen in Fremddaten:
//! - [`lz77`]: kleiner, pruefbarer LZ77-Codec. Der Decoder laedt keine Laenge
//!   aus dem Datenstrom, die nicht in die vorbereitete Ausgabegrenze passt —
//!   kaputte Eingaben werden abgewiesen, nie interpretiert.
//! - [`pool`]: der RAM-Pool. Ein festes Byte-Budget (im Konstrukteur
//!   gewaehlt, nie gewachsen), LRU-Verdraengungskandidaten, Statistik.
//! - [`scratch`]: Slot-Feld auf der Scratch-Partition (§8-Rolle
//!   `ROSS-scratch`). §7 verlangt „bei jedem Boot geleert" — `mount`
//!   formatiert deshalb bedingungslos neu und hebt nur den Zaehler der
//!   Generation. Commit-Punkt jedes Slots ist sein Tabellen-Eintrag mit CRC:
//!   ein Absturz mittendrin hinterlaesst einen freien Slot, nie eine halbe
//!   Seite.
//!
//! Versuesselung (Schluesselbundel, §7/§15) dockt spaeter zwischen `pool`
//! und `scratch` an — die Slots speichern schon heute (laenge, flags, crc)
//! alles, was ein Cipher-Frame braucht, ohne ihn zu erzwingen.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod lz77;
pub mod pool;
pub mod scratch;
