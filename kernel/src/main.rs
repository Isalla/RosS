//! Ross-Kernel M0 — UEFI-Einstieg im 64-Bit-Long-Mode (docs/00-zielbild-de.md §1/§2).
//!
//! M0-Ziel: Der Kernel wird als `ross-kernel.efi` vom UEFI-Firmware-Loader
//! gestartet und meldet sich auf der Konsole — Beweis: Long Mode erreicht,
//! 64-Bit-only wie in §14 festgelegt (kein Trampolin, UEFI uebergibt direkt).
//! Interrupts, Tasks und GOP-Framebuffer folgen in den naechsten M0-Schritten.
//!
//! Bauen (isolierte .tools-Toolchain):
//! ```sh
//! cargo build --release --target x86_64-unknown-uefi -p ross-kernel --features efi
//! ```

#![cfg_attr(not(test), no_std)]
#![cfg_attr(target_os = "uefi", no_main)]

#[cfg(target_os = "uefi")]
mod efi {
    use uefi::entry;
    use uefi::prelude::*;

    /// Vom UEFI-Firmware-Loader aufgerufen — bereits im Long Mode (64-Bit).
    #[entry]
    fn efi_main(_image_handle: Handle, system_table: SystemTable<Boot>) -> Status {
        let mut st = system_table;
        if uefi::helpers::init(&mut st).is_err() {
            // Ohne init koennen wir weder println! noch Boot-Services sicher
            // nutzen — still zurückgeben, der Bootloader (§8) faellt auf Slot B.
            return Status::UNSUPPORTED;
        }

        uefi::println!("Ross kernel M0 — Long Mode erreicht.");
        uefi::println!("Ross = Rust open source System (GPL-3.0)");
        uefi::println!("Als Nächstes: Interrupts, erster Task, GOP-Framebuffer.");

        // M0 steht bewusst hier: kein Reboot, kein Panic. Der Scheduler-Rahmen
        // (M1) wird spaeter an dieser Stelle aufgespannt; stall() haelt die
        // Firmware-aetige Kontrolle, ohne die CPU heiss zu drehen.
        loop {
            st.boot_services().stall(1_000_000);
        }
    }
}

// Host-Bau des Bins ist nur mit `--features efi` vorgesehen (required-features);
// dieser Zweig haelt das Package fuer Fremd-Targets trotzdem gueltig.
#[cfg(not(target_os = "uefi"))]
fn main() {}
