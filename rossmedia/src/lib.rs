//! Ross Medien (M3-5): WAV dekodieren und abspielen — no_std, ohne
//! Allokator. Der Decoder lieht die Datei als Leihgabe und gibt sie in
//! Rahmen zurück; der Spieler zahlt Rahmen in den Mischer ein.
//!
//! Ross-Regeln gelten auch hier:
//!
//! * Jede Zahl sitzt einmal richtig: RIFF/`fmt `/`data` nach dem
//!   Multimedia-PCM-Standard; erwartet wird 16-Bit-Integer-PCM
//!   (Format 1), ein oder zwei Kanäle.
//! * Jede Ablehnung ist ein benannter [`WavFehler`] — niemals still,
//!   niemals ein Panic. Längen werden gegeneinander geprüft
//!   (RIFF-Feld, Pufferende, Datenchunk, Sampleraster): ein
//!   Widerspruch ist ein Grund, kein Raten.
//! * Der Mischer (`rossaudio`) wohnt nicht in diesem Crate — der
//!   Spieler liefert Stereo-Rahmen, andocken tut der Kern.

#![no_std]
#![forbid(unsafe_code)]

mod spieler;
mod wav;

pub use spieler::Spieler;
pub use wav::{dekodieren, Wav, WavFehler};
