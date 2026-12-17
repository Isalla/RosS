//! Bootloader-Logik (M0): OS-Erkennung per Bootsignatur + Zuordnung (docs §2).
//! Rein `no_std`/core -> auf dem HOST-Target testbar. Das textbasierte Menue und
//! der eigentliche EFI-Laden/Chainload kommen mit dem uefi-Target (docs/TOOLCHAIN.md).

#![cfg_attr(not(test), no_std)]

/// Ein vom Bootloader erkanntes Zielsystem (§2).
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Found {
    Ross,
    RossRescue,
    WindowsLegacy, // Win 95-XP, BIOS/CSM-Chainload
    WindowsUefi,   // Win Vista-11, UEFI-Chainload
    Linux,
    MacOs, // nur best-effort: EFI weiterreichen
    Unknown,
}

/// Ordnet einen erkannten Pfad-/Dateinamen (als Bytes) einem Zielsystem zu.
/// Bewusst defensiv: Ross + Rescue zuerst (geschuetzte Eintraege), dann Fremd-OS.
pub fn erkenne(pfad: &[u8]) -> Found {
    let up = |b: u8| b.to_ascii_uppercase();
    let contains = |needle: &[u8]| {
        if needle.len() > pfad.len() {
            return false;
        }
        (0..=pfad.len() - needle.len()).any(|i| {
            needle
                .iter()
                .enumerate()
                .all(|(j, c)| up(pfad[i + j]) == up(*c))
        })
    };

    if contains(b"ROSSRESCUE") || contains(b"ROSSRECOVERY") {
        Found::RossRescue
    } else if contains(b"ROSS") {
        Found::Ross
    } else if contains(b"BOOTMGFW.EFI") || contains(b"MICROSOFT") {
        Found::WindowsUefi
    } else if contains(b"BOOTMGR") {
        Found::WindowsLegacy
    } else if contains(b"VMLINUZ") {
        Found::Linux
    } else if contains(b"MACOS") || contains(b"APPLEBOOT") {
        Found::MacOs
    } else {
        Found::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rescue_vor_ross() {
        assert_eq!(erkenne(b"\\EFI\\ROSSRESCUE\\rescue.efi"), Found::RossRescue);
    }

    #[test]
    fn ross_erkannt() {
        assert_eq!(erkenne(b"\\EFI\\ROSS\\ross.efi"), Found::Ross);
    }

    #[test]
    fn windows_uefi_und_legacy() {
        assert_eq!(
            erkenne(b"/EFI/Microsoft/Boot/bootmgfw.efi"),
            Found::WindowsUefi
        );
        assert_eq!(erkenne(b"\\BOOTMGR"), Found::WindowsLegacy);
    }

    #[test]
    fn linux_und_macos() {
        assert_eq!(erkenne(b"/boot/vmlinuz-6.6"), Found::Linux);
        assert_eq!(erkenne(b"/System/Library/CoreServices"), Found::Unknown); // bewusst defensiv
        assert_eq!(
            erkenne(b"/EFI/APPLE/EXTENSIONS/Firmware/AppleBoot.efi"),
            Found::MacOs
        );
    }
}
