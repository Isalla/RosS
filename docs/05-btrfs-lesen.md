# M2-7: Btrfs lesen — der Read-only-Betrachter `rossbtrfs`

Spec §8 will die Ross-Root auf Btrfs und §13 verlangt, dass der Linux-Nachbar
später lesbar wird. `rossbtrfs` legt dafür das Lesefundament: ein **reiner
Read-only-Reader** (24 Tests), der kein Schreiben kennt und nichts glaubt, was
er nicht geprüft hat. Geschrieben wird weiterhin Ross selbst — mit
`scripts/mkbtrfs.py`, einer bewusst unabhängigen Zweit-Implementierung des
Bildbaus in Python.

## Die Tore (bewusste Grenzen, keine Überraschungen)

Ein Mount scheitert benannt (`BtrfsError`), nie still, wenn das Bild außerhalb
dieser Linien liegt:

- **Profile:** nur SINGLE mit genau einem Stripe. RAID0/1/10/5/6/1C34, DUP und
  REMAPPED werden am Chunk abgewiesen (`Profil`); Multi-Gerät am Superblock
  (`MehrGeraete`).
- **Features:** `compat` muss null sein; `compat_ro`/`incompat` nur innerhalb
  der geprüften Maske (FreeSpace-Tree und -valid, Block-Group-Tree,
  Verity, Metadata-UUID). RAID56, ZONED, EXTENT_TREE_V2, SIMPLE_QUOTA und
  Genossinnen bleiben abgewiesen, bis ein Leser sie wirklich kann
  (`UnbekanntesBit`).
- **Prüfsumme:** nur CRC32C (`Checksummentyp`); Metadaten-Blöcke und
  Superblock werden vor jedem Feldwort verglichen, Datei-Daten gegen den
  Csum-Baum. Ein gekipptes Byte erreicht den Aufrufer nicht (`Pruefsumme`).
- **Extents:** nur unkomprimiert und unverschlüsselt (`Kodierung`); Lücken
  werden zu Nullen, Inline-Daten und REG-Extents mit korrekten
  Größenordnungen gelesen. Verschachtelte Subvolumes (INO_INDEX) sind M3.

## Vertrauen, Nadel für Nadel

- **Superblock** (`sb`): Prüfsumme zuerst (LE32 an [0..4), CRC32C über
  [32..4096) — die Rechenregel des Kernels), dann Magic, eigenes `bytenr`-Feld,
  csum-Typ, Zweierpotenz-Maße, Feature-Masken, num_devices.
- **Chunk-Karte** (`chunk`): Seed aus dem Sys-Array im Superblock, danach der
  Chunk-Baum als Maßstab; Übersneidungen sind ein Abbruch, logisch→physikalisch
  rechnet mit `checked`-Arithmetik und verlangt, dass ein Leseauftrag vollständig
  in einem Chunk liegt.
- **Baumleser** (`tree`): jeder Block gegen Prüfsumme, `bytenr`-Heimat,
  Eigentümer und FSID (nach Metadata-UUID-Zweig) genagelt; Eintragslisten
  multiplikativ begrenzt; ein hartes Lesebudget (`MAX_BAUMLESE`) plus
  Stapel-Obergrenze machen Verweiszyklen und erdichtete Massen unschädlich —
  Abbruch mit `BaumDefekt`, nie eine Endlosschleife.
- **Volumen** (`vol`): Pfadauflösung über DIR_INDEX + INODE_REF, Art und Größe
  kommen ausschließlich aus dem Inode-Modus (das dir_item-„Schmuckkind" wird
  ignoriert); Dopplungen im Verzeichnis sind Korruption, keine Reihenfolge.

## Das goldene Bild

`scripts/mkbtrfs.py` baut deterministisch ein 3-MiB-Bild: Superblock,
Chunk-/Root-/FS-/Csum-Baum (je Einzelblatt, nodesize 16 KiB), eine
Inline-Datei, ein REG-Extent (4 KiB) und ein tiefes Verzeichnis. Treten
Python-Bauer und Rust-Leser an denselben Bytes zusammen (sha256-fixiert als
`rossbtrfs/testfixtures/btrfs_gold.img`), ist das Format getroffen, nicht
selbstbehauptet. Der Kernel bettet denselben Stein per `include_bytes!` ein;
der Speicher-Selbsttest prüft Mount, Listing, beide Dateipfade samt
Datenprüfsumme und den Fehlerpfad beim Boot auf echtem UEFI — Banner
`gpt+slot-plan+read-only-root+zram+scratch+btrfs`.

## Nebenfund: die MKFat-Landmine

Der 3,3 MiB große Kernel mit eingebettetem Bild war der erste, der eine
FAT16-Kette über Eintrag 256 brauchte — und `scripts/mkfat.py` hatte seit M0
jede FAT-Kopie per Slicing-Zuweisung (16 KiB in ein 512-Byte-Slice) in ein
Bytearray geschrieben, das dabei still wuchs: Bild +31744 Bytes, FAT2 und
Clusterdaten verschoben. Kleine Kernel liefen zufällig, große brachte EDK2 mit
`Not Found` ab. Jetzt schreiben beide Kopien bündig, und eine
Größen-Assertion fängt jeden Rückfall. (Lehre: Slicing-Zuweisung streckt
mutable Bytearrays — Längen gehören ausgerufen, nicht vorausgesetzt.)

## Wo die Stücke sich treffen

- Die Read-only-Root mountet das Ross-Bild über
  `Btrfs::oeffnen(geraet, base_lba)` — Partitionsoffset inklusive, damit die
  §8-Rollen direkt passen. **Seit M2-11 auf echtem Medium bewiesen:** der
  Kernel mountet bei jedem Ross-Layout beide Slot-Partitionen (Firmware-
  BlockIO UND Ross' eigener NVMe-Ring), ein leerer Slot wird an der
  Prüfsumme abgewiesen, nicht durch Vertrauen übersehen. Die
  Dyn-Sicht `impl BlockDevice for &dyn BlockDevice` (rossblk) hält den
  Leser generisch frei, ohne die Plattenart zu kennen.
- Fremde Btrfs-Partitionen (M3, Quarantäne) nutzen denselben Reader; weil er
  nichts schreibt und jedes kaputte Struktur benannt abweist, ist er der
  sicherste Kandidaten für ungebetene Scheiben.
- `scripts/boot-qemu.sh` verlangt den vollen Selbsttest-String als Abnahme,
  läuft also auf `x86_64-unknown-uefi`, nicht nur auf dem Host. Seit M2-11
  gehört auch `Btrfs-Root (Slot A)` zum Verdict — das Bild baut
  `scripts/mkbtrfs.py`, `mkgpt --btrfs` bettet es in Root A ein.

## Tests

`cargo test -p rossbtrfs` — 24: CRC32C-Vektoren (incl. Kernel-Anker
`123456789` → `0xE3069283`), Superblock-Tore, Profil-/Stripe-/Überlappungs-
Tore der Chunk-Karte, Blattgrenzen und Schlüssel-Ordnung des Baumlesers,
Inode-/Extent-/DirItem-Grenzen gegen erdichtete Längen; dazu der
Goldbild-Suite (7): Mount+Superblock, Wurzel-Listing in Index-Reihenfolge,
Inline- und REG-Lesezeichen, Daten-Manipulation schlägt an der Prüfsumme,
kaputter Baumkopf scheitert früh, fehlende Pfade und zu kleine Puffer werden
benannt, Pfadnormierung (`//unter/../daten.bin`).
