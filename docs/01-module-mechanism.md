# Ross — Module mechanism (M1)

The kernel's reason for being: **everything the user touches is a signed
module**, and nothing runs before it passed the chain below. This page
documents the mechanism as implemented in the `rossmod` crate (host-buildable,
`no_std`, zero external crates). The spec sections behind it: §5 (classes,
scope, sharing), §6 (accounts), §15 (signature chain, lifecycle), §17 (first-run
consent), §22 (docking ≠ privilege escalation).

## Trust chain

```
publisher key (trust anchor)
   └─ signs ─ .rpp package ── manifest ── declared capabilities
                     │
              verify_signature()   ← before ANY activation
                     │
              lifecycle: Downloaded → Verified → (consent) → Enabled
                     │
              broker: docks only along the AllowList of the module's class
```

The publisher signature — never the file path — is the identity anchor (§5).
Crypto is a **trait seam** (`Digester`, `Signer`, `SignatureVerifier`): the
production backend (ed25519 + BLAKE3) plugs in once those crates are approved;
until then the mechanism is fully tested against a toy backend that exists
only inside `#[cfg(test)]`.

## `.rpp` container

| field | type | notes |
|---|---|---|
| magic | `RPP1` | format version |
| manifest_len | u32 LE | capped at 1 MiB |
| manifest | bytes | strict TOML subset (below) |
| n_files | u32 LE | capped at 10 000 |
| file entries | `path_len u16 · path · data_len u32 · data` | paths relative-only, no `..`/`.`, no `/`-prefixed, printable ASCII, **no duplicates** |
| sig_block_len | u32 LE | capped at 4 KiB |
| sig_block | `key_id_len u16 · key_id · sig` | signature covers everything before it |

Every length is checked against the buffer end with `checked_add`; trailing
bytes are rejected. Tampering with the manifest **or** any file byte breaks the
signature (both are covered by the digest region). `pack()` is fallible: it
refuses to write an image it could not itself read back (no silent u16/u32
truncation of oversized fields, no empty manifest/file list). Duplicate paths
are rejected because otherwise the unpack *order* would decide which version
of a file survives — a security decision must never depend on ordering.

## Manifest (strict subset)

`name` (reverse-dotted, lowercase), `version` (`x.y.z`, no leading zeros),
`class` (`core|system|standard|optional`), `abi` (must equal `ross/1`),
`capabilities` (optional, `[ "display", "audio" ]`). **Unknown keys are
rejected** — a field the kernel cannot interpret must never influence trust.

## Lifecycle

```
Downloaded ─CheckOk→ Verified ─ConsentGranted→ Enabled ⇄ Disabled
     │                    │                        │
  CheckFailed         CheckFailed              CheckFailed
     └───────────────────→ Quarantined ←───────────┘   (dead end: only a
                                                        fresh, checked install)
Enabled ─UpdateStaged→ (slot B filled) ─ActivateUpdate→ slot B active
```

- Consent is remembered across disable/enable (§17: once is once); refusing it
  keeps `Enable` impossible without a fresh check.
- `core`/`system` modules cannot be uninstalled (`rosslib::deinstallierbar`).
- A/B slot flips are the only update move; there is no state without an
  active slot (§8 rollback).

## Broker & IPC (§22)

Modules never know each other's addresses — only the broker hands out ports.

- `offer(service)` — anyone may offer; the name is claimed once, capped at
  64 bytes (junk names never enter the broker index).
- `dock(service, allow_list)` — existence is checked first, then the caller's
  class must hold the service's **capability** (`audio.mix` → capability
  `audio`). A denial is recorded in `last_denials` — never silent; this is
  exactly what the consent dialog shows, and exactly what `policy::broker_grant`
  promised (same `AllowList`, one rule). The log is capped (64 entries,
  oldest dropped) so a refusal loop cannot grow broker memory.
- `send/recv` — message copies (no shared-view bugs), hard caps: 64 queued
  messages per port, 64 KiB per message (backpressure instead of memory DoS).
- `unregister` sweeps the principal's ports and frees service names.

## Identity & folders (§5/§6)

`identity::Tree` is the only sanctioned path builder:

| path | contents |
|---|---|
| `<root>/shared/<module>` | binaries — stored **once**, read-only |
| `<root>/users/<user>` | personal home |
| `<root>/users/<user>/apps/<module>` | saves/settings — strictly per user |

Sharing hands out read access to the binaries folder **only**
(`policy::share_rules`: no rights transfer, own first-run consent per user,
saves per user). Usernames are `[a-z][a-z0-9_-]{0,31}` — they live in paths,
so `.` and `/` are illegal. Module names in path builders go through the same
manifest-name rule again (defense in depth): the path service itself refuses
`../evil` even if some future caller forgets to validate.

## What lands where

- `rossmod` (this crate): manifest, container, lifecycle, broker/IPC, policy,
  identity — pure logic, host-tested, no `unsafe`, no dependencies beyond
  `rosslib`.
- Kernel (M2+): runs the broker against real tasks (blocking, wakeups), wires
  the production crypto backend, enforces the folder ACLs on Btrfs.

## Tests

`cargo test -p rossmod` — 38 tests: signature tampering (manifest and file
bytes), path escapes (`..`, `.`, absolute, duplicate paths), header overflow
attacks (4 GiB length fields, u16 truncation, pack refusing its own caps),
truncation/trailing bytes, consent gates, quarantine dead-ends,
slot flips, core/system uninstall refusal, broker denial logging and its cap,
queue/message/service-name caps, service-name cleanup, and the grant↔dock
consistency test.
