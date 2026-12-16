//! Ross-Kernel-Skelett (M0). Als `no_std`-Bibliothek ist die reine Logik bereits
//! auf dem HOST-Target baubar. Der `#![no_std] #![no_main]`-Einstieg + Framebuffer
//! (UEFI GOP) + Interrupten + erster Userspace-Task folgen, sobald das
//! `x86_64-unknown-uefi`-Target in der lokalen Toolchain liegt (docs/TOOLCHAIN.md).

#![cfg_attr(not(test), no_std)]

/// Untergrenze an RAM, damit der Desktop-Modus startet (KiB). Headless braucht weniger.
pub const MIN_DESKTOP_RAM_KIB: u64 = 16 * 1024;

/// Reicht der vorhandene RAM fuer den Desktop-Start?
pub fn desktop_boot_moeglich(ram_kib: u64) -> bool {
    ram_kib >= MIN_DESKTOP_RAM_KIB
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kleiner_ram_reicht_nicht_fuer_desktop() {
        assert!(!desktop_boot_moeglich(MIN_DESKTOP_RAM_KIB - 1));
    }

    #[test]
    fn genugender_ram_reicht() {
        assert!(desktop_boot_moeglich(MIN_DESKTOP_RAM_KIB));
        assert!(desktop_boot_moeglich(1_048_576)); // 1 GiB
    }
}
