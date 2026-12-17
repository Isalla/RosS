#!/usr/bin/env python3
"""Ross M0: baut ein FAT16-Superfloppy-ESP-Image (32 MiB) mit einer Datei.

Reine Stdlib - dosfstools/mtools sind nicht überall vorhanden, und Ross bringt
spaeter selbst einen FAT-Treiber mit (fs-Modul). Nutzung:
    mkfat.py <image.img> <quelldatei>            # -> /BOOTX64.EFI
    mkfat.py <image.img> <quelldatei> EFI/BOOT/BOOTX64.EFI
"""
import struct
import sys

SEC = 512
SEC_PER_CLUS = 8            # 4 KiB pro Cluster
RESERVED = 32
NUM_FATS = 2
ROOT_ENTRIES = 512
ROOT_SECS = ROOT_ENTRIES * 32 // SEC  # 32
TOTAL_SECS = 65536          # 32 MiB


def _fat_geometry():
    """FAT-Feldgroesse und Cluster-Zahl festlegen.

    WICHTIG (M0-Lehre): EDK2/OVMF waehlt FAT12/16/32 anhand der CLUSTER-
    ANZAHL, nicht nach dem Label im Bootsektor. Unter 4085 Clustern wird
    das Bild als FAT12 gelesen (12-Bit-Ketten) und jede Datei ueber einen
    Cluster bricht mit IO Error — deshalb bewusst 32 MiB.
    """
    fat_secs = 1
    while True:
        data_secs = TOTAL_SECS - RESERVED - NUM_FATS * fat_secs - ROOT_SECS
        clus = data_secs // SEC_PER_CLUS
        need = -(-(clus + 2) * 2 // SEC)      # 2 Byte/Eintrag, aufgerundet
        if need == fat_secs:
            return fat_secs, clus
        fat_secs = need


FAT_SECS, NUM_CLUS = _fat_geometry()
DATA_START = RESERVED + NUM_FATS * FAT_SECS + ROOT_SECS
DATA_SECS = TOTAL_SECS - DATA_START
assert 4085 <= NUM_CLUS < 65525, (
    f"Cluster-Anzahl {NUM_CLUS} liegt nicht in den FAT16-Grenzen — "
    "EDK2 wuerde das Bild als FAT12/32 lesen")


def date_time():
    # 2026-12-16 00:00:00 im FAT-Format
    return 0, ((2026 - 1980) << 9) | (12 << 5) | 16


def dir_entry(name83: bytes, attr: int, cluster: int, size: int) -> bytes:
    """Ein 32-Byte-Verzeichnisentry, Feld fuer Feld nach FAT-SPEC."""
    t, d = date_time()
    return b"".join([
        name83.ljust(11, b" "),
        bytes([attr, 0]),                     # 11: Attr, 12: Reserved
        b"\x00",                              # 13: CreationTimeTenth (1 Byte!)
        struct.pack("<H", t),                 # 14: CreationTime
        struct.pack("<H", d),                 # 16: CreationDate
        struct.pack("<H", d),                 # 18: LastAccessDate
        struct.pack("<H", 0),                 # 20: HighCluster (FAT16: 0)
        struct.pack("<H", t),                 # 22: LastWriteTime
        struct.pack("<H", d),                 # 24: LastWriteDate
        struct.pack("<H", cluster & 0xFFFF),  # 26: Cluster (low, FAT16)
        struct.pack("<I", size),              # 28: FileSize
    ])


def dir83(part: str) -> bytes:
    name, _, ext = part.partition(".")
    return (name[:8].upper().ljust(8) + ext[:3].upper().ljust(3)).encode()


def main():
    if len(sys.argv) < 3:
        sys.exit("usage: mkfat.py <image> <src> [pfad/im/image]")
    img, src = sys.argv[1], sys.argv[2]
    inner = sys.argv[3] if len(sys.argv) > 3 else "BOOTX64.EFI"
    data = open(src, "rb").read()

    file_clusts = (len(data) + SEC_PER_CLUS * SEC - 1) // (SEC_PER_CLUS * SEC)
    efi_c, boot_c, file_c = 2, 3, 4  # Cluster (FAT-Zaehlung ab 2)
    if file_c + file_clusts - 1 > NUM_CLUS + 1:
        sys.exit("Image zu klein")

    # Optionale second-Datei im Root (z. B. startup.nsh fuer Shell-Probes)
    startup_data = None
    if len(sys.argv) > 4 and sys.argv[4] == "--startup":
        if len(sys.argv) < 6:
            sys.exit("usage: --startup braucht einen Dateipfad als sechsten Punkt")
        startup_data = open(sys.argv[5], "rb").read()
    startup_c = file_c + file_clusts
    startup_clusts = (
        (len(startup_data) + SEC_PER_CLUS * SEC - 1) // (SEC_PER_CLUS * SEC)
        if startup_data else 0
    )
    if startup_data and startup_c + startup_clusts - 1 > NUM_CLUS + 1:
        sys.exit("Image zu klein (startup)")

    fat = bytearray(FAT_SECS * SEC)

    def fat_set(i, val):
        struct.pack_into("<H", fat, i * 2, val)

    fat_set(0, 0xFFF8)       # Media (FAT16)
    fat_set(1, 0xFFFF)
    fat_set(efi_c, 0xFFFF)
    fat_set(boot_c, 0xFFFF)
    for k in range(file_clusts):
        c = file_c + k
        fat_set(c, 0xFFFF if k == file_clusts - 1 else c + 1)
    if startup_data:
        for k in range(startup_clusts):
            c = startup_c + k
            fat_set(c, 0xFFFF if k == startup_clusts - 1 else c + 1)

    root = bytearray(ROOT_SECS * SEC)
    entries = [
        dir_entry(dir83("ROSS_ESP"), 0x08, 0, 0),  # Volumenlabel
        dir_entry(dir83("EFI"), 0x10, efi_c, 0),
    ]
    if startup_data:
        entries.append(
            dir_entry(dir83("STARTUP.NSH"), 0x20, startup_c, len(startup_data))
        )
    for i, e in enumerate(entries):
        root[i * 32:(i + 1) * 32] = e

    efi_dir = bytearray(SEC_PER_CLUS * SEC)
    for i, e in enumerate([
        dir_entry(b".          ", 0x10, efi_c, 0),
        dir_entry(b"..         ", 0x10, 0, 0),
        dir_entry(dir83("BOOT"), 0x10, boot_c, 0),
    ]):
        efi_dir[i * 32:(i + 1) * 32] = e

    boot_dir = bytearray(SEC_PER_CLUS * SEC)
    for i, e in enumerate([
        dir_entry(b".          ", 0x10, boot_c, 0),
        dir_entry(b"..         ", 0x10, efi_c, 0),
        dir_entry(dir83(inner.split("/")[-1]), 0x20, file_c, len(data)),
    ]):
        boot_dir[i * 32:(i + 1) * 32] = e

    bs = bytearray(SEC)
    bs[0:3] = b"\xEB\x3C\x90"
    bs[3:11] = b"MSDOS5.0"
    struct.pack_into("<H", bs, 0x0B, SEC)
    bs[0x0D] = SEC_PER_CLUS
    struct.pack_into("<H", bs, 0x0E, RESERVED)
    bs[0x10] = NUM_FATS
    struct.pack_into("<H", bs, 0x11, ROOT_ENTRIES)
    if TOTAL_SECS <= 0xFFFF:
        struct.pack_into("<H", bs, 0x13, TOTAL_SECS)
    else:
        struct.pack_into("<H", bs, 0x13, 0)           # 16-Bit-Feld zu klein
        struct.pack_into("<I", bs, 0x20, TOTAL_SECS)  # HugeSectors (32 Bit)
    bs[0x15] = 0xF8
    struct.pack_into("<H", bs, 0x16, FAT_SECS)
    struct.pack_into("<H", bs, 0x18, 63)
    struct.pack_into("<H", bs, 0x1A, 255)
    struct.pack_into("<I", bs, 0x1C, 0)
    bs[0x24] = 0x80
    bs[0x26] = 0x29
    struct.pack_into("<I", bs, 0x27, 0x52055000)
    bs[0x2B:0x36] = b"ROSS_ESP   "   # VolumeLabel (BPB: 43..54)
    bs[0x36:0x3E] = b"FAT16   "      # FilSysID  (BPB: 54..62)
    struct.pack_into("<H", bs, 0x1FE, 0xAA55)

    img_bytes = bytearray(TOTAL_SECS * SEC)
    img_bytes[0:SEC] = bs
    # Beide FAT-Kopien vollstaendig und bündig ablegen. Achtung (M2-7-Lehre):
    # img_bytes[(RESERVED+i)*SEC:(RESERVED+i+1)*SEC] = fat haette als
    # Slicing-Zuweisung die Laenge des Bytearrays gestreckt (16 KiB FAT in
    # 512-Byte-Slice!) und das ganze Bild verschoben — kleine Kernel (<480 KiB,
    # Kette unter Eintrag 256) liefen trotzdem, grosse brachen mit "Not Found".
    for i in range(NUM_FATS):
        a = (RESERVED + i * FAT_SECS) * SEC
        img_bytes[a:a + FAT_SECS * SEC] = fat
    r0 = (RESERVED + NUM_FATS * FAT_SECS) * SEC
    img_bytes[r0:r0 + len(root)] = root

    def clus_off(c):
        return (DATA_START + (c - 2) * SEC_PER_CLUS) * SEC

    img_bytes[clus_off(efi_c):clus_off(efi_c) + len(efi_dir)] = efi_dir
    img_bytes[clus_off(boot_c):clus_off(boot_c) + len(boot_dir)] = boot_dir
    for k in range(file_clusts):
        chunk = data[k * SEC_PER_CLUS * SEC:(k + 1) * SEC_PER_CLUS * SEC]
        img_bytes[clus_off(file_c + k):clus_off(file_c + k) + len(chunk)] = chunk
    if startup_data:
        for k in range(startup_clusts):
            chunk = startup_data[k * SEC_PER_CLUS * SEC:(k + 1) * SEC_PER_CLUS * SEC]
            img_bytes[clus_off(startup_c + k):clus_off(startup_c + k) + len(chunk)] = chunk

    assert len(img_bytes) == TOTAL_SECS * SEC, "Bild groesse verraten — Slice-Murks"
    with open(img, "wb") as f:
        f.write(img_bytes)
    print(f"OK: {img} ({TOTAL_SECS * SEC} B, FAT16, {inner} {len(data)} B, "
          f"{file_clusts} Cluster)")


if __name__ == "__main__":
    main()
