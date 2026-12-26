# Ross — Signed A/B updates & audio core (M2, part 1)

Two M2 carriers are pure policy/logic and are finished ahead of the device
drivers they will later feed: the **update machine** (`rossmod::update`) and
the **mixer core** (`rossaudio`). Spec basis: §8 (A/B), §15 (anti-rollback),
§21 (accessibility audio), §22 (docking rules).

## A/B updates (`rossmod::update`)

An update package is an ordinary `.rpp` container whose manifest carries the
update descriptor instead of the module descriptor:

```toml
target = "kernel"        # or a reverse-dotted module name
version = "0.2.0"        # semver, same strict rules as module manifests
nonce = 7                # monotonic anti-rollback counter
```

Unknown keys are rejected (same strictness as module manifests). The state
machine has **no exit-less state** — the classic way update systems die:

```
Idle ─stage()→ Staged ─activate()→ Pending(attempts=3) ─confirm()→ Idle(ground up)
 │                                       │
 └─ signature/nonce/noop fail → refuse   └─ boot_failed()×3 → fallback to good slot
```

- `stage()` verifies the signature **first**, then structure, then anti-
  rollback (`nonce > floor`), then sense (noop/refuse ghost target). A valid
  signature is never enough to skip the floor.
- `activate()` moves `Bootset.active` to the staged (inactive) slot and arms
  3 boot attempts.
- `confirm()` — only after a successful boot — raises the floor and marks the
  slot good. A failed, never-confirmed activation raises **nothing**.
- `boot_failed()` counts down; exhausted attempts flip `active` back to
  `good`. `force_fallback_if_exhausted()` covers the crash-before-report case
  (boot path calls it before loading anything).
- Uninstalled modules keep their floor: a deleted app cannot be reborn as an
  older, revoked nonce.
- Kernel/core targets are not uninstallable (same `rosslib::deinstallierbar`
  rule as the lifecycle).

## Audio core (`rossaudio`)

The single mixer every sound client docks into: media player (M3), games (M7),
the browser guest via virtio-sound (M6), speech output (§21).

- **Docking is policy, not plumbing (§22):** `dock(class, allow_list, …)`
  mints a stream only if the class holds the `audio` capability — the very
  `AllowList` the broker uses for ports. There is no “connect for testing”.
- **Integer mixing with saturation:** i16 in, i32 accumulate, clamp out —
  30000 + 30007 becomes 32767, never −32768.
- **Two latency policies, testable:**
  - `Realtime` (game/call): 512-frame reserved ring, `submit` at capacity
    returns `Full` — **no silent sample loss**, the client must pace.
  - `Buffered` (background/media): 8192-frame ring, overflow drops the
    *oldest* samples (`dropped_frames` counts) — freshness over completeness.
- **Underruns are counted, never noise:** missing samples render as silence
  and increment `underruns`; the daemon (later) tunes buffer sizes from this.
- Device driver docks at the bottom at `pull(period)`: one call = one period,
  hard size caps (`submit_cap`, ring size) everywhere.

## What lands where (M2 remainder)

| piece | status |
|---|---|
| update machine + anti-rollback (host logic) | ✅ this crate |
| mixer core + docking rules (host logic) | ✅ `rossaudio` |
| block layer + GPT + Ross partition plan | ✅ `rossblk` (M2-3, [docs/03](03-block-and-gpt.md)) |
| real device stack: firmware BlockIO → `BlockDevice`, boot-time disk probe | ✅ kernel `disks` (M2-4, read-only) |
| foreign partition detection (Windows/Linux/Apple): type GUID + Superblock-Magic, nothing read | ✅ `rossblk::probe` (M2-5) |
| Btrfs reader (read-only, CRC32C, SINGLE) | ✅ `rossbtrfs` (M2-7, [docs/05](05-btrfs-lesen.md)) |
| Btrfs root mount on real devices | ✅ M2-11: Kernel mountet beide Slot-Partitionen jeder Ross-Platte (BlockIO + eigener NVMe-Ring); leerer Slot scheitert benannt an der Prüfsumme |
| zRAM pool + LZ77 + scratch slots (cleared every boot, §7) | ✅ `rosszram` (M2-6, [docs/04](04-zram-and-scratch.md)) |
| network ports | M2 — needs device stack |
| NVMe host logic (PRP, MDTS, TRIM, bounded polls) | ✅ `rossnvme` (M2-9, [docs/07](07-nvme-logic.md)) + Kernel-Andock (M2-10): handgezeichnete PciIo-Rohbindung, eigener Ring bis zur Partitionstafel — abgenommen an QEMU `-device nvme` (`boot-qemu.sh`-Verdict); Schreibpfad auf echtem Medium seit M2-12 (Scratch-Feuerprobe) |
| signierte A/B-Updates auf echtem Medium | ✅ M2-13: Boot-Zustand auf State-Partition (`rossblk::zustand`, 48-B-Datensatz + CRC-32, Zweit-Implementierung `scripts/mkstate.py`), Update-Depot auf Depot-Partition (`rossmod::depot` + `scripts/mkupdate.py`, Goldbild-Test `rossmod/tests/depot_gold.rs`), Payload auf den inaktiven Slot durch den eigenen NVMe-Ring, Rücklesevergleich, Vormerkung → Versuch → Bestätigung/Rückfall mit Anti-Rollback-Boden — Dreifachstart mit zustandserhaltenem Medium in `boot-qemu.sh` bewiesen (Anlegen, Bestätigen, Rückfall auf Rettungsstand bei injizierter Fehlerlage). Signatur-Backend: dokumentierter Platzhalter (FNV-1a-Toy, wie die Container-Tests); echtes Krypto folgt mit Crate-Freigabe, Format und Pfade bleiben |
| device drivers (HDA/USB sound) | M2 |
| GUI toolkit (Ross-native) with a11y tree + string keys (§21) | 🟨 `rossgui` (M2-8, [docs/06](06-gui-grundfundament.md)) — a11y tree + i18n core done; in-house widgets land in M20-5 ([docs/38](38-m20-desktop-sitzung.md)) |

## Tests

`cargo test -p rossmod -p rossaudio` — 12 new tests on top of the existing 46:
crash-loop fallback, anti-rollback floor (including after uninstall),
signature-first order, ghost targets and noops, busy rejection; mixer:
capability-gated docking, saturation both directions, gain/master fixed-point
math, underrun accounting, realtime-full vs buffered-drop, undock cleanup,
size caps.

Since M2-13 the depot has its own golden-image test (`rossmod/tests/depot_gold.rs`,
3 tests): the byte-exact depot built by the independent `scripts/mkupdate.py`
(second implementation) must be read back by the Rust parser — head-to-head
header, package checksum, then signature-before-structure order, the parsed
Kernel descriptor with its nonce, and a single flipped payload byte breaking
verification. The container/depot/signature machinery itself is unchanged; the
placeholder backend (FNV-1a toy, key `verlag-1`) is the same one the container
tests already trust, and the kernel uses it verbatim until the real crypto
crates are released — the mechanics (order, floor, rollback) are proven on
real media; only the backend's strength awaits the crate swap, the format does
not change.
