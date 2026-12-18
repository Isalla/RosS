//! Ross GUI-Grundfundament (§21): a11y-Baum, String-Schluessel und der eine
//! Aktionsraum — reine `no_std`-Logik, noch ohne Font-Stack oder Gerat.
//!
//! Die bindende Regel aus §21: **vier Bedienwege (Tastatur/Maus, Sprache,
//! Screenreader, Controller) landen bei denselben Aktionen.** Deshalb kennt
//! dieses Fundament keine Maus-Ereignisse, an die sich eine Aktion haengt,
//! sondern nur Aktionen an Baumknoten; jeder Weg ruft dieselbe Pforte auf.
//! Der a11y-Baum ist keine Zusatzschicht: er IST die Oberflaeche, die der
//! Compositor sieht — Rolle, Name, Zustand, Fokus. Und Namen sind immer
//! Schluessel, nie fertiger Text (§21.1): Uebersetzung ist damit von der
//! ersten Zeile an moeglich, nicht nachgeruestet.
//!
//! egui-kompatibel gedacht: Rollen und Zustaende folgen dem AccessKit-
//! Vokabular, damit ein spaterer egui-Backend denselben Baum fuellen kann,
//! ohne dass Ross-Programme umgeschrieben werden muessen.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod a11y;
pub mod i18n;
