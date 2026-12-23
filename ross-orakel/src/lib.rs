//! Das Ross-Orakel (V1): maschinenlesbare Gegenprüfung für Ross' eigene
//! Verträge — ohne Boot, ohne Hypervisor, vollständig `core`-only.
//!
//! Das Orakel kennt drei Dinge, die Ross bisher nur ein echter Boot
//! beantworten konnte:
//!
//! 1. [`decoder`]: ein strenger Decoder für den Instruktions-Untersatz,
//!    den ein Ross-Gast brauchen darf. Er fängt die ModRM-Fallen
//!    konstruktionsbedingt (`89 07` ist disp32, nicht `[rdi]`).
//! 2. [`gast`]: ein symbolischer Durchgang durch den Gast-Blob — er sagt
//!    vor dem ersten Boot, wo der Gast stirbt, ob er endet, und wie viel
//!    er malt (M6-2: der Mal-Beweis als Vorhersage, nicht als Glück).
//! 3. [`einlass`]: die VMCS-Einlassregeln aus dem Handbuch (Band 3C,
//!    Anhang C) als Prüfer — jeder Fund nennt die Regel beim Namen.
//!
//! Jeder Teil ist eine reine Funktion über Bytes und Zahlen: kein I/O,
//! kein Systemzugriff, kein Heap. Damit läuft dasselbe Gesetz auf dem
//! Wirt im Test und kann (M7, als `rossh-orakel`) im Kernel dieselbe
//! Regel prüfen, bevor Codestoff in den Gast-RIP darf.
//!
//! Siehe docs/23 (Orakel-Idee) und §22 M6-2.

#![no_std]
#![forbid(unsafe_op_in_unsafe_fn)]
#![deny(unsafe_code)]
#![warn(missing_docs)]

pub mod decoder;
pub mod einlass;
pub mod gast;

/// Die Orakel-Fassung — steigt bei jedem Regelzuwachs.
pub const FASSUNG: u32 = 1;
