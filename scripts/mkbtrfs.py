#!/usr/bin/env python3
"""Baut ein winziges, echt strukturiertes Btrfs-Bild (M2-7) — ohne mkfs.btrfs.

Der Reader `rossbtrfs` braucht ein Bild, das er pruefen darf, ohne ihm zu
trauen. Dieses Skript ist die BEWUSST unabhaengige Zweit-Implementierung:
es transkribiert dieselben Niedeschriften der Kernel-Header
(include/uapi/linux/btrfs_tree.h, btrfs.h) und die Pruefsummen-Regeln aus
fs/btrfs/{disk-io.c,fs.c}, aber in einer eigenen Sprache. Wenn beide —
Bildbauer und Leser — an denselben Bytes zusammenkommen, ist das Format
getroffen, nicht selbstbehauptet.

Layout (alles SINGLE, ein Geraet, CRC32C, unkomprimiert):
    64 KiB        Superblock (Kopie 1), 4096 Bytes
    1 MiB         Chunk-Baum  (Einzelblatt, 2 Chunks)
    1 MiB + 16 K  Root-Baum   (Einzelblatt, ROOT_ITEMs 1/3/5/7)
    1 MiB + 32 K  FS-Baum     (Einzelblatt: /. + .. + unter + 2 Dateien)
    1 MiB + 48 K  Csum-Baum   (Einzelblatt: 1 Stein auf das Daten-Extent)
    2 MiB         Daten-Extent daten.bin (4 KiB Muster)
    3 MiB = Ende

Deterministisch: feste Ids, Zeiten null, keine Zufallszahlen — dasselbe
Skript baut bei jedem Aufruf bytegleich dasselbe Bild.

Nutzung:  python3 scripts/mkbtrfs.py [--v2] [--login <login.wav>] [--pakete]
          [--fremdpaket] [--buendel <urkunden.rpk>] [<out.img>]
(Default: .tools/boot/btrfs.img)

Mit --login wandert eine echte WAV-Datei (PCM, Ross' login.wav von M3-7)
als zweites REG-Extent ins Bild: Inode, Verzeichniseintrag, Pruefsummen-
Steine ueber jeden Sektor, Daten jenseits der 2-MiB-Marke. Das Bild waechst
dafuer auf 4 MiB — die Root-Partition (6 MiB) traegt es. Ohne die Flagge
bleibt das Bild byte fuer byte das alte (Goldbeweis M2/M3).
"""

import os
import struct
import sys

# Flaggen (M2-13): --v2 baut die Inhaltsvariante fuer den A/B-Update-Test —
# gleiches Geruest, anderer Dateitext. Deterministisch wie alles hier.
ARGE = sys.argv[1:]
V2 = "--v2" in ARGE
LOGIN = None  # WAV-Pfad, wenn --login gesetzt ist
if "--login" in ARGE:
    _stelle = ARGE.index("--login")
    if _stelle + 1 >= len(ARGE):
        sys.exit("--login braucht den Pfad zur WAV-Datei")
    LOGIN = ARGE[_stelle + 1]
    del ARGE[_stelle : _stelle + 2]
# M3-9c: --pakete betaettet die Modulpakete-Ablage /Pakete ein (Inodes
# 266-268, inline). Nur die Login-Platte der Pruefung braucht sie; Gold-
# und V2-Bilder bleiben byte-fuer-byte die alten.
FREMDEPAKET = "--fremdpaket" in ARGE
if FREMDEPAKET:
    ARGE.remove("--fremdpaket")
PAKETE = "--pakete" in ARGE
if PAKETE:
    ARGE.remove("--pakete")
# M21-2-C: --buendel betaettet ein fertiges Urkunden-Buendel (ROSSPRU1-Rahmen,
# z. B. gebaut mit `urkunden_bauen` oder scripts/mkurkunden.py) als
# /Pakete/urkunden.rpk ein (Inode 273, inline). Setzt eine Paket-Ablage
# voraus (--pakete oder --fremdpaket) — ohne sie gibt es kein /Pakete.
BUENDEL = None
if "--buendel" in ARGE:
    _stelle = ARGE.index("--buendel")
    if _stelle + 1 >= len(ARGE):
        sys.exit("--buendel braucht den Pfad zum Buendel")
    BUENDEL = ARGE[_stelle + 1]
    del ARGE[_stelle : _stelle + 2]
# M4-6: --modelle betaettet die Modell-Ablage /Modelle ein (Inodes 270/271,
# inline): ein handgebautes Mini-GGUF, Kopf nur. Gold- und V2-Bilder ohne
# die Flagge bleiben byte-fuer-byte die alten.
MODELLE = "--modelle" in ARGE
if MODELLE:
    ARGE.remove("--modelle")
POSIS = [a for a in ARGE if not a.startswith("--")]

# ---------------------------------------------------------------- Konstanten
BTRFS_MAGIC = 0x4D5F53665248425F
SB_OFF = 64 * 1024
SB_SIZE = 4096
SYS_CHUNKS_OFF = 811  # offsetof(btrfs_super_block, sys_chunk_array)

KOPF_GROESSE = 101  # sizeof(btrfs_header, gepackt)
EINTRAG_GROESSE = 25  # btrfs_item
INODE_GROESSE = 160
ROOT_ITEM_GROESSE = 439
DIR_ITEM_GROESSE = 30
EXTENT_FIX = 53
CHUNK_FIX = 48
STREIFEN_GROESSE = 32

T_INODE = 1
T_INODE_REF = 12
T_DIR_ITEM = 84
T_DIR_INDEX = 96
T_EXTENT_DATA = 108
T_EXTENT_CSUM = 128
T_ROOT_ITEM = 132
T_CHUNK_ITEM = 228

S_IFDIR = 0o40000
S_IFREG = 0o100000

SEKTOREN = 4096
KNOTEN = 16384  # nodesize
# Mit --login waechst das Bild auf 5 MiB: die Login-WAV (1,8 MB) zieht
# einen dritten DATA-Chunk hinter sich her. Die Root-Partition (6 MiB)
# traegt beides; ohne Flagge bleibt alles beim alten 3-MiB-Bild.
W3 = 3 << 20
LOGIN_LEN = 0  # gepolsterte Extentlaenge der Login-WAV (0 = kein Bild)
if LOGIN is not None:
    DISK_GROESSE = 5 * 1024 * 1024
else:
    DISK_GROESSE = 3 * 1024 * 1024
W1 = 1 << 20
W2 = 2 << 20
# Der Gast-Blob wohnt als REG-Extent im DATA-Chunk bei W2 — hinter der
# MODELLE-Flaeche, frei von allen andern. Inline kann ein 32-KiB-Blob
# nicht: Ein Blatt fasst nur nodesize Bytes, und ein wachsender Block
# verschobaefe das ganze Bild (der csum-Test wuerde es verraten — darum
# prueft baum_bauen die Kapazitaet jetzt hart).
GAST_AB = W2 + 128 * SEKTOREN

# Feste, aber ehrliche Kennungen.
FSID = bytes(range(16))
DEV_UUID = bytes((0xD0 + i for i in range(16)))

# ------------------------------------------------------------------- CRC32C
_T = []
for _i in range(256):
    _c = _i
    for _ in range(8):
        _c = (_c >> 1) ^ 0x82F63B78 if _c & 1 else _c >> 1
    _T.append(_c)


def crc32c(daten: bytes) -> int:
    c = 0xFFFFFFFF
    for b in daten:
        c = _T[(c ^ b) & 0xFF] ^ (c >> 8)
    return c ^ 0xFFFFFFFF


def csum_setzen(block: bytearray) -> None:
    """Btrfs-Speicherform: LE32 an [0..4), CRC32C ueber [32..len)."""
    block[0:4] = struct.pack("<I", crc32c(block[32:]))
    block[4:32] = bytes(28)


def name_hash(name: bytes) -> int:
    if name == b".":
        return (1 << 64) - 1
    if name == b"..":
        return (1 << 64) - 2
    return crc32c(name)


# ------------------------------------------------------------- Stuck-Bausteine
def schluessel(objekt: int, typ: int, off: int) -> bytes:
    return struct.pack("<QBQ", objekt, typ, off)


def inode(stil: int, groesse: int, nlink: int) -> bytes:
    """btrfs_inode_item, Zeiten null, sequence 1."""
    s = bytearray(INODE_GROESSE)
    struct.pack_into("<Q", s, 0, 1)  # generation
    struct.pack_into("<Q", s, 8, 1)  # transid
    struct.pack_into("<Q", s, 16, groesse)
    struct.pack_into("<Q", s, 24, groesse)  # nbytes
    struct.pack_into("<I", s, 40, nlink)
    struct.pack_into("<I", s, 52, stil)
    struct.pack_into("<Q", s, 72, 1)  # sequence
    return bytes(s)


def dir_item(ziel: int, name: bytes) -> bytes:
    """btrfs_dir_item + Name; location zeigt auf (ziel, INODE, 0)."""
    s = bytearray(DIR_ITEM_GROESSE + len(name))
    s[0:17] = schluessel(ziel, T_INODE, 0)
    struct.pack_into("<Q", s, 17, 1)  # transid
    struct.pack_into("<H", s, 25, 0)  # data_len (kein Symlink-Ziel)
    struct.pack_into("<H", s, 27, len(name))
    s[29] = 2 if name in (b".", b"..") else 0  # Schmuck — der Leser glaubt ihm nicht
    s[DIR_ITEM_GROESSE:] = name
    return bytes(s)


def inode_ref(index: int, name: bytes) -> bytes:
    return struct.pack("<QH", index, len(name)) + name


def file_extent_inline(text: bytes) -> bytes:
    s = bytearray(21 + len(text))
    struct.pack_into("<Q", s, 0, 1)  # generation
    struct.pack_into("<Q", s, 8, len(text))  # ram_bytes
    s[20] = 0  # type INLINE — Daten beginnen hinter dem 21-Byte-Rahmen
    s[21:] = text
    return bytes(s)


def file_extent_reg(disk_bytenr: int, num_bytes: int) -> bytes:
    s = bytearray(EXTENT_FIX)
    struct.pack_into("<Q", s, 0, 1)  # generation
    struct.pack_into("<Q", s, 8, num_bytes)  # ram_bytes
    s[20] = 1  # type REG
    struct.pack_into("<Q", s, 21, disk_bytenr)
    struct.pack_into("<Q", s, 29, num_bytes)  # disk_num_bytes
    struct.pack_into("<Q", s, 37, 0)  # innerer Versatz
    struct.pack_into("<Q", s, 45, num_bytes)
    return bytes(s)


def root_item(bytenr: int, dirid: int = 0) -> bytes:
    s = bytearray(ROOT_ITEM_GROESSE)
    s[0:INODE_GROESSE] = inode(S_IFDIR | 0o755, KNOTEN, 1)
    struct.pack_into("<Q", s, 160, 1)  # generation
    struct.pack_into("<Q", s, 168, dirid)  # root_dirid
    struct.pack_into("<Q", s, 176, bytenr)  # bytenr der Baumwurzel
    s[238] = 0  # level: Einzelblatt
    struct.pack_into("<Q", s, 239, 1)  # generation_v2
    return bytes(s)


def chunk(streifen_offset: int, typ: int, laenge: int = W1) -> bytes:
    s = bytearray(CHUNK_FIX + STREIFEN_GROESSE)
    struct.pack_into("<Q", s, 0, laenge)  # length
    struct.pack_into("<Q", s, 8, 1)  # owner
    struct.pack_into("<Q", s, 16, 65536)  # stripe_len
    struct.pack_into("<Q", s, 24, typ)
    struct.pack_into("<I", s, 32, SEKTOREN)  # io_align
    struct.pack_into("<I", s, 36, SEKTOREN)  # io_width
    struct.pack_into("<I", s, 40, SEKTOREN)  # sector_size
    struct.pack_into("<H", s, 44, 1)  # num_stripes
    struct.pack_into("<H", s, 46, 0)  # sub_stripes
    struct.pack_into("<Q", s, CHUNK_FIX, 1)  # devid
    struct.pack_into("<Q", s, CHUNK_FIX + 8, streifen_offset)
    s[CHUNK_FIX + 16 : CHUNK_FIX + 32] = DEV_UUID
    return bytes(s)


def baum_bauen(eintraege, ebene: int) -> bytearray:
    """Ein Baum-Block (Einzelblatt): Koepfe + nach Zahlenschluesseln sortiert.

    Eintraege sind ((objectid, typ, offset), daten) — die Sortierung muss
    numerisch sein, denn Btrfs sortiert Schluessel als Zahlen, nicht als
    Little-Endian-Bytes (die sich byteweise voellig anders ordnen!).
    """
    eintraege = sorted(eintraege, key=lambda e: e[0])
    n = len(eintraege)
    block = bytearray(KNOTEN)
    block[32:48] = FSID
    struct.pack_into("<Q", block, 48, 0)  # bytenr: ruft der Aufrufer ein
    struct.pack_into("<Q", block, 80, 1)  # generation
    struct.pack_into("<I", block, 96, n)
    block[100] = ebene
    daten_an = KOPF_GROESSE + n * EINTRAG_GROESSE
    versatz = 0
    for i, ((objekt, typ, off), daten) in enumerate(eintraege):
        wo = KOPF_GROESSE + i * EINTRAG_GROESSE
        block[wo : wo + 17] = schluessel(objekt, typ, off)
        struct.pack_into("<I", block, wo + 17, versatz)
        struct.pack_into("<I", block, wo + 21, len(daten))
        block[daten_an + versatz : daten_an + versatz + len(daten)] = daten
        versatz += len(daten)
    if len(block) != KNOTEN:
        sys.exit(
            f"Blatt-Ueberlauf: {n} Eintraege brauchen {len(block)} Byte "
            f"(Knoten {KNOTEN}) — ein Baum braucht jetzt mehrere Blaetter"
        )
    return block


# ------------------------------------------------------------------- Inhalt
DATEN_MUSTER = bytes((i * 7 + 13) % 251 for i in range(SEKTOREN))
HALLO = b"Hallo Ross! v2\n" if V2 else b"Hallo Ross!\n"
TIEF = b"tief\n"


def ton_wav(rate: int = 8000, dauer: float = 0.25, freq: float = 440.0, amp: int = 8000) -> bytes:
    """Ein kurzes Mono-WAV (16-Bit-PCM): ein 440-Hz-Ton. Deterministisch,
    nur aus der Standardbibliothek — der Ross-Decoder (rossmedia, M3-5)
    muss es lesen koennen, ein echter Player hoert einen A-Ton."""
    import math

    n = int(rate * dauer)
    daten = bytearray()
    for i in range(n):
        v = int(amp * math.sin(2 * math.pi * freq * i / rate))
        daten += struct.pack("<h", v)
    b = bytearray()
    b += b"RIFF"
    b += struct.pack("<I", 36 + len(daten))
    b += b"WAVE"
    b += b"fmt "
    b += struct.pack("<I", 16)
    b += struct.pack("<HHIIHH", 1, 1, rate, rate * 2, 2, 16)
    b += b"data"
    b += struct.pack("<I", len(daten))
    b += daten
    return bytes(b)


TON = ton_wav()

# M3-6 Filmrahmen: drei JPEG-Bilder (64x48) aus dem eigenen Schreib-
# partner scripts/mkmjpeg.py — dieselben Bytes, die als Goldproben in
# rossvideo/testfixtures liegen. Der Ross-Decoder muss sie treffen.
import mkmjpeg  # noqa: E402

# M6-1b: der Ross-Demo-Gast (scripts/mkguest.py) — ein flaches
# 64-Bit-Langmode-Binärbild, das der Zweitbau hier als REG-Extent
# /guest.bin (Inode 272) bei GAST_AB ins Bild webt. Der Kernel liest es
# ueber den geprüften rossbtrfs-Weg (csum-geprüft wie login.wav) und
# schlägt es auf ein eigenes Blatt.
import mkguest  # noqa: E402

GAST = mkguest.bau()
GAST_LEN = (len(GAST) + SEKTOREN - 1) // SEKTOREN * SEKTOREN
GAST_GEPOLSTERT = GAST + bytes(GAST_LEN - len(GAST))
GAST_CSUMS = b"".join(
    struct.pack("<I", crc32c(GAST_GEPOLSTERT[s : s + SEKTOREN]))
    for s in range(0, GAST_LEN, SEKTOREN)
)
if GAST_AB + GAST_LEN > W2 + (1 << 20):
    sys.exit("guest.bin: Extent reicht ueber den DATA-Chunk bei W2")

FILM = [mkmjpeg.jpeg(64, 48, mkmjpeg.balken(i * 8, 64, 48)) for i in range(3)]

# M3-7: das login.wav — der Greeting-Klang, den der Player nach gelungener
# Anmeldung spielt. Es ist die einzige Datei im Bild, die als REG-Extent
# (nicht inline) wohnt und deren PruefsummenStein jeden einzelnen Sektor
# deckt: 1,8 MB durch den csum-geprueften Weg. Determinismus: die Bytes
# kommen aus einer Datei im Repo (scripts/fixtures/login.wav), nicht aus
# dem Zufall — dasselbe Skript, dieselbe WAV, dasselbe Bild.
LOGIN_DATEN = b""
LOGIN_GEPOLSTERT = b""
if LOGIN is not None:
    with open(LOGIN, "rb") as fh:
        LOGIN_DATEN = fh.read()
    if len(LOGIN_DATEN) < 44 or LOGIN_DATEN[:4] != b"RIFF" or LOGIN_DATEN[8:12] != b"WAVE":
        sys.exit(f"{LOGIN}: keine WAV — login.wav braucht einen RIFF/WAVE-Kopf")
    REST = (len(LOGIN_DATEN) + SEKTOREN - 1) // SEKTOREN * SEKTOREN
    LOGIN_GEPOLSTERT = LOGIN_DATEN + bytes(REST - len(LOGIN_DATEN))
    LOGIN_LEN = REST

# FS-Baum: Inodes, Verweise, Verzeichniseintraege, Extents.
fs_eintraege = [
    ((256, T_INODE, 0), inode(S_IFDIR | 0o755, 4096, 4)),
    ((256, T_DIR_ITEM, name_hash(b"..")), dir_item(256, b"..")),
    ((256, T_DIR_ITEM, name_hash(b".")), dir_item(256, b".")),
    ((256, T_DIR_ITEM, name_hash(b"unter")), dir_item(257, b"unter")),
    ((256, T_DIR_ITEM, name_hash(b"hallo.txt")), dir_item(258, b"hallo.txt")),
    ((256, T_DIR_ITEM, name_hash(b"daten.bin")), dir_item(259, b"daten.bin")),
    ((256, T_DIR_ITEM, name_hash(b"ton.wav")), dir_item(261, b"ton.wav")),
    ((256, T_DIR_ITEM, name_hash(b"film-0.jpg")), dir_item(262, b"film-0.jpg")),
    ((256, T_DIR_ITEM, name_hash(b"film-1.jpg")), dir_item(263, b"film-1.jpg")),
    ((256, T_DIR_ITEM, name_hash(b"film-2.jpg")), dir_item(264, b"film-2.jpg")),
    ((256, T_DIR_ITEM, name_hash(b"guest.bin")), dir_item(272, b"guest.bin")),
    ((256, T_DIR_INDEX, 1), dir_item(256, b".")),
    ((256, T_DIR_INDEX, 2), dir_item(256, b"..")),
    ((256, T_DIR_INDEX, 3), dir_item(257, b"unter")),
    ((256, T_DIR_INDEX, 4), dir_item(258, b"hallo.txt")),
    ((256, T_DIR_INDEX, 5), dir_item(259, b"daten.bin")),
    ((256, T_DIR_INDEX, 6), dir_item(261, b"ton.wav")),
    ((256, T_DIR_INDEX, 7), dir_item(262, b"film-0.jpg")),
    ((256, T_DIR_INDEX, 8), dir_item(263, b"film-1.jpg")),
    ((256, T_DIR_INDEX, 9), dir_item(264, b"film-2.jpg")),
    ((256, T_DIR_INDEX, 13), dir_item(272, b"guest.bin")),
    ((257, T_INODE, 0), inode(S_IFDIR | 0o755, 4096, 2)),
    ((257, T_INODE_REF, 256), inode_ref(1, b"unter")),
    ((257, T_DIR_ITEM, name_hash(b"..")), dir_item(256, b"..")),
    ((257, T_DIR_ITEM, name_hash(b".")), dir_item(257, b".")),
    ((257, T_DIR_ITEM, name_hash(b"tief.txt")), dir_item(260, b"tief.txt")),
    ((257, T_DIR_INDEX, 1), dir_item(257, b".")),
    ((257, T_DIR_INDEX, 2), dir_item(256, b"..")),
    ((257, T_DIR_INDEX, 3), dir_item(260, b"tief.txt")),
    ((258, T_INODE, 0), inode(S_IFREG | 0o644, len(HALLO), 1)),
    ((258, T_INODE_REF, 256), inode_ref(4, b"hallo.txt")),
    ((258, T_EXTENT_DATA, 0), file_extent_inline(HALLO)),
    ((259, T_INODE, 0), inode(S_IFREG | 0o644, SEKTOREN, 1)),
    ((259, T_INODE_REF, 256), inode_ref(5, b"daten.bin")),
    ((259, T_EXTENT_DATA, 0), file_extent_reg(W2, SEKTOREN)),
    ((261, T_INODE, 0), inode(S_IFREG | 0o644, len(TON), 1)),
    ((261, T_INODE_REF, 256), inode_ref(6, b"ton.wav")),
    ((261, T_EXTENT_DATA, 0), file_extent_inline(TON)),
    ((262, T_INODE, 0), inode(S_IFREG | 0o644, len(FILM[0]), 1)),
    ((262, T_INODE_REF, 256), inode_ref(7, b"film-0.jpg")),
    ((262, T_EXTENT_DATA, 0), file_extent_inline(FILM[0])),
    ((263, T_INODE, 0), inode(S_IFREG | 0o644, len(FILM[1]), 1)),
    ((263, T_INODE_REF, 256), inode_ref(8, b"film-1.jpg")),
    ((263, T_EXTENT_DATA, 0), file_extent_inline(FILM[1])),
    ((264, T_INODE, 0), inode(S_IFREG | 0o644, len(FILM[2]), 1)),
    ((264, T_INODE_REF, 256), inode_ref(9, b"film-2.jpg")),
    ((264, T_EXTENT_DATA, 0), file_extent_inline(FILM[2])),
    ((260, T_INODE, 0), inode(S_IFREG | 0o644, len(TIEF), 1)),
    ((260, T_INODE_REF, 257), inode_ref(3, b"tief.txt")),
    ((260, T_EXTENT_DATA, 0), file_extent_inline(TIEF)),
    ((272, T_INODE, 0), inode(S_IFREG | 0o644, len(GAST), 1)),
    ((272, T_INODE_REF, 256), inode_ref(13, b"guest.bin")),
    ((272, T_EXTENT_DATA, 0), file_extent_reg(GAST_AB, len(GAST))),
]

chunk_eintraege = [
    ((3, T_CHUNK_ITEM, W1), chunk(W1, 3)),  # SYSTEM|METADATA
    ((3, T_CHUNK_ITEM, W2), chunk(W2, 1)),  # DATA
]

csum_eintraege = [
    ((7, T_EXTENT_CSUM, W2), struct.pack("<I", crc32c(DATEN_MUSTER))),
    # guest.bin: ein Csum-Stein, eine Pruefsumme je Sektor — derselbe
    # gepruefte Weg wie bei login.wav.
    ((7, T_EXTENT_CSUM, GAST_AB), GAST_CSUMS),
]

if LOGIN is not None:
    # Drittes DATA-Chunk bei 3 MiB, einen MiB-Puffer hinter der WAV-Ladeflaeche
    # (Extent 2 * 1024 * 1024 = 2 MiB Kapazitaentz — deckt die gepolsterte WAV).
    chunk_eintraege.append(((3, T_CHUNK_ITEM, W3), chunk(W3, 1, laenge=2 << 20)))
    # Ein Csum-Stein deckt, in Btrfs-Art, eine zusammenhaengende Folge von
    # Sektoren ab: hier einer pro Sektor der login.wav.
    LOGIN_CSUMS = b"".join(
        struct.pack(
            "<I",
            crc32c(LOGIN_GEPOLSTERT[s : s + SEKTOREN]),
        )
        for s in range(0, LOGIN_LEN, SEKTOREN)
    )
    csum_eintraege.append(((7, T_EXTENT_CSUM, W3), LOGIN_CSUMS))
    fs_eintraege.extend(
        [
            ((256, T_DIR_ITEM, name_hash(b"login.wav")), dir_item(265, b"login.wav")),
            ((256, T_DIR_INDEX, 10), dir_item(265, b"login.wav")),
            ((265, T_INODE, 0), inode(S_IFREG | 0o644, len(LOGIN_DATEN), 1)),
            ((265, T_INODE_REF, 256), inode_ref(10, b"login.wav")),
            ((265, T_EXTENT_DATA, 0), file_extent_reg(W3, LOGIN_LEN)),
        ]
    )

if PAKETE or FREMDEPAKET:
    # M3-9c: die Ablage /Pakete — signierte Modulpakete aus scripts/mkpaket.py
    # (Zweit-Implementierung des RPP1-Layouts). Das Kernel-Andock (mod pakete)
    # liest sie ueber rossbtrfs und gibt sie an die rosspaket-Aufnahme weiter;
    # der Host-Test rosspaket/tests/paket_bild.haelt diese Bytes an die Kette.
    # Inodes 266-269: 265 gehoert der login.wav, wenn beide Flaggen stehen.
    import hashlib

    import mkpaket  # noqa: E402

    # Der Ordner selbst — von beiden Flaggen gemeinsam benutzt. Mit --pakete
    # sind die Verlagspakete drin, mit --fremdpaket das Fremdpaket (M21-2-B).
    fs_eintraege.extend(
        [
            ((256, T_DIR_ITEM, name_hash(b"Pakete")), dir_item(266, b"Pakete")),
            ((256, T_DIR_INDEX, 11), dir_item(266, b"Pakete")),
            ((266, T_INODE, 0), inode(S_IFDIR | 0o755, 4096, 2)),
            ((266, T_DIR_ITEM, name_hash(b"..")), dir_item(256, b"..")),
            ((266, T_DIR_ITEM, name_hash(b".")), dir_item(266, b".")),
            ((266, T_DIR_INDEX, 1), dir_item(266, b".")),
            ((266, T_DIR_INDEX, 2), dir_item(256, b"..")),
        ]
    )

    if PAKETE:
        SPIELE = mkpaket.modul_rpp("spiele.raider", "0.2.1", 11, "optional", ["display", "audio"])
        WERKZEUG = mkpaket.modul_rpp("werkzeug.platte", "1.0.0", 4, "system")
        fs_eintraege.extend(
            [
                (
                    (266, T_DIR_ITEM, name_hash(b"spiele.raider.rpp")),
                    dir_item(267, b"spiele.raider.rpp"),
                ),
                (
                    (266, T_DIR_ITEM, name_hash(b"werkzeug.platte.rpp")),
                    dir_item(268, b"werkzeug.platte.rpp"),
                ),
                ((266, T_DIR_INDEX, 3), dir_item(267, b"spiele.raider.rpp")),
                ((266, T_DIR_INDEX, 4), dir_item(268, b"werkzeug.platte.rpp")),
                ((267, T_INODE, 0), inode(S_IFREG | 0o644, len(SPIELE), 1)),
                ((267, T_INODE_REF, 266), inode_ref(3, b"spiele.raider.rpp")),
                ((267, T_EXTENT_DATA, 0), file_extent_inline(SPIELE)),
                ((268, T_INODE, 0), inode(S_IFREG | 0o644, len(WERKZEUG), 1)),
                ((268, T_INODE_REF, 266), inode_ref(4, b"werkzeug.platte.rpp")),
                ((268, T_EXTENT_DATA, 0), file_extent_inline(WERKZEUG)),
            ]
        )

    if FREMDEPAKET:
        # M21-2-B: ein Paket von FREMDER Hand — signiert mit dem dokumentierten
        # Saamen "Ross M21 Fremdanker Probe" (dieselbe Ableitung wie
        # `tafel_bauen --anker-text`). Vor dem Tafel-Wechsel weist die Kette es
        # ab ("Schluessel nicht auf der Tafel"); ist der Fremd-Anker auf der
        # Tafel, gilt dasselbe Byte. Inode 269, naechster Verzeichnis-Zeiger.
        FREMDSAMEN = hashlib.sha256(b"Ross M21 Fremdanker Probe").digest()
        FREMD_PAKET = mkpaket.modul_rpp("fremd.schub", "1.0.0", 7, "optional", samen=FREMDSAMEN)
        zeiger = 5 if PAKETE else 3
        fs_eintraege.extend(
            [
                (
                    (266, T_DIR_ITEM, name_hash(b"fremd.schub.rpp")),
                    dir_item(269, b"fremd.schub.rpp"),
                ),
                ((266, T_DIR_INDEX, zeiger), dir_item(269, b"fremd.schub.rpp")),
                ((269, T_INODE, 0), inode(S_IFREG | 0o644, len(FREMD_PAKET), 1)),
                ((269, T_INODE_REF, 266), inode_ref(zeiger, b"fremd.schub.rpp")),
                ((269, T_EXTENT_DATA, 0), file_extent_inline(FREMD_PAKET)),
            ]
        )

    if BUENDEL is not None:
        # M21-2-C: die Seitenstuecke zur Gegenpruefung — der gelesene Rahmen
        # liegt unveraendert im Bild (das Buendel haengt an den Paket-Bytes,
        # nicht am Namen; §17). Inode 273 (256 bis 272 sind vergeben), naechster
        # Verzeichnis-Zeiger im Ordner.
        with open(BUENDEL, "rb") as _f:
            BUENDEL_BYTES = _f.read()
        zeiger = 6 if FREMDEPAKET else 5
        fs_eintraege.extend(
            [
                (
                    (266, T_DIR_ITEM, name_hash(b"urkunden.rpk")),
                    dir_item(273, b"urkunden.rpk"),
                ),
                ((266, T_DIR_INDEX, zeiger), dir_item(273, b"urkunden.rpk")),
                ((273, T_INODE, 0), inode(S_IFREG | 0o644, len(BUENDEL_BYTES), 1)),
                ((273, T_INODE_REF, 266), inode_ref(zeiger, b"urkunden.rpk")),
                ((273, T_EXTENT_DATA, 0), file_extent_inline(BUENDEL_BYTES)),
            ]
        )

if MODELLE:
    # M4-6/M4-8: die Ablage /Modelle — ein volles Mini-GGUF (Fassung 3)
    # mit Tensor-Tafel: derselbe Bauplan wie der Rust-Baukasten
    # rossai/tests/common/mod.rs (Zweit-Implementierung in Python),
    # LCG-seediert, jede Zahl exakt in f32. Der Kopf traegt Bauart,
    # Massen und eine SPRECHBARE Vokabel (Silben nackt + mit
    # Rasterschiene, U+2581), damit der KI-Dienst (M4-8) Bitten am
    # echten Textweg zahlen kann. Das Kernel-Andock liest die Bytes
    # ueber rossbtrfs; der Host-Test rossmodell/tests/bild_pfad.haelt
    # sie an die Kette. Inodes 270/271; die Datei wohnt als regulaeres
    # Extent bei W4 — vier KiB hinter daten.bin im DATA-Chunk W2.
    W4 = W2 + SEKTOREN

    def zeichen(s):
        b = s.encode("utf-8")
        return len(b).to_bytes(8, "little") + b

    def u32b(n):
        return struct.pack("<I", n)

    def u64b(n):
        return struct.pack("<Q", n)

    def met_u32(k, v):
        return zeichen(k) + u64b(4) + u32b(v)

    def met_f32(k, v):
        return zeichen(k) + u64b(6) + struct.pack("<f", v)

    def met_text(k, t):
        return zeichen(k) + u64b(8) + zeichen(t)

    def met_tokliste(k, lst):
        return (
            zeichen(k)
            + u64b(9)
            + u64b(8)
            + u64b(len(lst))
            + b"".join(zeichen(x) for x in lst)
        )

    def met_f32liste(k, lst):
        return (
            zeichen(k)
            + u64b(9)
            + u64b(6)
            + u64b(len(lst))
            + b"".join(struct.pack("<f", x) for x in lst)
        )

    class Zerleger:
        """Deterministischer Streuer — Port aus common/mod.rs: jede
        Zahl exakt in f32 darstellbar, Bau und Leser treffen sich."""

        def __init__(self, saat):
            self.z = saat

        def zahl(self):
            self.z = (self.z * 1_664_525 + 1_013_904_223) & 0xFFFF_FFFF
            return (self.z >> 8) / 16_777_216.0 - 1.0

    def fuellen(z, n):
        return [z.zahl() for _ in range(n)]

    def f32_daten(ws):
        return b"".join(struct.pack("<f", x) for x in ws)

    def gguf_bauen(meta, tensoren):
        p = b"GGUF" + u32b(3) + u64b(len(tensoren)) + u64b(len(meta))
        p += b"".join(meta)
        abstaende = []
        schwanz = 0
        for _name, _dims, _typ, daten in tensoren:
            schwanz = (schwanz + 31) & ~31
            abstaende.append(schwanz)
            schwanz += len(daten)
        for (name, dims, typ, _daten), ab in zip(tensoren, abstaende):
            p += zeichen(name) + u32b(len(dims))
            for achse in dims:
                p += u64b(achse)
            p += u32b(typ) + u64b(ab)
        while len(p) % 32:
            p += b"\x00"
        grund = len(p)
        p += bytes(schwanz)
        for (name, dims, typ, daten), ab in zip(tensoren, abstaende):
            p = p[: grund + ab] + daten + p[grund + ab + len(daten) :]
        return p

    def mini_bild():
        # Massen wie Cfg::haupt(): e=8, 2 Schichten, 2 Koepfe, 1 KV-Kopf,
        # vorgelagert 16, Wortschatz 11 — dieselbe Realitaet wie die
        # Goldproben, nur aus Python.
        e, schichten, f, umfang, kvw = 8, 2, 16, 11, 4
        saet = 20_261_219
        z = Zerleger(saet)
        tok = fuellen(z, e * umfang)
        ausgabe = fuellen(z, e * umfang)
        end_norm = fuellen(z, e)
        schichten_ws = []
        for _ in range(schichten):
            for n in (e, e, e * e, kvw * e, kvw * e, e * e, f * e, f * e, e * f):
                schichten_ws.append(fuellen(z, n))
        # Sprechbare Vokabel (llama-Sitte): nackte Silbe am Anfang,
        # Schienenform im Strom; letzte Stelle ein Unsinn-Wort.
        schiene = "\u2581"
        silben = ["ab", "cd", "ef", "gh", "ij"]
        woerter = []
        for s in silben:
            woerter.append(s)
            woerter.append(schiene + s)
        while len(woerter) < umfang:
            woerter.append("<unk>")
        meta = [
            met_text("general.architecture", "llama"),
            met_u32("llama.embedding_length", e),
            met_u32("llama.block_count", schichten),
            met_u32("llama.attention.head_count", 2),
            met_u32("llama.attention.head_count_kv", 1),
            met_u32("llama.feed_forward_length", f),
            met_tokliste("tokenizer.ggml.tokens", woerter),
            met_f32("llama.rope.freq_base", 10_000.0),
            met_f32("llama.attention.layer_norm_rms_epsilon", 1e-4),
            met_f32liste(
                "tokenizer.ggml.scores", [-(i * 0.1) for i in range(umfang)]
            ),
        ]
        tensoren = [
            ("token_embd.weight", [e, umfang], 0, f32_daten(tok)),
            ("output.weight", [e, umfang], 0, f32_daten(ausgabe)),
            ("output_norm.weight", [e], 0, f32_daten(end_norm)),
        ]
        for s in range(schichten):
            n = schichten_ws[s * 9 : (s + 1) * 9]
            tensoren.extend(
                [
                    (f"blk.{s}.attn_norm.weight", [e], 0, f32_daten(n[0])),
                    (f"blk.{s}.ffn_norm.weight", [e], 0, f32_daten(n[1])),
                    (f"blk.{s}.attn_q.weight", [e, e], 0, f32_daten(n[2])),
                    (f"blk.{s}.attn_k.weight", [e, kvw], 0, f32_daten(n[3])),
                    (f"blk.{s}.attn_v.weight", [e, kvw], 0, f32_daten(n[4])),
                    (f"blk.{s}.attn_output.weight", [e, e], 0, f32_daten(n[5])),
                    (f"blk.{s}.ffn_gate.weight", [e, f], 0, f32_daten(n[6])),
                    (f"blk.{s}.ffn_up.weight", [e, f], 0, f32_daten(n[7])),
                    (f"blk.{s}.ffn_down.weight", [f, e], 0, f32_daten(n[8])),
                ]
            )
        return gguf_bauen(meta, tensoren)

    MINIGGUF = mini_bild()
    MODELLE_LEN = (len(MINIGGUF) + SEKTOREN - 1) // SEKTOREN * SEKTOREN
    MODELLE_DATEN = MINIGGUF + bytes(MODELLE_LEN - len(MINIGGUF))
    if W4 + MODELLE_LEN > min(GAST_AB, W3 if LOGIN is not None else DISK_GROESSE):
        sys.exit("--modelle: Modell-Extent reicht ueber die Bild- oder die guest.bin-Grenze")
    # Ein Csum-Stein wie bei login.wav: eine Pruefsumme je Sektor.
    MODELLE_CSUMS = b"".join(
        struct.pack("<I", crc32c(MODELLE_DATEN[s : s + SEKTOREN]))
        for s in range(0, MODELLE_LEN, SEKTOREN)
    )
    csum_eintraege.append(((7, T_EXTENT_CSUM, W4), MODELLE_CSUMS))
    fs_eintraege.extend(
        [
            ((256, T_DIR_ITEM, name_hash(b"Modelle")), dir_item(270, b"Modelle")),
            ((256, T_DIR_INDEX, 12), dir_item(270, b"Modelle")),
            ((270, T_INODE, 0), inode(S_IFDIR | 0o755, 4096, 2)),
            ((270, T_DIR_ITEM, name_hash(b"..")), dir_item(256, b"..")),
            ((270, T_DIR_ITEM, name_hash(b".")), dir_item(270, b".")),
            (
                (270, T_DIR_ITEM, name_hash(b"mini.gguf")),
                dir_item(271, b"mini.gguf"),
            ),
            ((270, T_DIR_INDEX, 1), dir_item(270, b".")),
            ((270, T_DIR_INDEX, 2), dir_item(256, b"..")),
            ((270, T_DIR_INDEX, 3), dir_item(271, b"mini.gguf")),
            ((271, T_INODE, 0), inode(S_IFREG | 0o644, len(MINIGGUF), 1)),
            ((271, T_INODE_REF, 270), inode_ref(3, b"mini.gguf")),
            ((271, T_EXTENT_DATA, 0), file_extent_reg(W4, MODELLE_LEN)),
        ]
    )

root_eintraege = [
    ((1, T_ROOT_ITEM, 1), root_item(W1 + 1 * KNOTEN)),  # Root-Baum selbst
    ((3, T_ROOT_ITEM, 1), root_item(W1 + 0 * KNOTEN)),  # Chunk-Baum
    ((5, T_ROOT_ITEM, 1), root_item(W1 + 2 * KNOTEN)),  # FS-Baum
    ((7, T_ROOT_ITEM, 1), root_item(W1 + 3 * KNOTEN)),  # Csum-Baum
]

# -------------------------------------------------------------------- Bild
bild = bytearray(DISK_GROESSE)
bild[W2 : W2 + SEKTOREN] = DATEN_MUSTER
bild[GAST_AB : GAST_AB + GAST_LEN] = GAST_GEPOLSTERT
if LOGIN is not None:
    bild[W3 : W3 + LOGIN_LEN] = LOGIN_GEPOLSTERT
if MODELLE:
    bild[W4 : W4 + MODELLE_LEN] = MODELLE_DATEN

for stelle, eintraege, eigentuemer in (
    (W1 + 0 * KNOTEN, chunk_eintraege, 3),
    (W1 + 1 * KNOTEN, root_eintraege, 1),
    (W1 + 2 * KNOTEN, fs_eintraege, 5),
    (W1 + 3 * KNOTEN, csum_eintraege, 7),
):
    block = baum_bauen(eintraege, 0)
    struct.pack_into("<Q", block, 48, stelle)  # bytenr: logische Heimat
    struct.pack_into("<Q", block, 88, eigentuemer)
    csum_setzen(block)
    bild[stelle : stelle + KNOTEN] = block

# Superblock — Felder nach struct btrfs_super_block (Offsete Niedeschrift).
sb = bytearray(SB_SIZE)
# Sys-Chunk-Array: Schluessel + Chunk des System-Abschnitts. Muss VOR der
# Pruefsumme in den Superblock, sonst loescht die 4096-Blattkopie ihn weg.
sys_eintrag = schluessel(3, T_CHUNK_ITEM, W1) + chunk(W1, 3)
sb[SYS_CHUNKS_OFF : SYS_CHUNKS_OFF + len(sys_eintrag)] = sys_eintrag
sb[32:48] = FSID  # fsid
struct.pack_into("<Q", sb, 48, SB_OFF)  # bytenr
struct.pack_into("<Q", sb, 56, 0)  # flags
struct.pack_into("<Q", sb, 64, BTRFS_MAGIC)
struct.pack_into("<Q", sb, 72, 1)  # generation
struct.pack_into("<Q", sb, 80, W1 + 1 * KNOTEN)  # root (Root-Baum)
struct.pack_into("<Q", sb, 88, W1 + 0 * KNOTEN)  # chunk_root
struct.pack_into("<Q", sb, 112, DISK_GROESSE)  # total_bytes
struct.pack_into("<Q", sb, 120, SB_SIZE + 4 * KNOTEN + SEKTOREN + GAST_LEN + LOGIN_LEN + (MODELLE_LEN if MODELLE else 0))  # bytes_used
struct.pack_into("<Q", sb, 128, 6)  # root_dir_objectid
struct.pack_into("<Q", sb, 136, 1)  # num_devices
struct.pack_into("<I", sb, 144, SEKTOREN)  # sectorsize
struct.pack_into("<I", sb, 148, KNOTEN)  # nodesize
struct.pack_into("<I", sb, 152, KNOTEN)  # leafsize (unbenutzt, gleich)
struct.pack_into("<I", sb, 156, SEKTOREN)  # stripesize
struct.pack_into("<I", sb, 160, len(sys_eintrag))  # sys_chunk_array_size
struct.pack_into("<Q", sb, 164, 1)  # chunk_root_generation
# compat @172, compat_ro @180, incompat @188: alles null — kein einziges Bit.
struct.pack_into("<H", sb, 196, 0)  # csum_type: CRC32C
sb[198] = 0  # root_level
sb[199] = 0  # chunk_root_level
sb[200] = 0  # log_root_level
# dev_item @201 (98 Bytes): devid, total, start_offset, len, uuid...
struct.pack_into("<Q", sb, 201 + 0, 1)  # devid
struct.pack_into("<Q", sb, 201 + 8, DISK_GROESSE)  # total_bytes
struct.pack_into("<I", sb, 201 + 24, SEKTOREN)  # io_align
struct.pack_into("<I", sb, 201 + 28, SEKTOREN)  # io_width
struct.pack_into("<I", sb, 201 + 32, SEKTOREN)  # sector_size
struct.pack_into("<Q", sb, 201 + 44, 1)  # generation
struct.pack_into("<Q", sb, 201 + 52, SB_OFF)  # start_offset
struct.pack_into("<I", sb, 201 + 60, DISK_GROESSE)  # len
sb[201 + 66 : 201 + 82] = DEV_UUID
sb[201 + 82 : 201 + 98] = FSID
label = b"ROSS-TEST"
sb[299 : 299 + len(label)] = label
sb[571:587] = FSID  # metadata_uuid (kein METADATA_UUID-Flag: identisch)
csum_setzen(sb)
sb[0:4] = struct.pack("<I", crc32c(sb[32:]))  # Speicherspalte LE32 an [0..4)
bild[SB_OFF : SB_OFF + SB_SIZE] = sb

# ----------------------------------------------------------------- Ausgabe

out = POSIS[0] if POSIS else ".tools/boot/btrfs.img"
os.makedirs(os.path.dirname(out) or ".", exist_ok=True)
with open(out, "wb") as fh:
    fh.write(bild)
pruef = crc32c(bild)
print(
    f"btrfs-Bild gebaut: {out} — {DISK_GROESSE} Bytes, "
    f"{4} Baeume, {len(chunk_eintraege)} Chunks, crc32c={pruef:08X}"
    + (" (v2)" if V2 else "")
    + (f" + login.wav {len(LOGIN_DATEN)} B" if LOGIN is not None else "")
)
