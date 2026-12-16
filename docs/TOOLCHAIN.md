# Ross — Toolchain & Build

## The important distinction: Crate ≠ Target

- **Crates/packages** (`cargo add`/`fetch`) land in a registry cache
  (`CARGO_HOME`). This is additive and does not change how other projects
  resolve their dependencies (each pins its own `Cargo.lock`).
- **A compile target** (e.g. `x86_64-unknown-uefi`) is **not a crate** but a
  **toolchain component** (`rust-std-<target>` inside `RUSTUP_HOME`).
  Adding it means `rustup target add` — a modification of an installed
  toolchain. Even a `#![no_std]` kernel needs the target's `core`, so there is
  no way around the rust-std component.

## Decision: isolated toolchain under `ross/.tools/`

Instead of modifying any shared system toolchain, Ross uses **its own
toolchain** in the project directory (separate `RUSTUP_HOME`/`CARGO_HOME`
under `.tools/`). Benefits: nothing outside the project is ever touched;
Ross can freely add `x86_64-unknown-uefi` (and later `aarch64-unknown-uefi`).

Ross is **64-bit only (x64+)**: never install a 32-bit target
(`i586`/`i686`/`armv7`) — it contradicts the architecture spec (§14).

### One-time setup (requires network) — DONE on the maintainer machine

The isolated toolchain under `.tools/` (rustup 1.98.1 + `x86_64-unknown-uefi`)
is already set up on the build machine; `.tools/` is gitignored. For a fresh
machine, run:

```sh
export RUSTUP_HOME="$PWD/.tools/rustup"
export CARGO_HOME="$PWD/.tools/cargo"
rustup install 1.98.1
rustup default 1.98.1
rustup target add x86_64-unknown-uefi
```

A `rust-toolchain.toml` pointing at `1.98.1` + the UEFI target makes builds
reproducible and keeps rustup on the local `.tools` toolchain.

## Build (host logic, no toolchain changes)

```sh
cargo test --workspace --offline
```

Builds and tests the portable core logic (protection classes, A/B slots,
OS detection) on the host target with zero external crates.

## Build (real UEFI image, after `.tools/` setup)

```sh
RUSTUP_HOME="$PWD/.tools/rustup" CARGO_HOME="$PWD/.tools/cargo" \
  cargo build --release --target x86_64-unknown-uefi -p ross-kernel --features efi
```

This produces `ross-kernel.efi` (PE32+ EFI application, x86-64). It boots: in
QEMU + OVMF the kernel reaches its entry point in long mode via the standard
fallback path `\EFI\BOOT\BOOTX64.EFI` and prints its banner.

## Boot test in QEMU (no system install)

`scripts/setup-qemu.sh` downloads Debian packages (`apt-get download`) and
unpacks them with `dpkg -x` into `.tools/qemu/` — nothing is installed
system-wide. Then `scripts/boot-qemu.sh` builds the kernel, writes a FAT16
superfloppy ESP image (`scripts/mkfat.py`, stdlib only) and boots it headless
with serial capture. Success criterion: the banner line appears in
`.tools/boot/serial.log`.

> Lesson from M0 (documented because it will bite again): EDK2 picks
> FAT12/16/32 by **cluster count**, not by the boot-sector label. An ESP with
> fewer than 4085 clusters is read as FAT12 — every multi-cluster file then
> fails with `IO Error`. `mkfat.py` builds 32 MiB images (≈8000 clusters)
> deliberately.

## Rules that apply here

- Shared/system toolchains are **never** modified or updated by this project.
- The UEFI toolchain and QEMU stack live **only** under `.tools/` (gitignored).
- Host builds/tests keep using the shared toolchain; when a dependency in
  `Cargo.lock` is missing there, fetching it (`cargo fetch`) adds it to the
  shared **registry cache** — cache entries never change any toolchain's
  behaviour.
- `rustup update` / `rustup self update` / `rustup component add` against a
  shared toolchain: forbidden.
