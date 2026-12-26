# Ross — Vision & Architecture (draft v16)

*[Deutsch](00-zielbild-de.md)*

**Name:** RosS = **R**ust **o**pen **s**ource **S**ystem.

Goal: a **GPL open-source**, stable, secure, modular OS written in Rust that feels
like a normal operating system after boot, yet consists of interchangeable
modules — **optimized for gaming more than Linux, and not only years down the
road**. Companies run it as a secure work OS (base modules only); privately you
add the gaming/AI/guest/cloud modules.

Ross does **not** reimplement Windows/Linux/macOS and does **not** rebuild a
browser/LLM core. Those things run as modules (guest/AI) or are merely booted
(bootloader).

Design principles:
- **GPL open source** (from day one; the community can build modules).
- **64-bit only (x64+)** — no 32-bit kernel, no 32-bit ABI; 32-bit only inside
  a guest (§18).
- **Multithreading-capable kernel** (SMP, preemption) — a core capability, not a module.
- **Multihead-capable** (multiple monitors, first-class in the compositor).
- **Resource-frugal** (small baseline footprint; modules cost nothing unless active).
- **Storage-friendly (SSD/NVMe)** — read-only system image, zRAM + scratch
  partition, TRIM (§7).
- **Appliance updates** — A/B, signed, install-on-reboot (§8).
- **Chain of trust** — Secure Boot → kernel → modules, ed25519 (§15);
  file extension ≠ trust (§17).
- **Privilege separation** — hidden system accounts + Admin/User roles (§6).
- **Self-preserving** — system-critical parts protected; rescue system (§9).
- **Easy to use** — sane defaults, one place for config, guided first setup.
- **Headless-capable** — console and desktop layers separated; servers without GUI (§18).

## 1. Architecture layers

0. **Bootloader** (its own, small program) — picks OS/slot, boots Ross or the
   **rescue system** (§9) or hands off to Windows/Linux/macOS (§2); verifies
   signatures (§15).
1. **Kernel** (small, stable, immutable, **UEFI-only, x86_64 long mode only**) —
   scheduler (**multithreading/SMP**, preemption), memory, IPC,
   **identities/isolation** (§6). No 32-bit mode in the kernel.
2. **Module mechanism** — signature, ABI compatibility, lifecycle, transactions,
   rollback, protection classes. The core of Ross' identity.
3. **System services (ports)**:
   - `display.compositor` + window manager (**multihead**)
   - `audio.mixer` + drivers (→ volume control)
   - `network` (→ browser, updates, rescue packages, cloud)
   - `fs` (**Btrfs**: CoW + snapshots, §7–§8) (→ file explorer, cloud mounts)
   - `ai.inference` (local llama.cpp OR cloud/strata)
   - `gpu.compute` (Vulkan — AI *and* gaming)
4. **Shell** — start button, taskbar, window decorations, right-click, notifications.
5. **Apps (modules)** — file explorer, browser, settings, module/app management,
   package manager. Protected per §5, identity per §6.

## 2. Bootloader (V1 text-based, V2 optionally graphical) — SETTLED

A text list, arrow keys up/down, Enter boots; V1 deliberately "nothing fancy".
Fixed, **protected** entries (never deletable): **Ross** + **Ross Rescue** (§9) +
detected foreign OSes.

**Decided:** the Ross kernel is **UEFI-only and 64-bit only** (x86_64 long mode —
UEFI hands off directly in 64-bit mode, no 32/16-bit trampoline in the kernel).
The bootloader runs **UEFI + CSM** so that BIOS-only (Win95) *and* UEFI (Win11)
targets are reachable — all 16/32-bit work (CSM chainload) lives **exclusively
in the bootloader before the kernel**, never in the kernel. It selects the
**active A/B slot** (§8) and verifies signatures (§15).

| Target OS | Path | V1 |
|---|---|---|
| Linux | LinuxBootProto / Multiboot (kernel+initrd) | ✅ easy |
| Windows 95–XP | BIOS chainload (real mode, INT13h) — via CSM | ✅ |
| Windows Vista–11 | UEFI chainload (`bootmgfw.efi`) | ✅ |
| macOS | EFI hand-off only (e.g. to OpenCore) | ⚠ best-effort |

## 3. Module format — `.rpp` = Ross Program Package

Compressed, signed container package (`.rpp`, zstd) containing `manifest.toml` +
files + an **ed25519 signature** + **BLAKE3 hash**. Runs as a userspace server
and speaks only over ports. (**`.rpp` is the install package, not the
executable — that one is `.rex`, §17.**)

```toml
[id]
name = "ai.local"
version = "1.0.0"
abi = "ross/1"              # compatibility is checked BEFORE activation
min_version = 3             # anti-rollback counter (§15)

[iface]
provides = ["ai.inference"]
requires = ["gpu.compute"]  # omit => CPU-only operation

[role]
class  = "optional"         # core | system | standard | optional (§5)
scope  = "user"             # "system" (admin only) | "user" (inside the user's folder) (§5)
identity = "self"           # "self" (per-app) | "system:<name>" (§6)

[grant]                    # shown to the user for approval
capabilities = ["ram.large", "modeldir"]
```

Lifecycle: install → grant → activate (no reboot) → use → update/rollback →
uninstall (only if not `protected`, §5).

## 4. Module types (examples, not things Ross must rebuild)

- **Gaming** — Vulkan + optimizations (low latency, CPU pinning, throttling
  control) + launcher written in Rust.
- **Full-screen guest** — Ross as a slim type-1 hypervisor; real Windows/Linux
  as a guest VM with GPU passthrough, full-screen. Hotkey → back.
  (**V1 gaming path**, §13).
- **AI** — model management like software management (signed catalogs, GGUF),
  backend local (llama.cpp) or cloud (strata).
- **Cloud** — mounts **Nextcloud** (local), Google Drive, OneDrive, iCloud …
  via WebDAV/API; appears in the **file explorer as a drive**. (§16)

## 5. Protection classes, install scope & uninstall safety

- **`core`** — kernel + module mechanism. Never uninstallable, replaced only
  via system update.
- **`system` (protected)** — `display.compositor`, `session`/shell, `fs`,
  `audio`, `network`, **`rescue`**. Uninstall is **refused**; replacement only
  **atomically** (never zero). Runs under hidden **system accounts** (§6).
- **`standard`** — preinstalled, uninstallable (e.g. the browser).
- **`optional`** — installed later (gaming, AI, guest, cloud).
- **`system`-class modules always run as protected system accounts**, independent of scope.

**Install scope (per user vs. system-wide):**
- **Admins** install `scope = system` **system-wide** (all users, `system` account).
- **Users** install `scope = user` into **their own user folder** (e.g. Discord,
  TeamSpeak, games) **without admin** — running as a per-app account of that session.
- **No Windows registry** → settings live as files in the user folder;
  "registry bloat" is structurally impossible.
- **Deleting a user →** their apps + settings + documents are gone; **the main
  system stays clean**, and boot loads only `system`/`standard` modules → **faster boot**.

**Uninstall rule:** if removing a `system` component/session would break it →
**hard refusal**; only `standard`/`user` apps → allowed. **Never brick:** an
update is a transaction with a **saved state** (= A/B slot, §8); emergency →
**rescue system** (§9).

**Sharing user apps ("one game, many players, one data hog"):**
- The owner of a `scope=user` app may share it with **specific** (or all) local
  users — like family sharing, but at the OS level.
- **Binaries exist once** (in the owner's folder, read-only for grantees via
  ACL **per app folder** — never for the whole home). Users of the app
  **copy nothing**; the big part (games!) is what gets saved.
- **Saves and settings stay strictly per user:** the app gets write access
  only to the profile folder of the **currently running** user — same game
  code, separate save games, no mixing.
- **Identity and rights stay with the runner:** sharing grants none of the
  owner's rights. Whoever launches does so as their **own** identity (§6)
  with their **own** first-run consent (§17) and their **own** quota
  (RAM/CPU) — the owner only provides the files.
- **Trust does not change:** signature + hash (§15/§17) remain decisive — the
  anchor is the **publisher** (developer signature), not the sharer. A shared
  game cannot be tampered with or re-signed by the owner without the check
  rejecting it.
- **Owner exit:** if A deletes themselves or uninstalls the app, users are
  **warned in advance** and may create **their own copy** (or an admin lifts
  it to `system` scope); their save games survive in every case.

## 6. Identities — system accounts & users (privilege separation)

Like Windows (`SYSTEM`) and Linux (own UID per daemon).

**A) Hidden system/service accounts** — no login, no usable password, invisible
in lists: every `core`/`system` daemon runs under its own single account
(`ross-audio`, `ross-net`, `ross-fs`, `ross-compositor` …). Users (even an
"admin" by clicking through) have **no access** to their space/memory.

**B) User accounts (humans)** — created during **first setup** (§10):
- **Administrator** — system-wide modules/drivers/profiles, creates users, grants rights.
- **User** — only their own stuff + `scope=user` installs in their own folder;
  **system-wide** actions trigger an **admin approval**.
- `scope=user` apps run as a **per-app account** within the session (Android-style).

## 7. Memory conservation / SSD-NVMe care (from day one)

- **zRAM first** (compressed RAM swap) → saves SSD writes.
- **zRAM alone is not enough** with AAA games + AI + guest → overflow into the
  **dedicated swap/scratch partition**.
- **The swap partition = the single "indirect trash bin":** takes swap pages
  when zRAM is full and **LRU-evicted temp files**. **Encrypted** and
  **wiped at every boot**.
- **Read-only system image** (§8), **Btrfs CoW + write batching**, **TRIM** enabled.
- Persistent exceptions for cases needing `fsync` (download resume, DB temp).

## 8. System image & updates (appliance-like, A/B, signed)

A model like PlayStation/Xbox/SteamOS/ChromeOS: **immutable read-only root**;
day-to-day never overwrites live.

- **A/B (dual slot):** slot A (running), B (staged). An update fills the
  **inactive** slot → verified → the bootloader (§2) starts the new one on
  reboot. Broken update → **automatic fallback to the good slot = built-in
  saved state**.
- **Action = reboot:** updates **download in the background**, install only on
  the **next reboot** → no disruption while running. Download **manual or
  automatic** (toggle).
- **Trust = signature + hash + anti-rollback (§15):** ed25519 + BLAKE3 +
  `min_version`. **A hash alone protects nothing** — the signature is the anchor.
- **File system = Btrfs (GPL-2.0):** license-compatible with GPL Ross, less
  porting work; brings CoW + **snapshots** (saved state) + checksums +
  subvolumes + compression + TRIM.

## 9. Rescue system (recovery tool, protected boot entry)

A small, self-contained Ross mini build as a **signed read-only image**
(`rossrecovery.img`) — Ross uses its own format (no VHD). Saved state =
*condition* (A/B slot/snapshot); rescue = *tool*. It can: mount the main system
(ro by default), **roll back slot/boot set**, **disable a broken
module/driver**, run a **system diagnosis** from lifecycle logs, **fetch
packages** (signed) over the network, check the file system. **Security:**
rescue = physical access → main system **encrypted (FDE)**; rescue opens only
with the user key (enterprise: FDE on).

## 10. First setup, login, targets & "a normal OS"

**First setup (guided):** disk/partition (+ FDE optional/on) → **at least 1
admin** (name+password+role) → more users/roles → timezone/country → **target
selectable: desktop (default) or server/headless (§18)**. No mandatory online
account. Then **login** (graphical or console, per target).

**Desktop from the first boot:** shell + file explorer + browser baseline +
settings (OS + components) + module/app management + package manager +
audio/network/display. Right-click "Uninstall": `standard`/`optional`
immediately (system-wide only with admin approval); `system`/`core` refused
with a readable reason.

## 11. Multihead · multithreading · frugality

- **Multihead:** N outputs independent (per-resolution/HiDPI/Hz, hotplug →
  windows migrate), modes extend (default)/duplicate/"screen per guest";
  GPU-accelerated.
- **Multithreading (kernel):** SMP + preemption; policy "game thread pinned,
  everything else in the background" → frugal in idle, focused under load.
- **Frugal:** small kernel; **modules cost nothing when not active**; native
  Rust apps + **one shared GUI toolkit (Ross-native, §12 revised 2026-12-26)**; separate address spaces.

## 12. GUI toolkit & browser — SETTLED

- **GUI — revised 2026-12-26: built in-house, not egui.** egui was the starting
  recommendation (MIT/Apache, on `wgpu`, GPL-compatible); what is actually built
  and now fixed is the **Ross-native path**: RossFont + `rossdisplay::stapel` +
  `rossgui` widgets fill the a11y tree — **no third-party crate, no std
  requirement**, license purity and determinism over convenience. egui remains an
  option only for user apps that themselves choose std, never a core gateway.
- **Browser:** **(c) mini browser** as the base (settings/help/light pages) +
  **(b) guest web** (real Chrome/Firefox in the full-screen guest) for actual
  browsing. (a) WebKit port later, if ever.

## 13. Roadmap milestones (with V1/V2 gaming)

- **M0 — bootloader + kernel-min**: bootloader (UEFI+CSM, A/B slot, §2/§8) with
  OS detection + chainloading Linux/Windows + rescue entry; **UEFI kernel**
  boots, interrupts, task, framebuffer. → runnable as a **headless/console
  target** from here (§18); desktop only from M3.
- **M1 — module mechanism + identities**: manifest/.rpp, signature, lifecycle,
  IPC/ports, quarantine, rollback, protection classes + §5 scope + §6 accounts;
  **A/B slots + saved state**.
- **M2 — base ports + memory conservation**: **Btrfs** + read-only root + zRAM +
  **scratch partition** + `audio` (**mixer with a low-latency path** — the foundation
  of all media and game audio) + `network`; **signed A/B updates** (§8); GUI
  toolkit (Ross-native, with **a11y tree + translatable texts** from day 1, §21).
- **M3 — shell + apps + first setup + rescue**: desktop, start menu, file
  explorer, settings, module manager, package manager; **installer
  (users/roles)** + login; **rescue mini build**; **media acceptance**: music
  player (files + streams) and video (GOP + synced `audio`) work → the machine
  runs as a media PC. ← enterprise-usable state
- **M4 — AI module (CPU-only)**: `ai.inference` with llama.cpp, model store +
  selection. From here possible: **screen reader/voice control** (§21) based on
  local AI.
- **M5 — `gpu.compute` + multihead**: Vulkan; enables AI offload AND (later)
  native gaming.
- **M6 — full-screen guest** (V1 gaming path): hypervisor + GPU passthrough;
  Windows/Linux guests; **cloud module** (explorer mounts); guest audio through
  virtio-sound into the `audio` port — **YouTube & co. play in the browser
  guest** (no own engine).
- **M7 — gaming module + launcher**: optimizations + Rust launcher on M5/M6;
  **games with sound are a hard acceptance criterion** (`audio` docking, §22).
- **V2 — native gaming in Ross**: own game runtime (Vulkan +
  compatibility/launcher layer) so games run directly in Ross without a guest.

**Milestone gate (rule):** after each reached milestone — and before the next
one starts — run an in-depth **security and bug check**: audit of the
milestone's code delta (unsafe paths, integer/index overflows, error paths,
resources), dependency review and script audit. Findings are fixed; the log
lives outside the public repo while fixes and summarized lessons flow back
into spec/docs.

## 14. Decisions

**Settled:** bootloader UEFI+CSM · kernel UEFI-only + **64-bit only (x64+): no
32-bit kernel/ABI, 32-bit only in guests; target x86_64 now, aarch64 later
(also 64-bit)** · macOS only handed off · multihead "simplest path" ·
resource-frugal · protection classes + system accounts · Admin/User roles ·
**install scope user vs. system** · **Ross = GPL open source** · first setup
with user creation · **rescue = own signed Ross image** · **FDE on
(enterprise)** · **zRAM-first + encrypted swap/scratch partition** ·
**read-only system image (A/B)** · **`.rpp` module packages** · **Secure Boot +
ed25519 + BLAKE3 + anti-rollback + offline key (§15)** · **GUI = built in-house (RossFont/widgets; revised 2026-12-26, → docs/38)** ·
**browser = mini + guest web** · **file system Btrfs** · **executables with
extension `.rex`, extension ≠ trust anchor (§17)** · **cloud modules (§16)** ·
**gaming V1=guest / V2=native** · **target hardware AMD now, Intel later;
consoles only for devices unlocked by their owner (hobby project, no lock
bypass by Ross)** · **session targets desktop/headless separated + CLI parity
(§18)** · accessibility + language neutrality from day one (§21): a11y tree and
translation keys are mandatory in the toolkit, voice control as a module from
M4; **four equivalent input methods: keyboard+mouse / voice / screen reader /
controller** · **docking via the ports API: programs/games use `ai.inference`
without configuration (OpenAI-compatible endpoint + broker socket), RustEngine
docks as a `re-agent` provider (§22)** ·
**ecosystem rule: docking to individual functions is the principle; only the
broker grants rights per capability — docking ≠ escalation; AI default =
`system` (§22.1/§22.2)** ·
**user apps shareable: binaries once, read-only ACL per app folder; save
state/identity/quota always with the running user; trust stays with the
publisher signature (§5)**.

**No open architecture decisions left** — the rest is detail/polish. Open
*implementation* points for M0: the concrete crate set (see toolchain plan).

## 15. Chain of trust — "the most secure method"

1. **UEFI Secure Boot**: firmware verifies via signature that the Ross
   bootloader is genuine (key in the firmware `db`).
2. **Bootloader → kernel**: the bootloader verifies the kernel via **ed25519**
   against a public key.
3. **Kernel → modules/updates**: every `.rpp`/update needs an **ed25519
   signature** + **BLAKE3 integrity**. Forged ⇒ discarded (a hash alone is not
   enough).
4. **Anti-rollback**: the `min_version` counter blocks downgrades to old,
   vulnerable builds.
5. **Offline keys**: the private signing key stays offline (HSM/cold storage);
   devices only know the public key; key rotation + revocation list.
6. **A/B + TPM (optional)**: a verified update can never hit the running slot;
   the FDE key can be sealed to the measured boot chain (TPM PCR), passphrase
   fallback for rescue.

Pattern like Android Verified Boot / ChromeOS / Fuchsia. Algorithms:
**ed25519** + **BLAKE3**.

## 16. Cloud storage as explorer mounts

- The **cloud module** mounts **Nextcloud** (local), Google Drive, OneDrive,
  iCloud … via WebDAV / provider API; it shows up in the **explorer as its own
  drive**.
- Credentials entered **once** → **encrypted in the user profile**; TLS.
- Usable for **backups / snapshots / private documents**; optional offline
  cache in the scratch zone (wiped at boot).
- **Local Nextcloud** = data sovereignty (enterprise profile); cloud providers
  optional.

## 17. Executables & file types — `.rex` (Ross executable)

**Problem:** on Linux, **permission bit + exec format** decide whether something
is executable, not the name → not recognizable in the shell. Ross makes file
types visible.

- **`.rex`** = Ross-native, launchable file (**ELF64** + signature). Ross has
  **no 32-bit loader** — `.rex` is always 64-bit. Double-click/invocation
  starts it. `.rpp` remains the **install package** (≠ executable).
- **Security first — extension ≠ execution grant:** launchable is only what
  passes **signature + hash (§15)** **and**, on **first run**, shows publisher
  + required capabilities. The extension is pure **display/association**,
  never a trust anchor (otherwise the `picture.pdf.rex` trick à la Windows).
- The **explorer** badges launchable files with type + publisher → no guessing.
- **Shell:** installed apps run by **name** (via app path, like Linux
  commands, no `./` required); files in the current folder only via **`./path`**
  → protects against accidental execution while staying visible through `.rex`.
- **Scripts** are also type-marked; execution happens via a signed engine/module.
- **`scope=user` apps** in the user folder are `.rex` too → cleanly removed
  when the user is deleted (§5).

## 18. Session targets — desktop vs. headless (separate layers)

Separate the terms ("shell" is ambiguous):
- **Command shell / console** — text login + commands; exists **always**
  (even headless).
- **Desktop shell** — graphical wrapper (start button, taskbar, windows);
  only in the desktop target.

Both are **modules** (§5) → the layers separate cleanly. Ross has two **targets**:
- **Desktop (default):** boot → login → `display.compositor` + desktop shell + apps.
- **Server/headless:** console + remote admin over `network` only; **no**
  compositor, no GPU stack → smaller footprint **and** smaller attack surface.
- **Switchable** during first setup/installer/rescue and in settings; multiple
  consoles (VT1..n) + optionally one desktop slot, like Linux.

**Managing headless:** remote shell/admin service (SSH-like) over `network`;
every action the GUI can do has a **CLI counterpart** (**config parity**) —
nothing is reachable only graphically; updates via CLI.

**FDE wrinkle for servers (honest):** an encrypted main system does not boot
alone → key **sealed to TPM** or **network unlock at boot** (à la Linux
`dropbear` in initramfs). Configurable in the server target.

**Roadmap fit:** M0–M2 are console/headless anyway; desktop only at M3 →
headless comes "for free" as long as the compositor is absent.

## 19. Desktop · icons · shortcuts · background

**Icons for `.rex` (§17):**
- **Without an icon:** Ross shows a **generated fallback icon** — the letter of
  the program name on a **colored area deterministically derived from the name**
  (same name → same color). Never an ugly default image, always uniquely recognizable.
- **With an icon (recommended):** the developer puts an icon into the `.rpp`.
  Ross accepts a **vector format (SVG)** plus **PNG in several sizes**
  (16/32/48/128/256) → clean at every DPI level and **multihead** with
  different scale factors. Declared in the manifest:
  ```toml
  [icon]
  vector = "icon.svg"                       # preferred
  raster = ["icons/16.png", "icons/48.png", "icons/256.png"]
  ```
- **Display rules in the explorer** (§18 desktop): preview → `.svg`, else the
  largest fitting raster size, else the generated fallback. The **first-run
  dialog** shows the same icon + publisher + required capabilities (§17) →
  recognition before execution.

**Placing shortcuts — as simple as possible:**
- **From the start menu** (right-click): "Place on desktop", "Pin to taskbar",
  "Pin to start menu".
- **Drag & drop** from explorer/start menu onto the desktop.
- **New folder** on the desktop via right-click.
- A shortcut is a small file **in the user folder** (no system entry) → when
  the **user is deleted**, it disappears with them (§5). Taskbar/start-menu
  pins also live in the user profile, never in the system.

**Background:** Ross can show (a) an **image** (PNG/JPG) or (b) a **local HTML
page** as a **live wallpaper**. The HTML variant is the "personal start page":
links to installed programs/games (as tiles) that start on click. This HTML
lives in the **user folder** and is rendered by a **sandboxed engine** (no web
access, no network rights, only local linking ports → otherwise the desktop
would be a browser attack vector). Ross ships a **default start page** that
automatically lists installed apps.

## 20. Integrated system assistant ("Ross knows the situation")

Exactly the pattern power users employ on Linux/OpenCode: you tell the AI what
you want, it **inspects the system** and **sets it up**. Ross builds this as an
**AI module (§4) + console/desktop service** — locally via **llama.cpp at
boot** or via a **cloud API (strata)**, backend switchable (§4; mind FDE/data
sovereignty: local → data stays in-house).

**The assistant never acts "blind" — it uses the existing Ross ports:**
- **Reading:** it can do **only** what its capabilities allow — e.g. `fs` in
  the user's area, module/package management, settings.
- **Window/program access = consent per window (default deny):** the AI
  **never** simply sees all windows. The **compositor** acts as a
  **window-access broker**; the AI asks for a **time-limited, revocable**
  permission — one click **Allow (today/always) / Deny**. Levels separate:
  (1) title/app, (2) screenshot, (3) text content, (4) control. **Active
  permission = badge on the window + log entry.** (This is our
  capability/first-run consent §5/§6/§17, just finer.)
- **Acting = approval + transaction:** every system change runs as a **signed
  Ross transaction** with a **preview** and **one confirmation**; it inherits
  the rights of the **logged-in user** (user → own area only; admin approval
  required for `system`/system-wide changes) and is **rollback-capable** (§8).
  No assistant right the user themselves would not have.
- **Managing local HTML:** the assistant edits the desktop start page as
  `.html` in the user folder (add a section, reorder tiles) — it may not "live
  patch" it, it writes via `fs`, then the sandboxed engine re-renders.

**Honest limits:**
- It is **not** a root backdoor: it has no rights beyond the user; everything
  it does is **logged** (lifecycle log) and undoable.
- **No model = no stupidity:** if no model is loaded, the assistant simply is
  not there — the desktop works fully without it (modules cost nothing, §11).
- **"Local = safe" is only half true:** local rules out the main vector (data
  leaving the box), but not reading sensitive windows, **acting** on injection
  from window content, or spying across users → hence default deny +
  confirmation + injection-is-data.
- **Cloud = extra warning:** with an external backend, the same consent dialog
  additionally shows **"leaves the device"**. **Offline/local first** as default.

## 21. Accessibility & language neutrality (from day one)

**Why decided now:** neither can realistically be retrofitted. If the toolkit
(M3) first grows hardcoded texts and mouse-dependent operation, translation and
screen-reader support become expensive afterwards. So both are **mandatory from
the first widget**.

**Four equivalent input methods (ground rule):**

1. **Keyboard + mouse** — full comfort for everyone without impairment.
2. **Voice control (headset)** — for people who cannot use their hands:
   dictation + control, making the entire desktop voice-operable.
3. **Screen reader (+ keyboard)** — for blind and visually impaired people;
   later combinable with a braille display.
4. **Controller (gamepad)** — equal-ranking in a gaming OS: **focus-based**
   navigation (stick/D-pad = move focus, A = activate, B = back, pressing
   left stick = overlay/quick access). This makes the whole system usable from
   the couch like a console — and it is simultaneously another path for people
   who can only reliably operate a controller.

The methods are **combinable** (blind + voice-operated is normal), but each one
alone is **complete**. The binding rule from this: **all four paths land on the
same actions** — the same buttons, the same menus, the same consents (§20).
There must be no control that exists only via mouse (otherwise paths 2/3/4
fail), and none that exists only via voice. One single action space, four
accesses.

**Controller honesty:** navigation works everywhere (hence the focus model is
mandatory); **typing** via controller is painful → for text entry there is an
**on-screen keyboard** (focus + controller) as the regular path-4 fallback. The
compositor treats the controller as a **normal input device** (focus events, no
special rights) — the gaming module (M7) only supplies mapping; the action
space stays the same.

### 21.1 Language neutrality (i18n)

- **No hard-coded text in code:** all UI strings are **keys**
  (`settings.gpu.title`), the texts live in **external catalogs per language**
  (e.g. `locale/de.toml`, `locale/en.toml` inside the `.rpp`, §3). Modules may
  ship their own translations — the community can translate per module (fits
  GPL).
- **German + English from V1**; further languages as community contributions.
- **Language choice per user**, not for the whole system (several users, one
  machine); fallback language when a key is missing.
- **Plural/number/date rules per language** (CLDR-like) and a text stack
  capable of **RTL and CJK shaping** — otherwise "other languages" are only
  European ones.
- **Ross terminology** (`.rex`, `.rpp`, slot, protection class) has canonically
  **English** technical terms; **keys stay English, only values are
  translated** (otherwise translations break at every rename).
- Keyboard: layout selection from M3; **IME** (CJK input) as a module later.

### 21.2 Accessibility (a11y)

- **The accessibility tree is mandatory in the GUI toolkit:** every widget
  reports role, name, state and focus to the `a11y` system service (the
  compositor collects it; this is exactly what egui already brings via
  **AccessKit**). → A screen reader can capture everything a sighted person sees.
- **Keyboard first:** every action reachable without a mouse (focus model, tab
  order, shortcuts). This is simultaneously the basis for voice control — and
  it helps the headless target (§18), because nothing works "only
  graphically" (CLI parity, §18).
- **Voice control via headset:** local speech-to-text (whisper.cpp-style via
  `ai.inference`, M4) with **dictation** and **commands** ("Open Firefox",
  "Click OK", "Close window"). The important rule: **voice triggers the same
  actions as a click** — with the same **consents** (§20) and transactions. No
  special rights, no special path around the security.
- **Screen reader + TTS voice** local (piper-style) as default, cloud optional;
  announcing focus changes, messages and — important — **consent dialogs**.
- **Visual:** UI scaling per monitor (multihead, §11), high contrast,
  colorblind-safe palettes, adjustable text sizes.
- **Gaming:** remapping, subtitles, reduced effects as requirements for the
  gaming module (§13/M7) — accessibility does not stop at full-screen.

**Honest limits:**
- **Consent dialogs must themselves be operable without a mouse**
  (voice/keyboard), otherwise the security dialogs from §20 would exclude
  exactly the users one wants to protect. This is a testing obligation, not a
  nice-to-have.
- **a11y is no add-on module:** the `a11y` service is class `system`
  (protected, §5) and always active — it is thin (tree + bridge to screen
  reader/voice) and costs practically nothing at rest (§11).
- **Voice control needs a suitable model:** offline is as good as the local
  STT model; bad model = bad control. Cloud STT would be possible, but it
  leaves the device (warning as in §20).

**Roadmap fit:** M2/M3 require the **a11y tree + string keys** in the toolkit;
**screen reader and voice control** arrive from **M4**, because they need the
local AI infrastructure (`ai.inference`) — before that they deliberately do not
exist.

## 22. Docking to the system — ports as an API for apps & games

**Principle:** the ports from §3 are not only the language *between* modules,
they are also the **official docking API for programs**. A game or engine
simply requests the port at startup — **no configuration, no model download,
no API key**: the service broker resolves `ai.inference`, checks the declared
capability (`requires = ["ai.inference"]`, §3) and hands out a time-limited
session. Same mechanism as the window consent (§20) — only that here the AI is
the *asker* and the broker is the *answerer*.

**One contract, two docking shapes** (so Linux and Ross code stay identical):

1. **Ross-native:** Unix socket at the broker. The kernel knows the
   **peer identity** of every call → quotas, logs and capability checks attach
   to the game itself.
2. **OpenAI-compatible endpoint** (loopback, optional TLS): so every existing
   stack works without knowing Ross. **This is exactly where RustEngine
   docks:** its `re-agent` already abstracts providers behind a trait
   (Ollama / llama.cpp / OpenAI-compatible) — on Ross this simply becomes one
   more provider, "system AI", with auto-discovery of the endpoint.

**What it means for game developers (the plus for Ross):**

- **No model copy per game** (models weigh gigabytes) — all games share
  **one** loaded model: saves RAM/VRAM, updates arrive **centrally** via the
  signed model catalog (§4), not via per-game patches.
- **Privacy applies automatically:** the user decides *once* local vs. cloud
  (§20), and every AI use of every game is **logged** and **quota'd** — a game
  cannot secretly feed a cloud API, because it never sees a key.
- **The same game runs on both systems:** engine code speaks OpenAI-
  compatible; on Linux the provider points at `llama-server`/Ollama, on Ross
  at the system broker. **No port-specific AI code.**

**Honest limits:**

- **First-run grant stays:** "plug & play" means *no configuration*, but
  **one** consent dialog on a game's first AI call (which game, which backend,
  local model vs. cloud) — silent afterwards, revocable (§20).
- **Capability instead of model name:** games ask for "small local LLM",
  "embeddings", "STT" — **not** "model XY v3". Otherwise every game breaks as
  soon as the user switches models. The broker resolves the request.
- **Quota & fairness:** per-identity budget (RAM, tokens/min, GPU share) so
  one game cannot hog the box — under load the kernel policy decides (§11:
  game thread has priority, inference shares).
- **Latency stages stay realistic:** in-game NPC dialogue needs local
  inference with priority; until M5 (`gpu.compute`) the endpoint runs CPU-only
  — good for dialogue/assistants, not for real-time streams.
- **Response = data, never command:** what the AI returns is content to the
  game, like texture bytes — injection is blocked on the AI rail too (§20).

**Roadmap fit:** M4 delivers the **multi-client endpoint** of `ai.inference`
(both docking shapes) including broker session + quota; M5 adds GPU sharing
and inference priority for real-time use.

### 22.1 Generalization — docking is THE system principle for the ecosystem

The AI case is only the example: **every port** (`audio`, `network`, scoped
`fs`, `gpu.compute`, `cloud`, later `input`) is a docking point for foreign
programs. A program does not reimplement what the system already does — it
docks, becoming **slimmer and faster to build**; a fix to a system function
then works immediately for **all** docked programs, and the user has **one**
place for settings & privacy.

**Docking ≠ permission — the rule that carries the ecosystem:**

- Every pulled-in function is an **own capability**: whoever docks
  `ai.inference` afterwards has no `fs` write right and no network. Rights
  are granted **exclusively by the broker per port** (API-side, §3/§5/§6) —
  never "the account" for everything.
- **No rights chain:** a docked program may not pass its rights to third
  parties and cannot escalate through other programs; every call is checked
  against its **own identity** (§6). A game using the system AI gets its
  *answer*, never its *rights*.
- **Visibility:** every active docking is visible in the consent/log system
  (§20) — docking always leaves a trace, never a back door.

### 22.2 "system" is the default, your own server is the exception

- As long as a program configures nothing else, its AI use is set to
  **`system`**: it uses **exactly the model the user set for the system** —
  the same model for all docked apps and games, loaded once, used by many.
  No extra fuss.
- A program may deliberately run its **own** backend (dedicated model, own
  llama-server in its own scope) — legitimate, but then it is **its** backend
  with **its** costs: its own RAM/VRAM deducted from its quota, its own
  grant, clearly separated from the system model in the log.
- The choice is a **user setting per program**, not the program's call: the
  user can force a program back to `system`.

### 22.3 The input methods from §21 are docking functions too

- **The system provides STT/TTS as a capability** (one whisper/piper-style
  model for everyone): a program can dictate and have things read aloud
  without shipping its own model — voice commands inside the program map to
  its **own action list** (the same one mouse/keyboard/controller use, §21).
  "Voice = click" also holds when docked.
- **Whoever publishes their a11y tree (AccessKit) harvests twice:** the
  system screen reader on Ross, and on Linux **Orca/AT-SPI** practically for
  free — the same one-time work, two systems. (Honest: "free" from the day
  the tree is live — custom renderers do not publish it on their own.)
- Reverse direction: programs that already do this right today (e.g.
  RustEngine with its capability registry as the action space) become
  **reference docking examples** for Ross modules later — engine and OS test
  the same rules, just from different seats.

### 22.4 AI access control — off by default, global first, then per program

**Principle (decision 2026-12-17):** nobody but the user decides what the AI
may do in the system — and they do so by **deliberately enabling it**, never
by negligence. **The AI feature ships disabled**; only those who switch it on
in system settings have it. A fully disabled AI has **no** access to the
system: no microphone, no files, no screen, no program launches — the
`ai.inference` service does not run at all, and every capability request from
any program is answered "denied", as if the AI did not exist.

**The controls in system settings (two levels):**

1. **Global — what may the AI do at all?** One switch per sphere, at
   minimum: chat/answers · image generation · launching programs · internet
   access · explorer/files · desktop control (read the a11y tree and run
   actions) · listening (STT) · speaking (TTS). Each sphere is governed
   **independently** — "chat yes, desktop control no" is a normal
   configuration, not special treatment.
2. **Per program — inherited permission with a ceiling.** A program inherits
   the global switches; on top of that the user narrows rights **per program**
   (e.g. globally the AI may read files, this game may not). Narrowing is
   always allowed, widening beyond global never — the global level is the
   ceiling, never a suggestion.

**Ties to existing rules:** this is the concrete form of §20 (consent
mandatory, revocable) and §22 ("docking ≠ privilege"): the first-run consent
dialog shows exactly these switches, revocation takes effect immediately, and
every AI use stays logged (§22). The "completely off" state is not a trick
but the shipping state — privacy by omission, not by promise.
