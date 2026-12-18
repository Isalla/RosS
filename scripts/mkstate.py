#!/usr/bin/env python3
"""Schreibt einen Boot-Zustands-Record (M2-13) in ein Plattenbild.

Zweit-Implementierung zu `rossblk::zustand`: 48 Byte nach dokumentiertem
Layout (OZT1 | Fassung | aktiv | gut | versuche | boden u64 | anhaenge u64 |
generation u64 | crc32 | nullen). Damit kann der Abnahmelauf Fehlerlagen
erzeugen, die kein Boot selbst hervorbringt — etwa einen anhaengenden
Versuch auf ein zerstoertes Slot-Bild.

Nutzung: python3 scripts/mkstate.py BILD --lba N [--aktiv A|B] [--gut A|B]
           [--versuche V] [--boden N] [--anhaenge N] [--generation G]
"""

import struct
import sys
import zlib

ARGE = sys.argv[1:]


def flag(name, standard):
    if name in ARGE:
        return ARGE[ARGE.index(name) + 1]
    return standard


if not ARGE or ARGE[0].startswith("--"):
    print("nutzung: mkstate.py BILD --lba N [--zeigen | ...]", file=sys.stderr)
    sys.exit(2)
BILD = ARGE[0]
LBA = int(flag("--lba", "0"))

if "--zeigen" in ARGE:
    # Ruecklesung eines vorhandenen Satzes — dieselbe Zweit-Implementierung
    # wie beim Schreiben, damit der Abnahmelauf einen Boot-Befund (etwa den
    # Rollback des Rescue) am Bild nachpruefen kann, nicht nur behauptet.
    with open(BILD, "rb") as fh:
        fh.seek(LBA * 512)
        satz = fh.read(48)
    if len(satz) < 48 or satz[0:4] != b"OZT1":
        print(f"kein Boot-Zustand @LBA {LBA} in {BILD}", file=sys.stderr)
        sys.exit(1)
    crc = struct.unpack_from("<I", satz, 32)[0]
    if zlib.crc32(bytes(satz[:32])) != crc:
        print(f"Boot-Zustand @LBA {LBA} — CRC FEHLERHAFT", file=sys.stderr)
        sys.exit(1)
    aktiv, gut, versuche = satz[5], satz[6], satz[7]
    boden, anhaenge, generation = struct.unpack_from("<QQQ", satz, 8)
    print(
        f"Boot-Zustand @LBA {LBA}: aktiv={'AB'[aktiv]} gut={'AB'[gut]} "
        f"versuche={versuche} boden={boden} anhaenge={anhaenge} "
        f"gen={generation}"
    )
    sys.exit(0)

SLOT = {"A": 0, "B": 1}
AKTIV = SLOT[flag("--aktiv", "A")]
GUT = SLOT[flag("--gut", "A")]
VERSUCHE = int(flag("--versuche", "0"))
BODEN = int(flag("--boden", "0"))
ANHAENGE = int(flag("--anhaenge", "0"))
GENERATION = int(flag("--generation", "1"))
assert 0 <= VERSUCHE <= 3, "versuche ueber der Kappe"

record = bytearray(48)
record[0:4] = b"OZT1"
record[4] = 1
record[5] = AKTIV
record[6] = GUT
record[7] = VERSUCHE
record[8:16] = struct.pack("<Q", BODEN)
record[16:24] = struct.pack("<Q", ANHAENGE)
record[24:32] = struct.pack("<Q", GENERATION)
record[32:36] = struct.pack("<I", zlib.crc32(bytes(record[:32])))
# 36..48 bleibt null — muss null sein.

with open(BILD, "r+b") as fh:
    fh.seek(LBA * 512)
    fh.write(bytes(record))
print(
    f"Boot-Zustand geschrieben: {BILD} @LBA {LBA} — "
    f"aktiv={'AB'[AKTIV]} gut={'AB'[GUT]} versuche={VERSUCHE} "
    f"boden={BODEN} anhaenge={ANHAENGE} gen={GENERATION}"
)
