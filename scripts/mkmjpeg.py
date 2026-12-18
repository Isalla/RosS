#!/usr/bin/env python3
"""Kleine unabhaengige JPEG-Schreibseite (M3-6) — Zweit-Implementierung
wie scripts/mkbtrfs.py: der Ross-Decoder (rossvideo) muss treffen, was
hier geschrieben wird; treffen beide, ist das Format bestaetigt.

Nur was der MJPEG-Teilmenge entspricht: baseline sequentiell (SOF0),
ein Scan, drei Kanaele YCbCr 4:4:4, keine Neustarts. Tische nach
ITU-T.81 Annex K (quantisiert + Huffman), DCT in Float-Mathematik,
Quantisierung mit Rundung. Kein Fremdmodul — nur Standardbibliothek.

Aufruf:
  mkmjpeg.py --frames N --breite B --hoehe H --out RAHMEN{i}.jpg
  mkmjpeg.py --einfaerbig rot --breite 16 --hoehe 16 --out probe.jpg
"""
import argparse
import math
import struct
import sys

# ------------------------------------------------------------ Annex-K-Tische
Q_LUMA = [
    16, 11, 10, 16, 24, 40, 51, 61,
    12, 12, 14, 19, 26, 58, 60, 55,
    14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 18, 25, 52, 64, 68, 71,
    18, 22, 26, 47, 77, 68, 88, 80,
    26, 35, 48, 58, 70, 77, 89, 93,
    33, 43, 63, 77, 87, 98, 108, 111,
    31, 35, 59, 81, 87, 91, 101, 103,
]
Q_CHROMA = [
    17, 18, 24, 47, 99, 99, 99, 99,
    18, 21, 26, 66, 99, 99, 99, 99,
    24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
]

ZIGZAG = [
    0, 1, 8, 16, 9, 2, 3, 10,
    17, 24, 32, 25, 18, 11, 4, 5,
    12, 19, 26, 33, 40, 48, 41, 34,
    27, 20, 13, 6, 7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36,
    29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46,
    53, 60, 61, 54, 47, 55, 62, 63,
]

DC_LUMA_BITS = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0]
DC_LUMA_VALS = list(range(12))
DC_CHROMA_BITS = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0]
DC_CHROMA_VALS = list(range(12))
AC_LUMA_BITS = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7D]
AC_CHROMA_BITS = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 119]
AC_VALS = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12,
    0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xA1, 0x08,
    0x23, 0x42, 0xB1, 0xC1, 0x15, 0x52, 0xD1, 0xF0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0A, 0x16,
    0x17, 0x18, 0x19, 0x1A, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2A, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39,
    0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59,
    0x5A, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79,
    0x7A, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98,
    0x99, 0x9A, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7,
    0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6,
    0xB7, 0xB8, 0xB9, 0xBA, 0xC2, 0xC3, 0xC4, 0xC5,
    0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3, 0xD4,
    0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA, 0xE1, 0xE2,
    0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA,
    0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8,
    0xF9, 0xFA,
]


def huffman_codes(bits, vals):
    """Kanonische Huffman-Tabelle: Symbol -> (code, laenge)."""
    codes, code, k = {}, 0, 0
    for laenge in range(1, 17):
        for _ in range(bits[laenge - 1]):
            codes[vals[k]] = (code, laenge)
            code += 1
            k += 1
        code <<= 1
    return codes


DC0 = huffman_codes(DC_LUMA_BITS, DC_LUMA_VALS)
DC1 = huffman_codes(DC_CHROMA_BITS, DC_CHROMA_VALS)
AC0 = huffman_codes(AC_LUMA_BITS, AC_VALS)
AC1 = huffman_codes(AC_CHROMA_BITS, AC_VALS)

# DCT-Konstanten: COS[u][x] = cos((2x+1) u pi /16); ALPHA[0] = 1/sqrt(2).
COS = [[math.cos((2 * x + 1) * u * math.pi / 16.0) for x in range(8)] for u in range(8)]
ALPHA = [1 / math.sqrt(2.0)] + [1.0] * 7


class BitSchreiber:
    def __init__(self):
        self.out = bytearray()
        self.acc = 0
        self.n = 0

    def schreibe(self, wert, laenge):
        assert laenge == 0 or (1 <= laenge <= 16 and 0 <= wert < (1 << laenge))
        for i in range(laenge - 1, -1, -1):
            self.acc = (self.acc << 1) | ((wert >> i) & 1)
            self.n += 1
            if self.n == 8:
                self.out.append(self.acc)
                if self.acc == 0xFF:
                    self.out.append(0x00)  # Fuellbyte: 0xFF00 == echtes 0xFF
                self.acc, self.n = 0, 0

    def polstern(self):
        while self.n:
            self.schreibe(1, 1)


def kat(wert):
    """Kategorie (Anzahl Folgebits) eines Koeffizienten."""
    a = abs(wert)
    k = 0
    while a:
        k += 1
        a >>= 1
    return k


def kode_wert(wert):
    """(kat, bitmuster) — negative Werte als Einerkomplement, wie im Standard."""
    k = kat(wert)
    if k == 0:
        return 0, 0
    return k, (wert if wert >= 0 else wert + (1 << k) - 1)


def dct_block(pix):
    """Forward-DCT ueblicher Normierung (pix 8x8, vorzeichenverschoben)."""
    out = [0.0] * 64
    for u in range(8):
        for v in range(8):
            s = 0.0
            for y in range(8):
                cy = COS[v][y]
                row = pix[y * 8:y * 8 + 8]
                for x in range(8):
                    s += row[x] * COS[u][x] * cy
            out[v * 8 + u] = 0.25 * ALPHA[u] * ALPHA[v] * s
    return out


def quantisiere(f, qt):
    out = []
    for i, c in enumerate(f):
        q = c / qt[i]
        out.append(int(math.floor(q + 0.5)) if q >= 0 else -int(math.floor(-q + 0.5)))
    return out


def encode_block(schreiber, pix, dc_codes, ac_codes, qt, letzter_dc):
    q = quantisiere(dct_block(pix), qt)
    # DC: Differenz zum letzten DC dieses Kanals.
    diff = q[0] - letzter_dc
    k, muster = kode_wert(diff)
    code, laenge = dc_codes[k]
    schreiber.schreibe(code, laenge)
    if k:
        schreiber.schreibe(muster, k)
    # AC in ZigZag-Reihenfolge: Symbol (run<<4)|kat — 0x00 = EOB, 0xF0 = ZRL.
    run = 0
    for i in range(1, 64):
        c = q[ZIGZAG[i]]
        if c == 0:
            run += 1
            continue
        while run > 15:
            code, laenge = ac_codes[0xF0]
            schreiber.schreibe(code, laenge)
            run -= 16
        k, muster = kode_wert(c)
        code, laenge = ac_codes[(run << 4) | k]
        schreiber.schreibe(code, laenge)
        if k:
            schreiber.schreibe(muster, k)
        run = 0
    if run:
        code, laenge = ac_codes[0x00]
        schreiber.schreibe(code, laenge)
    return q[0]


def rgb2ycbcr(r, g, b):
    y = 0.299 * r + 0.587 * g + 0.114 * b
    cb = 128 - 0.168736 * r - 0.331264 * g + 0.5 * b
    cr = 128 + 0.5 * r - 0.418688 * g - 0.081312 * b
    return y, cb, cr


def segment(mark, payload):
    return struct.pack(">HH", 0xFF00 | mark, len(payload) + 2) + payload


def in_zigzag(q):
    """DQT-Felder muessen in ZigZag-Reihenfolge stehen (ITU-T.81 Anhang B)."""
    return bytes(q[ZIGZAG[i]] for i in range(64))


def jpeg(breite, hoehe, pixel):
    """pixel: flaches RGB-Bytefeld (breite*hoehe*3)."""
    b = bytearray(struct.pack(">H", 0xFFD8))
    dqt = bytes([0x00]) + in_zigzag(Q_LUMA) + bytes([0x01]) + in_zigzag(Q_CHROMA)
    b += segment(0xDB, dqt)
    # SOF0: baseline, 8 Bit, 3 Kanaele, Abtastung je 1x1 (4:4:4).
    sof = struct.pack(">BHHB", 8, hoehe, breite, 3)
    for z, tid in ((1, 0), (2, 1), (3, 1)):
        sof += bytes([z, 0x11, tid])
    b += segment(0xC0, sof)
    # DHT: DC0, AC0, DC1, AC1.
    for class_id, bits, vals in (
        (0x00, DC_LUMA_BITS, DC_LUMA_VALS), (0x10, AC_LUMA_BITS, AC_VALS),
        (0x01, DC_CHROMA_BITS, DC_CHROMA_VALS), (0x11, AC_CHROMA_BITS, AC_VALS),
    ):
        b += segment(0xC4, bytes([class_id]) + bytes(bits) + bytes(vals))
    # SOS: drei Kanaele, je eigene DC/AC-Tabelle; Spektum 0..63, ohne Grund.
    sos = bytes([3])
    for z, tidcs in ((1, 0x00), (2, 0x11), (3, 0x11)):
        sos += bytes([z, tidcs])
    sos += bytes([0, 63, 0])
    b += segment(0xDA, sos)
    schreiber = BitSchreiber()
    dc = [0, 0, 0]
    qt = (Q_LUMA, Q_CHROMA, Q_CHROMA)
    tabelle = ((DC0, AC0), (DC1, AC1), (DC1, AC1))
    for by in range(0, hoehe, 8):
        for bx in range(0, breite, 8):
            plane = [[0.0] * 64 for _ in range(3)]
            for j in range(8):
                for i in range(8):
                    x = min(bx + i, breite - 1)
                    y = min(by + j, hoehe - 1)
                    o = (y * breite + x) * 3
                    yv, cb, cr = rgb2ycbcr(pixel[o], pixel[o + 1], pixel[o + 2])
                    plane[0][j * 8 + i] = yv - 128
                    plane[1][j * 8 + i] = cb - 128
                    plane[2][j * 8 + i] = cr - 128
            for c in range(3):
                dc[c] = encode_block(schreiber, plane[c], tabelle[c][0],
                                     tabelle[c][1], qt[c], dc[c])
    schreiber.polstern()
    b += schreiber.out
    b += struct.pack(">H", 0xFFD9)
    return bytes(b)


# --------------------------------------------------------------- Bildvorlagen
FARBEN = {
    "rot": (255, 0, 0),
    "gruen": (0, 255, 0),
    "blau": (0, 0, 255),
    "weiss": (255, 255, 255),
    "schwarz": (0, 0, 0),
    "grau": (128, 128, 128),
}


def einfarbig(farbe, breite=16, hoehe=16):
    r, g, b = FARBEN[farbe]
    return bytearray(bytes([r, g, b]) * (breite * hoehe))


def balken(versatz, breite=64, hoehe=48):
    """Drei waagerechte Farbbaender (rot/guen/blau), die um `versatz`
    Zeilen wanderen — drei Rahmen davon sind ein bewegtes Bild."""
    px = bytearray()
    for y in range(hoehe):
        band = ((y + versatz) // (hoehe // 3)) % 3
        for _x in range(breite):
            if band == 0:
                px += bytes((200, 40, 40))
            elif band == 1:
                px += bytes((40, 180, 60))
            else:
                px += bytes((50, 70, 200))
    return px


def haupt():
    ap = argparse.ArgumentParser()
    ap.add_argument("--frames", type=int, default=3)
    ap.add_argument("--breite", type=int, default=64)
    ap.add_argument("--hoehe", type=int, default=48)
    ap.add_argument("--out", required=True, help="Ziel; {i} zaehlt die Rahmen durch")
    ap.add_argument("--einfaerbig", choices=sorted(FARBEN), default=None)
    args = ap.parse_args()
    if args.breite % 8 or args.hoehe % 8:
        sys.exit("Breite/Hoehe muessen durch 8 teilbar sein (Intra-Block-Raster)")
    if args.einfaerbig:
        daten = jpeg(args.breite, args.hoehe, einfarbig(args.einfaerbig, args.breite, args.hoehe))
        open(args.out, "wb").write(daten)
        print(f"jpeg geschrieben: {args.out} — {len(daten)} Bytes ({args.einfaerbig})")
        return
    n = 0
    for i in range(args.frames):
        daten = jpeg(args.breite, args.hoehe, balken(i * 8, args.breite, args.hoehe))
        pfad = args.out.replace("{i}", str(i)) if "{i}" in args.out else args.out
        open(pfad, "wb").write(daten)
        n = len(daten)
        print(f"jpeg geschrieben: {pfad} — {n} Bytes (Rahmen {i})")


if __name__ == "__main__":
    haupt()
