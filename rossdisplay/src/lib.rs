//! Ross-Compositor (M3-2): was ein Desktop *zeichnet*, ehe er ihn andockt.
//! Reine `no_std`-Logik — **kein Framebuffer, kein UEFI, keine
//! Fremd-Assets**: ein handgezeichneter 5×7-Font ([`font`]), eine
//! RGBA-Fläche mit abgeschnittenen Griffen ([`Flaeche`]) und ein
//! Fensterstapel, bei dem Ordnung überlappende Pixel und den Fokus
//! entscheidet ([`stapel`]).
//!
//! Der Beweis liegt auf den Pixeln: Die Goldproben (`tests/pixelprobe.rs`)
//! malen Glyphen, Rechtecke und Stapel und **verlangen bestimmte Pixelwerte**
//! — nicht „irgendwas wurde gemalt“, sondern exakt dieses Rot an genau
//! dieser Stelle. Was der Stapel malt, sieht der Host-Test; der Kernel
//! (M3-3) gibt dieselbe Fläche nur noch an den GOP-Framebuffer weiter.
//!
//! §21 bleibt Gesetz: der Fokus ist **immer** das vorderste Fenster, denn
//! eine Tastatur bedient nur, was man sieht; unbekannte Zeichen werden zum
//! sichtbaren Ersatz-Rechteck, nie zum verschwindenden Nichts.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod flaeche;
pub mod font;
pub mod koepfe;
pub mod stapel;

pub use flaeche::{Farbe, Flaeche, DUNKEL, FOKUS, KOERPER, RAND, TEXT, TITEL};
pub use font::{glyph, ERSETZUNG, GLYPH_BREITE, GLYPH_HOEHE, ZELLE_BREITE, ZELLE_HOEHE};
pub use koepfe::{Ausgang, KopfFehler, Köpfe, Modus, KEIN_KOPF, KOPF_OBERGRENZE};
pub use stapel::{Fehler, Fenster, Stapel, TITEL_BAND};
