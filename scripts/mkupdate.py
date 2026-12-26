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

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import ed25519  # noqa: E402  reine Python-Kurve (RFC 8032), nur hashlib
import hashlib  # noqa: E402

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
# --falsch (M14-2): signiert den Digest mit einem FREMDEN Samen, bettet aber
# den echten Verleger-Public-Key ein — ein Abschnitt, der strukturell und von
# der Depot-Huelle her einwandfrei ist, dessen Ed25519-Signatur aber nicht zum
# Anker-Schluessel passt. So fuehrt der Weg zu einer echten Signaturentwarnung
# (Schluessel-Id stimmt, Signatur kaempft), nicht zu einer Laengen- oder
# Endungsdeutung (§17). Der Selbsttest des Lesers bleibt unangetastet.
FALSCH = "--falsch" in ARGE
if FALSCH:
    ARGE.remove("--falsch")

# ------------------------------------------------------------ .rpp-Paket
# Manifest nach rossmod::update::parse_descriptor (TOML-lite, ein Ziel).
MANIFEST = f'target = "kernel"\nversion = "{FASSUNG}"\nnonce = {NONCE}\n'.encode()
DATEI_PFAD = b"root.bin"
with open(EIN, "rb") as fh:
    DATEI_DATEN = fh.read()


body = bytearray()
body += b"RPP1"
body += struct.pack("<I", len(MANIFEST))
body += MANIFEST
body += struct.pack("<I", 1)  # eine Datei
body += struct.pack("<H", len(DATEI_PFAD))
body += DATEI_PFAD
body += struct.pack("<I", len(DATEI_DATEN))
body += DATEI_DATEN

# M13: echte Vertrauenskette. Digest = SHA-256 ueber der signierten Region
# (hash-then-sign), sig = Ed25519 ueber diesem Digest, key_id = Public-Key des
# RosS-Verlegers — derselbe Anker wie im Kernel und in mkpaket.py.
digest = hashlib.sha256(bytes(body)).digest()
# Mit --falsch: gleicher Digest, gleicher eingebetteter Schluessel — nur der
# Signatur-Same ist ein anderer. Die Signatur gilt damit nicht fuer diesen
# Public-Key: eine echte kryptographische Abweisung, kein Formfehler.
saamen = ed25519.ROSS_SAAMEN
if FALSCH:
    saamen = hashlib.sha256(b"Fremder Schluessel - keine Ross-Werkstatt").digest()
sig = ed25519.sign(saamen, digest)
schluessel = ed25519.ROSS_PKEY
sig_block = struct.pack("<H", len(schluessel)) + schluessel + sig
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
