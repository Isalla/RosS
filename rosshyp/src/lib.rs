//! Ross Hypervisor-Kern (M6-1): die VMX-Logik, no_std und ohne ein einziges
//! `unsafe`.
//!
//! Der Crate kennt keine Assembler-Instruktionen — er **denkt** über VMX:
//! Capability-MSR-Werte werden gedeutet ([`faehigkeiten`]), Steuerungen nach
//! der Erlaubnislehre der Capability-Hälften gesetzt ([`steuerungen`]), die
//! Extended Page Tables gebaut ([`ept`]), der VMCS-Füllplan geschrieben
//! ([`vmcs`]) und der Gast-Postkasten kodiert ([`post`]). Der Kernel führt
//! die Instruktionen aus (VMXON, VMCLEAR, VMWRITE, VMLAUNCH) — hier lebt,
//! **was** er schreiben darf und **warum**.
//!
//! Die Zahlen sind zweifach verifiziert: Linux-Sourcespiegel
//! `.share/referenz/ross-vmx-quellen/` (`vmx.h`, `vmx-uapi.h`,
//! `msr-index.h`, Stand 19.12.2026, master). Kernpunkte:
//!
//! * Capability-MSRs tragen in den niederen 32 Bit die **Erlaubnis, Null zu
//!   sein** — eine Null heißt dort: dieses Steuerbit MUSS eins sein. Die
//!   oberen 32 Bit sagen, was überhaupt eins sein darf. [`steuerungen`]
//!   kennt nur diese Lehre; nichts wird geraten.
//! * `IA32_VMX_BASIC` Bits 30:0 = VMCS-Revisionskennung (sie muss im
//!   VMXON-Bereich und im VMCS vorn stehen), Bits 44:32 = VMCS-Größe,
//!   Bit 55 = echte Steuer-MSRs vorhanden.
//! * `IA32_FEATURE_CONTROL` (0x3A): VMXON verlangt Bit 0 (gesperrt) UND
//!   Bit 2 (VMX außerhalb SMX). Ein ungesperrter, unbeistreifter Rechner
//!   ist kein Hypervisor-Gelände — benannter Absageschein.

#![no_std]
#![forbid(unsafe_code)]

pub mod ept;
pub mod faehigkeiten;
pub mod gasttafel;
pub mod post;
pub mod steuerungen;
pub mod ton;
pub mod vmcs;

pub use ept::{Ept, EptGrund};
pub use faehigkeiten::{echte_form, Faehigkeiten, Grund as FaehigkeitsGrund, MsrSatz};
pub use gasttafel::{GastGrund, GastTafel};
pub use post::{art_aus_exit_grund, Art, Brief, Postkasten, ZAUBER, ZAUBER_VERSION};
pub use steuerungen::{SteuerGrund, SteuerSaetze, SteuerZiel};
pub use ton::{Speicher, VirtioTon, TON_KAPPE};
pub use vmcs::{
    feld_name, fuellplan, kopf_wort, Betrieb, EingangsGrund, Feld, Plan, FELDER, PLAN_MAX,
};
