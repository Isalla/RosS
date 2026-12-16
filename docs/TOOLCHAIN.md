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
  cargo check --target x86_64-unknown-uefi -p ross-kernel   # proves: uefi core present
```

The actual `.efi` artifact (UEFI entry point + GOP framebuffer) follows with
M0 once `.tools/` is set up and the needed crates (e.g. `uefi`) may be fetched.

## Rules that apply here

- Shared/system toolchains are **never** modified or updated by this project.
- Ross crates go **only** into `.tools/cargo` (local), not into any shared registry.
- `rustup update` / `rustup self update` / `rustup component add` against a
  shared toolchain: forbidden.
