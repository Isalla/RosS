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

> ⚠️ **Status: development — M0–M8 ✅ · M12–M18 ✅ (incl. M21) · current site: M22.**
> Ross' `ross-kernel.efi` (PE32+ EFI app) **boots in QEMU/UEFI** and drives real
> PCI devices in polled mode: NVMe ([`rossnvme`](rossnvme)), Intel-HDA
> ([`rosshda`](rosshda)) and e1000 ([`rossnet`](rossnet)) each on a single
> `Geraet` seam, host-proven against QEMU-faithful mocks; the device foundation
> is checksum-guarded ACPI/PCI enumeration with ID-based driver binding
> ([`rossinventar`](rossinventar), M17, [docs/35](docs/35-m17-geraete-enumeration.md)).
> The trust chain is now **real crypto**: hand-implemented SHA-256/512 + Ed25519
> in `rosslib` (M13, no third-party crates), an append-only hash-chained event
> journal on the state partition (M14), a purpose-bound anchor board with N-of-M
> quorum — swaps only on a real keystroke — plus auditor certificates (M21), one
> execution gate on the production path (M15), and a change-rate warden with a
> honeypot field against ransomware (M16). M18 ([docs/36](docs/36-m18-echte-block-eingabe.md))
> is **done**: USB keyboards through Ross' own xHCI driver ([`rossusb`](rossusb),
> HID boot protocol, polled) drive the login entirely over Ross' path (one named
> log line per keystroke, the UEFI firmware driver disconnected before Ross takes
> the controller, i8042/ConIn kept as fallback), and polled `ich9-ahci` block
> access ([`rossahci`](rossahci)) proves itself with a **hash-identity proof** —
> the same file read through Ross' driver yields the same SHA-256 as the UEFI
> Block I/O path, while empty and foreign ports fail closed by name.
> **Current site M22** ([docs/41](docs/41-m22-glasfaser-82599.md)): the 82599ES
> fiber driver (datasheet-verified mock first, silicon via VFIO passthrough);
> M19 (runtime display via PCI BAR, IOMMU, real sound codec) completes the QEMU
> device track. Parked until
> real hardware: AMD-V (M9), Vulkan fullscreen, bare-metal boot.
> Architecture spec: [`docs/00-zielbild-en.md`](docs/00-zielbild-en.md)
> (also [in German](docs/00-zielbild-de.md)); security model (V1–V7, S-packets):
> [`docs/23`](docs/23-sicherheits-modell.md); mechanism details: docs/01–19;
> milestone boards: docs/20–26 (M4–M8) and docs/29–41 (M12–M22);
> toolchain: [`docs/TOOLCHAIN.md`](docs/TOOLCHAIN.md).

## What makes Ross different

- **Modules, not distro packages.** Every feature ships as a signed `.rpp`
  package with declared capabilities; uninstalling a module never breaks boot
  (protected classes: `core`/`system` cannot be removed).
- **Per-user installs, shared on demand.** Users install games into their own
  folder without admin rights; a game can then be shared read-only with other
  users — binaries stored once, saves and settings strictly per user.
- **Security as a chain, not a patch.** UEFI Secure Boot → bootloader verifies
  kernel → kernel verifies modules (real ed25519 + SHA-256, anti-rollback, A/B
  slots with automatic rollback to the last known-good state); every rejected
  path stays provable in the append-only event journal.
- **Nothing guessed, ever.** Foreign partitions are named by type GUID and
  superblock magic alone (never read), execution requires a declared purpose
  and a sponsoring anchor on the board, unknown syscalls and devices are
  refused **by name** (§17 — the project's highest law).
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
| **M2** ✅ | Btrfs + read-only root + zRAM + audio/network + signed A/B updates — proven against NVMe, intel-hda and e1000 under QEMU |
| **M3** ✅ | Desktop shell, Explorer, settings, installer, rescue system + package intake with §17 consent and §9 blocklist — proven on the GOP card, console and real media under QEMU |
| **M4** ✅ | Own inference core (`rossai`: GGUF reader, quantization, BPE, collector, speaker) + AI service on the own stack — proven on a real GGUF image, real POST, host answer under QEMU |
| **M5** ✅ | GPU compute: own Bochs/VBE driver (`rossgpu`), compute rail (`rossai::geraet`, bit-equal to the CPU path), multihead in the compositor, AI at the device |
| **M6** ✅ | Full-screen guests: own VMX hypervisor (`rosshyp`, zero `unsafe`), guest framebuffer window, guest audio via virtio-sound emulation, cloud module; audited gate (docs/23) |
| **M7** ✅ | Gaming module + launcher — games with sound hard-proven (`game.raider`: 389 frames, 0 underruns, 440 Hz probe externally measured), one persistent mixer for guest and native sound |
| **M8** ✅ | Operational stability under virtualization: repeatable boots as a guest (matrix, clean degradation) + robust hypervisor (guest crash isolated, KVM-nested probe); suite `scripts/m8-virtualisierung.sh` as a standing gate |
| **M12** ✅ | File purpose + start entry in the signed manifest (ABI `ross/2`), fail-closed, served as a runtime file catalog (`was_ist`) — an intake program accepts its tree by purpose and refuses non-entry files |
| **M13** ✅ | Real crypto root: hand-implemented SHA-256/512 (FIPS 180-4) + Ed25519 (RFC 8032) in `rosslib`, gold-tested, docked into the existing traits — the trust chain becomes real |
| **M14** ✅ | Append-only event journal chained with SHA-256 on the state partition; first feeders wired; authority export only on explicit user command |
| **M21** ✅ | Anchor board (purpose-bound anchors, N-of-M quorum, revocation), persisted state with anti-rollback floor, swaps only on a real keystroke, auditor certificates for foreign packages; open point: time source |
| **M15** ✅ | Execution gate on the production path: signature → board (duty-bound) → purpose, every refusal named and journalled; rotation & revocation proven across three boots |
| **M16** ✅ | Ransomware defense: change-rate warden on Ross' own file store (`rossmappe`, reversible auto-block, storm-proven) + honeypot field (stages, never blocks legitimate paths) + pattern report |
| **M17** ✅ | Device foundation (`rossinventar`): checksum-guarded ACPI/PCI enumeration, driver binding by vendor/device/class, device-swap proof in q35 |
| **M18** ✅ | Real block & input devices: USB keyboard through Ross' own xHCI driver (`rossusb`, HID boot protocol, polled) and polled `ich9-ahci` block access (`rossahci`) — both **proven under QEMU**: the login runs entirely over Ross' keyboard path (one named log line per keystroke, firmware driver disconnected, hard descriptor caps), and one file read through Ross' AHCI yields the **same SHA-256 as the UEFI BlockIO path**, with empty and foreign ports failing closed by name — board: [docs/36](docs/36-m18-echte-block-eingabe.md) |
| **M19** | Runtime display via PCI BAR, IOMMU DMA isolation, real `intel-hda` backend on the same mixer |
| **M22** 🔨 *(in progress)* | Fiber: 82599ES (ixgbe) as a second network kernel (`rossnet::neun_zehn`) — M22-0 host kernel **taken** (15 gold probes against a datasheet-faithful mock, triple-verified via Linux ≡ DPDK ≡ FreeBSD), M22-1 seam and binding **taken** (capability row `netz 8086:10FB` committed with live dispatch, standard and device-swap QEMU runs green, ARP/HTTP paths refuse the 82599 by name), M22-2 harness `scripts/glasfaser-qemu.sh` **ready** (fail-closed path verified; the build guest still lacks an IOMMU — nested passthrough needs a vIOMMU reboot) — board: [docs/41](docs/41-m22-glasfaser-82599.md) |
| **M20** *(far goal)* | Desktop session: persistent event loop, pointer path, overlapping live windows, killable app processes in their own address space |
| **M9 / V2** ⏸ *(parked)* | AMD-V/SVM backend for `rosshyp`; native Vulkan gaming and bare-metal boot — need the real machine |

Details and all architectural decisions: [`docs/00-zielbild-en.md`](docs/00-zielbild-en.md). The security model — what Ross is vaccinated against by design — is in [`docs/23`](docs/23-sicherheits-modell.md).

## Repository layout

```
rosslib/      protection classes, install scopes, A/B slots, the real crypto core
rossmod/      module mechanism: manifest, .rpp, lifecycle, broker/IPC, updates
rossaudio/    mixer with latency path (§22 docking rules)
rossblk/      block layer: BlockDevice, strict GPT, Ross partition plan, state records
rosszram/     memory saving: LZ77 + budgeted LRU zRAM pool + scratch slots
rossbtrfs/    read-only Btrfs reader: CRC32C before any field word
rossgui/      a11y tree (AccessKit vocabulary), i18n string keys, one action space
rossnvme/ rosshda/ rossnet/ rossusb/   device kernels on one `Geraet` seam:
              NVMe, Intel-HDA, e1000, xHCI+HID — polled, mock-proven, no_std
rossgpu/      display device kernel: Bochs-VBE/std-VGA, mode, double buffer, EDID
rossdisplay/  compositor: own 5×7 font, RGBA surface, window stack with focus
rossshell/    desktop domain: targets, app grid, shortcuts, Explorer, settings
rossmedia/ rossvideo/   WAV player, JPEG-subset frame decoder — synced to one counter
rossspiele/   gaming module: game contract, catalog, `game.raider`
rossai/ rossmodell/     inference core (GGUF, BPE, speaker), model store
ross-orakel/  machine-readable counter-check (V1): decoder, symbolic pass, VMCS rules
rosshyp/      VMX hypervisor core (guest fullscreen, M8 isolation proofs)
rosspaket/    package management: publisher anchors, offers, consent, §18 CLI twin
rossinstall/ rossrecovery/ rossrescue/  installer, rescue tool logic, standalone rescue .efi
rossjournal/  append-only, hash-chained event journal (S-3)
rossanker/    anchor board + auditor certificates (S-10)
rossmappe/    Ross' own writable file store with change-rate warden (S-2)
rossinventar/ checksum-guarded ACPI/PCI enumeration + driver binding (M17)
kernel/       Ross kernel (freestanding, UEFI-only; host-testable core logic)
boot/         bootloader: OS detection by signature, A/B slot choice
docs/         goal/spec (00), security model (23), per-milestone boards (29–41)
scripts/      QEMU acceptance runs per milestone (e.g. `gervat-qemu.sh`,
              `sturm-qemu.sh`, `wechsel-qemu.sh`, `m8-virtualisierung.sh`)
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
[`docs/TOOLCHAIN.md`](docs/TOOLCHAIN.md). Every milestone has its own QEMU
acceptance script under `scripts/`; the standing stability gate is
`scripts/m8-virtualisierung.sh` (needs `/dev/kvm` for the nested part).

## Contributing

The architecture is settled (v16) and documented in
[`docs/00-zielbild-en.md`](docs/00-zielbild-en.md); issues and discussion are
welcome in English or German. Before proposing changes to core decisions
(module format, trust chain, protection classes), read the spec.

## License

GPL-3.0-only. See [LICENSE](LICENSE).
