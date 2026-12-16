# Ross

Ein **GPL Open-Source**, modulares, stabiles und sicheres OS in Rust — stark aufs
Spielen optimiert, mit austauschbaren Modulen. Die vollstaendige Architektur steht
in [`docs/00-zielbild.md`](docs/00-zielbild.md).

## Status: M0 (Grundgeruest)

Dieses Geruest ist ein Cargo-Workspace mit der **portablen Kernlogik**, die schon
auf dem **Host-Target ohne Fremd-Crates und ohne Toolchain-Eingriff** baut und
testet. Das echte bootbare UEFI-Image braucht das `x86_64-unknown-uefi`-Target —
dafuer liegt eine **isolierte Toolchain unter `.tools/`** (siehe
[`docs/TOOLCHAIN.md`](docs/TOOLCHAIN.md)); die geteilte Toolchain bleibt unberuehrt.

## Workspace

- `rosslib/` — Schutzklassen, Install-Scope, A/B-Slots (`no_std`, getestet).
- `kernel/`  — Kernel-Skelett (M0): Logik host-baubar; `#![no_main]`-UEFI-Einstieg folgt.
- `boot/`    — Bootloader: OS-Erkennung per Signatur + Slot-Wahl; EFI-Exit folgt.
- `docs/`    — Zielbild (`00-zielbild.md`) + Toolchain/Build (`TOOLCHAIN.md`).

## Bauen & Testen (Host, offline, keine Abhaengigkeiten)

```sh
source /home/artak/Projekt/.share/toolchain/rust/env.sh
cd /home/artak/Projekt/os/ross
cargo test --workspace --offline
```

Das laeuft mit der geteilten, eingefrorenen Toolchain (rustc 1.98.1) — es wird
nichts heruntergeladen und kein Toolchain-Zustand veraendert.

## Bootbares UEFI-Image (nach Freigabe des uefi-Targets)

siehe `docs/TOOLCHAIN.md` (isolierte `.tools`-Toolchain + `x86_64-unknown-uefi`).

## Lizenz

GPL-3.0-only.
