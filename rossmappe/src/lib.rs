//! Ross' eigener Dateispeicher — die **Mappe** (M16-0, §8/§9, Vorarbeit zu M16).
//!
//! Ross' Wurzelpartitionen sind read-only (§8), und `rossbtrfs` ist bewusst ein
//! reiner Betrachter fremder Bilder: einen **Schreibpfad ins eigene Dateisystem**
//! gab es nie. M16 (Ransomware-Abwehr, docs/34) braucht ihn: Ein Wächter, der
//! Änderungsraten je Akteur zählt, braucht Orte, an denen Überhaupt Änderungen
//! passieren. Die Mappe ist dieser Ort — klein, fest begrenzt, in Ross' eigener
//! Sprache:
//!
//! * **Eigener Boden, eigenes Format.** Kein Btrfs-Schreibweg (KoW-Allokation,
//!   Csum-Bäume und Log-Bäume wären ein eigenes Projekt), kein Fremdformat:
//!   die Mappe wohnt auf der **State-Partition** (schreibbarer Bereich, §8)
//!   hinter Journal und Sperrliste und legt jeden Datensatz selbst an.
//! * **Append-eigen, nie halbfertig.** Dateien werden nie an Ort und Stelle
//!   verändert: jede Änderung schreibt neue Daten-LBAs und ein **neues
//!   Verzeichnis** mit höherer Folge; das Verzeichnis liegt **zweifach** (A/B)
//!   wie die GPT. Ein Riss zwischen zwei Transaktionen erwischt immer die
//!   ältere, in sich gültige Kopie — ein halber Schreibvorgang kann keine
//!   Datei ergeben (Prüfung an Magie, Fassung, CRC und Null-Reservat).
//! * **Feste Kappen an allem** (§13-Tor): Dateitafel, Namenslängen,
//!   Datei- und Platzetat, Akteur- und Zählerkappen — überall `checked_*`.
//!   Ein Angreifer kann die Mappe vollschreiben, aber nicht überlaufen lassen;
//!   voll heißt voll: benannte Absage, kein Wachsen.
//! * **Der Wächter sitzt zentral, nicht am Aufrufer.** Jede ändernde API
//!   (`lege_an`, `ersetze`, `benenne_um`, `loesche`) meldet den Vorfall
//!   **zuerst** dem [`waechter::Waechter`] und entscheidet erst danach über
//!   Bytes. Kein Aufrufer kann am Wächter vorbeischreiben, weil es keinen
//!   anderen Weg auf die Scheibe gibt. Der Wächter selbst ist rein (kein I/O,
//!   kein Allozieren) und zählt raten je Akteur im Zeitfenster.
//! * **Sperre, nicht Vernichtung** (§9/§13): Der Wächter *nennt* den Verursacher
//!   mit festem Akteursnamen (derselbe Nennungsraum wie die Modulsperrliste),
//!   und die Kernel-Seite setzt darauf die umkehrbare Auto-Sperre. Die Mappe
//!   löscht nie selbst; `loesche` setzt nur ein Grabmal, das Lesen bleibt
//!   möglich, der Rescue-Weg unberührt.
//! * **Köderfeld (M16-2/S-6).** `lege_koeder` legt benannte Lockvögel aus —
//!   sichtbar wie jede Datei, Kennzeichnung im Satz, Inhalt erkennbar Attrappe
//!   (§13-Tor 4). Der beobachtete Leseweg `lies_als` meldet das Antreffen und
//!   der Wächter zählt dem Leser eine Tarpit-Hemmung an: **bremsen und melden**,
//!   nie blockieren, nie bestrafen; entlassen hebt sie. Wer unbenannt liest
//!   (`lies`), bleibt außer Beobachtung — dafür heißt der Weg unbenannt.
//! * **Endung ≠ Vertrauen (§17).** Endungen sind hier nirgends ein
//!   Vertrauensanker und kein Prüfgrund — der Wächter zählt *Taten*
//!   (Anlegen/Umschreiben/Umbenennen/Löschen), nicht Namen. Was er als
//!   Lösch- und Umbenennmuster meldet, steht in seinen eigenen Konstanten
//!   (Schwellen sind dokumentiert, nicht versteckt).
//!
//! Vertrauensregel durchgehend: Längen, Zahlen und Adressen aus dem Bild
//! werden erst geprüft, dann benutzt. Eine unerwartete Bytefolge ist immer
//! eine **benannte** Absage — niemals ein leeres Regal, niemals ein Rat.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod mappe;
pub mod waechter;

pub use mappe::{Fehler, Info, Mappe};
pub use waechter::{Aenderung, Aktion, Sturm, Waechter};
