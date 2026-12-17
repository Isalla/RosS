#!/usr/bin/env python3
"""Baut das Update-Depot (M2-13): Kopf + signiertes .rpp-Paket.

Zweit-Implementierung zu `rossmod::container` (Rust) und `rossmod::depot`:
das RPP1-Layout wird hier aus der Doku des Containers nachgebaut, nicht aus
dem Rust-Code abgeschrieben — treffen sich beide an denselben Bytes, sitzt
das Format. Ein Host-Test (`rossmod/tests/depot_gold.rs`) haelt dieses Bild
gegen den Rust-Leser fest.

Krypto-Stand (ehrlich): Signatur-Backend ist der dokumentierte Platzhalter
FNV-1a/Digest-Identitaet mit Schluessel "verlag-1" — derselbe Toy-Backend,
gegen den die Container-Tests laufen. Echtes Krypto (ed25519 + BLAKE3)
kommt, sobald die Crates freigegeben sind; Format und Pfade aendern sich
dabei nicht.

Depot-Datei: 512-B-Kopf (ROSSDEP1 | paket_len u64 | paket_crc u32 | nullen),
dann die Paketbytes.

Nutzung: python3 scripts/mkupdate.py [--in BILD] [--out DEPOT]
           [--nonce N] [--version V]
"""

import os
import struct
import sys
import zlib

# ------------------------------------------------------------ argumente
ARGE = sys.argv[1:]


def flag(name, standard):
    if name in ARGE:
        return ARGE[ARGE.index(name) + 1]
    return standard


EIN = flag("--in", ".tools/boot/btrfs_v2.img")
AUS = flag("--out", ".tools/boot/depot.bin")
NONCE = int(flag("--nonce", "7"))
FASSUNG = flag("--version", "0.2.0")

# ------------------------------------------------------------ .rpp-Paket
# Manifest nach rossmod::update::parse_descriptor (TOML-lite, ein Ziel).
MANIFEST = f'target = "kernel"\nversion = "{FASSUNG}"\nnonce = {NONCE}\n'.encode()
DATEI_PFAD = b"root.bin"
with open(EIN, "rb") as fh:
    DATEI_DATEN = fh.read()


def fnv1a64(data: bytes) -> bytes:
    """FNV-1a 64-bit — Digest wie der Toy-Backend der Container-Tests."""
    h = 0xcbf2_9CE4_8422_2325
    for b in data:
        h ^= b
        h = (h * 0x1000_0000_01B3) & 0xFFFF_FFFF_FFFF_FFFF
    return struct.pack("<Q", h) + bytes(24)  # 32 Byte: Hash vorn, Nullen nach


body = bytearray()
body += b"RPP1"
body += struct.pack("<I", len(MANIFEST))
body += MANIFEST
body += struct.pack("<I", 1)  # eine Datei
body += struct.pack("<H", len(DATEI_PFAD))
body += DATEI_PFAD
body += struct.pack("<I", len(DATEI_DATEN))
body += DATEI_DATEN

digest = fnv1a64(bytes(body))  # ueber alles bisher — wie pack()
schluessel = b"verlag-1"
sig_block = struct.pack("<H", len(schluessel)) + schluessel + digest
paket = bytes(body) + struct.pack("<I", len(sig_block)) + sig_block

# ------------------------------------------------------------ Depot-Kopf
kopf = bytearray(512)
kopf[0:8] = b"ROSSDEP1"
kopf[8:16] = struct.pack("<Q", len(paket))
kopf[16:20] = struct.pack("<I", zlib.crc32(paket))

os.makedirs(os.path.dirname(AUS) or ".", exist_ok=True)
with open(AUS, "wb") as fh:
    fh.write(bytes(kopf) + paket)
print(
    f"Depot gebaut: {AUS} — Paket {len(paket)} Byte "
    f"(manifest {len(MANIFEST)}, root.bin {len(DATEI_DATEN)}), "
    f"nonce {NONCE}, crc32={zlib.crc32(paket):08X}"
)
