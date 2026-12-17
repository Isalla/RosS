# Ross — Block layer, GPT & partition plan (M2, part 3)

M2's storage carriers all sit on one thing: an honest block layer. `rossblk`
is that floor — device-independent, `no_std`, zero external crates, host- and
target-tested (docs/00-zielbild-de.md §8 A/B, §13 M2).

## BlockDevice (§13)

One trait: `block_size`, `block_count`, `read_blocks`, and `write_blocks`
**opt-in** — a device that borrows an immutable image (`ImageDisk`) cannot
write at all: the read-only system image (§8/§14) is enforced by the type
system, not by a runtime check that someone can forget.

## GPT parser: trust nothing unchecked

The parser rejects, never repairs:

- **protective MBR required** (55AA, 0xEE covering the disk) — Ross never
  boots a disk without it;
- **signature/revision/header_size**, reserved field zero, **header CRC** —
  checked before any header *field* is believed;
- **field consistency**: `my_lba == 1`, `alternate_lba == last LBA`, entry
  area before `first_usable`, backup area directly before `alternate`,
  `last_usable + 1 == backup start` — deviation is rejection, not guessing;
- **entry area CRC first, entries second** — the same
  signature-before-content order as `rossmod::update::stage`;
- **per entry**: type GUID zero with content → refuse; unique GUID missing or
  duplicated → refuse; reversed or outside usable range → refuse; any LBA
  overlap → refuse; name must be NUL-terminated UTF-16 with no garbage after
  the terminator and no lone surrogates.

No heap, no variable storage: `MAX_PARTITIONS` (32) caps everything in fixed
arrays. `build` validates the whole plan **before writing a single byte** — a
half-written image can never exist.

## Partition plan (§8/§13)

Three type GUIDs spell their role in ASCII: `ROSS-root-A`, `ROSS-root-B`,
`ROSS-scratch`. `plan::resolve` demands **exactly one of each** — a disk with
two roots has no rescue state, and a disk without scratch breaks §13. From
there `rosslib::Bootset` decides: `system_fuer` = active slot, `update_ziel`
= inactive slot (the very A/B rule the update machine already implements).

## Where the pieces meet

- The kernel's `disks::UefiDisk` (main.rs) is the first real device stack: it
  adapts the firmware's BlockIO protocol to `BlockDevice`, **read-only** —
  Ross will write through its own drivers later, not through firmware, and
  adapter errors map 1:1 to `BlockError::Io` (never a silent lie). At every
  boot `platten_suche` enumerates BlockIO handles and reports each disk:
  Ross layout (slot LBAs), foreign GPT, or no GPT — the QEMU probe must find
  the Ross test disk for `boot-qemu.sh` to pass.
- `rossblk` ships `examples/mkgpt.rs` (host): writes a raw Ross test disk
  (GPT + root A/B + scratch). The boot script uses it; a real installer (M3)
  will too.
- `rossmod::update` writes new kernels into `plan::update_ziel` once the
  NVMe driver (M2) provides a writable device.
- Writable device: since M2-12 the kernel's own NVMe driver writes
  (`NvmePlatte::write_blocks`, scratch-proven at boot); the firmware
  `UefiDisk` stays read-only by design. The signed A/B write-over-real-
  media flow itself is M2-13.
- The Btrfs root mount (M2-11) opens each slot's partition through the
  read-only `&dyn BlockDevice` view: the mount cannot write by construction.

## Fremde Partitionen erkennen (Stufe 1 des Windows-/Linux-Beistands)

`probe.rs` trennt zwei Hürden streng: `beschreibung` ordnet bekannte
Typ-GUIDs (ESP, MS basic data, MSR, WinRE, LDM, Linux fs-data/home/swap,
LVM, RAID, HFS+, APFS — verifiziert gegen UEFI-Spezifikation/Microsoft-Doku)
lesbare Namen zu — reine Tabelle, kein I/O. `fs_typ` liest **nur fixe
Superblock-Magics** (NTFS/exFAT/FAT am Bootsektor inkl. Boot-Signatur-Pflicht,
ext bei 1024 mit Prüfwort *und* tragfähigen Feldern, Swap bei 4084, Btrfs bei
65536) — keine einzige Länge aus fremdem Medieninhalt wird je vertraut, kein
Panic bei kaputten Geräten oder rückläufigen Bereichen. Wer Inhalte *liest*
(ext4/NTFS-Treiber, M3-Explorer), lebt später als read-only-Modul in
Quarantäne hinter §5/§22, nie im Kern. Der Kernel benennt bei jeder
Plattensuche die Partitionen fremder GPTs mit Typ + Inhalt (QEMU-Abnahme:
`MS basic data (Windows) — NTFS`, `Linux-Daten (ext/xfs/btrfs ...) —
ext2/3/4`); Ross-eigene Rollen laufen vor (`plan::rollen_name`).

## Tests

`cargo test -p rossblk` — 22 tests: CRC vectors, image roundtrip, CRC
corruption both areas, missing MBR, field contradictions, entry-size and
count caps, overlap/duplicate GUID/name rules, half-image ban, plan trio,
slot mapping, plan errors, mixed-endian GUID construction, foreign type-name
table, boot-sector magics (NTFS/exFAT/FAT need the 55AA signature), ext
sanity checks beyond the magic, empty/unknown/broken-device bounds. The
kernel's `storage_selftest()` runs the same logic on `x86_64-unknown-uefi` at
boot (banner line 4: `STORAGE OK/FAIL`), `platten_suche` must report the Ross
layout of the attached test disk **and** name every partition of the foreign
test disk (ESP/Windows/WinRE/Linux) — `scripts/boot-qemu.sh` fails without
either proof.
