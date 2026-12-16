# Ross — Toolchain & Build

## Ausgangslage (geprueft 2026-12-16)

- Geteilte, **eingefrorene** Toolchain: `source /home/artak/Projekt/.share/toolchain/rust/env.sh`
  → rustc/cargo **1.98.1**, `CARGO_HOME=.share/toolchain/rust`, `RUSTUP_HOME=.share/toolchain/rustup`.
- Diese Toolchain hat **nur** die Targets `x86_64-unknown-linux-gnu` + `wasm32-unknown-unknown`.
  **Kein** `x86_64-unknown-uefi`, **kein** `aarch64`.

## Der Unterschied: Crate ≠ Target (wichtig!)

- **Crates/Pakete** (`cargo add`/`fetch`) landen im `registry/`-Cache (CARGO_HOME). Das ist
  **additiv** und aendert die Aufloesung anderer Projekte nicht (deren `Cargo.lock` pinnt selbst).
- **Ein Compile-Target** (z. B. `x86_64-unknown-uefi`) ist **kein Crate**, sondern eine
  **Toolchain-Komponente** (`rust-std-<target>`) in `RUSTUP_HOME`. Hinzufuegen =
  `rustup target add` → Eingriff in die eingefrorene geteilte Toolchain → nach Projektregeln
  nicht erlaubt, und wuerde die geteilte Umgebungveraendern.

  Selbst ein `#![no_std]`-Kernel braucht `core` des Ziels → die rust-std-Komponente.

## Beschluss: isolierte Toolchain unter `ross/.tools/`

Statt die geteilte Toolchain anzufassen, liegt eine **eigene Toolchain** im Projekt unter
`.tools/` (separates `RUSTUP_HOME`/`CARGO_HOME`). Vorteile: geteilte Toolchain und das
andere Projekt bleiben unberuehrt; Ross kann `uefi`/spaeter `aarch64`-Targets frei haben.

### Einrichtung (einmalig, benoetigt Netzwerk)

```sh
export RUSTUP_HOME="/home/artak/Projekt/os/ross/.tools/rustup"
export CARGO_HOME="/home/artak/Projekt/os/ross/.tools/cargo"
# rustup-Binary aus der geteilten Toolchain verwenden, aber in .tools installieren:
source /home/artak/Projekt/.share/toolchain/rust/env.sh   # bringt `rustup` in den PATH
RUSTUP_HOME="$PWD/.tools/rustup" CARGO_HOME="$PWD/.tools/cargo" rustup install 1.98.1
RUSTUP_HOME="$PWD/.tools/rustup" CARGO_HOME="$PWD/.tools/cargo" rustup default 1.98.1
RUSTUP_HOME="$PWD/.tools/rustup" CARGO_HOME="$PWD/.tools/cargo" \
  rustup target add x86_64-unknown-uefi
# Hinweis: Ross ist **nur 64-Bit (x64+)**. Später kommt `aarch64-unknown-uefi` (auch 64-Bit).
# NIEMALS einen 32-Bit-Target (`i586`/`i686`/`armv7`) installieren — passt nicht zu §14.
```

Danach zeigt `rust-toolchain.toml` im Repo auf `1.98.1` + die uefi-Targets, damit Builds
reproduzierbar sind und rustup die lokale `.tools`-Toolchain nutzt (nicht die geteilte).

### Build (Host-Logik, keine Toolchain-Aenderung)

```sh
source /home/artak/Projekt/.share/toolchain/rust/env.sh
cargo test --workspace --offline
```

### Build (echtes UEFI-Image, nach Einrichtung von .tools)

```sh
# isolierte Toolchain aktiv, geteilte bleibt unberuehrt:
RUSTUP_HOME="$PWD/.tools/rustup" CARGO_HOME="$PWD/.tools/cargo" \
  cargo check  --target x86_64-unknown-uefi -p ross-kernel   # beweist: uefi-core da
```

Das eigentliche `.efi`-Artefakt (UEFI-Einstritt + GOP-Framebuffer) folgt in M0, sobald
`.tools` steht und die benoetigten Crates (z. B. `uefi`) geholt werden duerfen.

## Regeln, die hier gelten

- Die geteilte Toolchain unter `.share/toolchain/` wird **nie** veraendert/aktualisiert.
- Ross-Crates gehen **nur** nach `.tools/cargo` (lokal), nicht in die geteilte Registry.
- `rustup update/self update/component add` gegen die geteilte Toolchain: verboten.
