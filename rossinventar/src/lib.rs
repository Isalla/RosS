//! Ross' Geräte-Grundlage — das **Inventar** (M17-0, docs/35, Vorarbeit zu M17-1/2).
//!
//! Ross erkennt Geräte heute zur Compile-Time / per virtio-Konvention: pro
//! Treiber wird der PCI-Handle-Bestand abgesucht und nach einer festen Klasse
//! gefiltert (`ist_nvme`, `ist_hda`, `ist_netz`). Ein ACPI-Tabellen-Leser, ein
//! gemeinsamer Bus-Walk und eine Bindung, die **nach IDs entscheidet**, gab es
//! nie — die V2-Spur (echte Anzeige, AHCI, USB-HID, IOMMU) steht ohne Fundament
//! da. Dieses Crate legt das Fundament als **reine Logik ohne I/O**:
//!
//! * **Prüfsumme und Grenze zuerst, Deuten zuletzt** (§13-Tor 1, §17): jede
//!   ACPI-Tafel wird auf Länge, Kennung und Prüfsumme geprüft, *bevor* auch nur
//!   ein Eintrag gelesen wird. Verletzung ⇒ benannter [`akpi::Grund`], kein
//!   Panic, kein Teil-Inventar aus einer halben Tafel (fail-closed).
//! * **Der Konfigraum ist fremde Bytes, nicht Vertrauen** (§13-Tor 2): [`pci`]
//!   rechnet ausschließlich an begrenzten Byte-Scheiben, jede Adressarithmetik
//!   `checked_*`, Fährtensuche in Capability-Ketten mit Kette-gegen-Kappe.
//!   Geschriebene BAR-Masken werden nur *interpretiert* — das Crate schreibt
//!   nie selbst (die Naht bleibt im Kernel, handgeprüft, M17-1).
//! * **Bindung ist eine Tafel, kein Sonderweg** (docs/35): [`bindung`] wählt
//!   den Treiber nach Vendor/Device (exakt) oder Class (Basis/Tripel) — die
//!   **erste** passende Zeile gewinnt, in Tafelreihenfolge. virtio ist damit
//!   *eine* Bindung unter vielen; der Gerätetausch-Beweis (M17-2) verlangt nur,
//!   dass dieselbe Klassenzeile ein anderes Gerät erwischt.
//! * **Inventar ist Daten, kein Code** (§13-Tor 4): [`bindung::Inventar`] zählt,
//!   benennt und formatiert Zeilen. Kein Fund löst hier Ausführung aus; die
//!   V1/V3-Pforten bleiben dem Kernel vorgeschaltet.
//! * **Jeder Fehlweg benannt** (S-3): ein Gerät ohne Treiber trägt seinen
//!   Absage-Grund in der Karte, eine verworfene Tafel den ihren im Report.
//!
//! Die Kernel-Seitige Naht (EFI-PciIo-Walk, ACPI über die UEFI-Config-Tafeln,
//! Report auf Seriellog und Konsole) ist M17-1; Treiber-Bindung zur Bootzeit
//! und Gerätetausch-Beweis sind M17-2. Dieses Crate hält bewusst **kein**
//! unsafe und keine Fremd-Abhängigkeit.

#![no_std]

extern crate alloc;

pub mod akpi;
pub mod bindung;
pub mod pci;

pub use akpi::Grund as AkpiGrund;
pub use bindung::{Inventar, Karte, TreiberKap};
pub use pci::{Bar, BarTyp, Kopf};
