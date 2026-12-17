# Ross — a modular, gaming-optimized operating system in Rust

*[Deutsch](README.de.md)*

**RosS** = **R**ust **o**pen **s**ource **S**ystem — the name is the mission,
and the repo spelling `RosS` keeps the two capital letters that make it.

**Ross** is a free, GPL-licensed operating system written from scratch in Rust —
not a Linux distribution, not a fork. A small **microkernel** provides scheduling,
memory and IPC; everything users actually touch (file manager, browser, gaming,
AI assistant) is a **signed, installable module** (`.rpp`). Built for **x86_64 +
UEFI**, secure by design (Secure Boot, ed25519 signatures, A/B updates with
rollback) and accessible by design (keyboard, voice, screen reader, controller).

> ⚠️ **Status: early development (milestone M2)** — the `ross-kernel.efi`
> (PE32+ EFI app) **boots in QEMU/UEFI**; the module mechanism (`.rpp`,
> signature chain, lifecycle, broker/IPC, identities), the A/B update machine
> with anti-rollback, the audio mixer core, and the block layer with a strict
> GPT parser plus Ross partition plan (root A/B, scratch) are implemented and
> host-tested in [`rossmod`](rossmod)/[`rossaudio`](rossaudio)/[`rossblk`](rossblk);
> the storage self-test runs visibly at boot (banner `STORAGE OK`) and the
> disk search finds the Ross test disk on real firmware BlockIO (QEMU
> acceptance: `Ross-Layout …`) while naming foreign partitions
> (Windows/NTFS, Linux/ext, ESP/FAT) from type GUID and superblock magic
> alone — nothing on them is ever read. Memory saving per §7 is next in
> tree: LZ77 + a budgeted, LRU-evicting zRAM pool + scratch slots that
> re-open cleared on every boot
> ([`rosszram`](rosszram), banner `…+zram+scratch`). Since M2-7
> [`rossbtrfs`](rossbtrfs) reads Btrfs images safely — SINGLE profile only,
> CRC32C only, checksum before any field word, proven against a golden image
> built by an independent second implementation. Device drivers (disk,
> sound, net), the Btrfs root and the GUI toolkit build on top in M2. Since
> M2-8 the GUI foundation stands: an a11y tree in AccessKit vocabulary with
> enforced ground rules (one action space for all four input paths, a checked
> tree instead of half-truths) and string keys instead of hardcoded text
> ([`rossgui`](rossgui), §21). And since M2-9
> [`rossnvme`](rossnvme) speaks NVMe as pure no_std logic — NVM profile
> gates, PRP caps, MDTS limits, TRIM via Dataset Management, bounded poll
> loops — proven against a scripted controller as an independent second
> implementation. Since M2-10 the kernel docks it directly (raw PciIo
> binding, own IO ring past the firmware), M2-11 mounts the Btrfs root from
> both slot partitions on real media and M2-12 writes through Ross' own
> ring (scratch fire probe). Since M2-13 the signed A/B update path runs on
> that media end to end: a persistent boot-state record
> ([`rossblk::zustand`](rossblk/src/zustand.rs), second implementation
> `scripts/mkstate.py`), a depot partition carrying one `.rpp` package
> ([`rossmod::depot`](rossmod/src/depot.rs), built independently by
> `scripts/mkupdate.py`, golden-image test), staging to the inactive slot,
> and prove/confirm/rollback with an anti-rollback floor — accepted by a
> three-boot `boot-qemu.sh` run on state-preserving media.
> Architecture spec: [`docs/00-zielbild-en.md`](docs/00-zielbild-en.md)
> (also available [in German](docs/00-zielbild-de.md)); mechanism details:
> [`docs/01-module-mechanism.md`](docs/01-module-mechanism.md),
> [`docs/02-updates-and-audio.md`](docs/02-updates-and-audio.md),
> [`docs/03-block-and-gpt.md`](docs/03-block-and-gpt.md),
> [`docs/04-zram-and-scratch.md`](docs/04-zram-and-scratch.md),
> [`docs/05-btrfs-lesen.md`](docs/05-btrfs-lesen.md),
> [`docs/06-gui-grundfundament.md`](docs/06-gui-grundfundament.md),
> [`docs/07-nvme-logic.md`](docs/07-nvme-logic.md).

## What makes Ross different

- **Modules, not distro packages.** Every feature ships as a signed `.rpp`
  package with declared capabilities; uninstalling a module never breaks boot
  (protected classes: `core`/`system` cannot be removed).
- **Per-user installs, shared on demand.** Users install games into their own
  folder without admin rights; a game can then be shared read-only with other
  users — binaries stored once, saves and settings strictly per user.
- **Security as a chain, not a patch.** UEFI Secure Boot → bootloader verifies
  kernel → kernel verifies modules (ed25519 + BLAKE3), anti-rollback, A/B
  slots with automatic rollback to the last known-good state.
- **Gaming first-class.** Dedicated gaming module (Vulkan, launcher); full-screen
  Windows/Linux guests via GPU passthrough in V1, native game runtime planned
  for V2. 64-bit only (x64+) — no legacy 32-bit kernel.
- **Integrated AI assistant.** Local inference (llama.cpp) by default, cloud
  optional; window access only through explicit per-window consent, every
  system change is a previewed, rollback-able transaction.
- **Accessible by design.** Four equivalent input methods from day one:
  keyboard+mouse, voice control, screen reader, and gamepad — all routed
  through the same action space. UI strings are translation keys from the
  start (German + English at V1).
- **Kind to hardware.** Read-only system image, Btrfs with snapshots,
  zRAM-first memory strategy, SSD/NVMe-friendly minimal writes.

## Roadmap (summary)

| Milestone | Deliverable |
|---|---|
| **M0** ✅ | Bootloader (UEFI+CSM, A/B slots, OS detection) + minimal UEFI kernel, bootable in QEMU |
| **M1** ✅ | Module mechanism (`.rpp`, signatures, lifecycle, IPC, rollback) + identities |
| **M2** 🔨 | Btrfs + read-only root + zRAM + audio/network + signed A/B updates |
| **M3** | Desktop shell, Explorer, settings, installer, rescue system |
| **M4** | AI module (`ai.inference`) + voice control / screen reader |
| **M5–M7** | GPU compute (Vulkan, multihead) → guests via passthrough → gaming module |

Details and all architectural decisions: [`docs/00-zielbild-en.md`](docs/00-zielbild-en.md).

## Repository layout

```
rosslib/   protected classes, install scopes, A/B slot logic (no_std, tested)
rossmod/   module mechanism: manifest, .rpp, lifecycle, broker/IPC, updates
rossaudio/ audio core: mixer with latency path, §22 docking rules
rossblk/   block layer: BlockDevice, strict GPT, Ross partition plan
kernel/    kernel skeleton (host-testable logic; UEFI entry to follow)
boot/      bootloader logic: OS detection by signature, slot selection
docs/      goal/spec document, toolchain notes, references
```

## Build & test (host, offline, zero dependencies)

```sh
cargo test --workspace --offline
```

Requires Rust 1.98+; no network access needed. (On the maintainer's build
machine the pinned shared toolchain is activated via its own `env.sh` — that
step is environment-specific, any standard Rust install works identically.)

Building the real bootable UEFI image requires the isolated toolchain under
`.tools/` (kept separate so the shared system toolchain is never touched) — see
[`docs/TOOLCHAIN.md`](docs/TOOLCHAIN.md).

## Contributing

The architecture is settled (v16) and documented in
[`docs/00-zielbild-en.md`](docs/00-zielbild-en.md); issues and discussion are
welcome in English or German. Before proposing changes to core decisions
(module format, trust chain, protection classes), read the spec.

## License

GPL-3.0-only. See [LICENSE](LICENSE).
