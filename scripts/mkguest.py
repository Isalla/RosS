#!/usr/bin/env python3
"""Ross-Demo-Gast (M6-1b, gemalt seit M6-2): flaches 64-Bit-Langmode-Binärbild.

Wie beim M4-Bild gilt: kein Fremdwerkzeug, kein Assembler — die Bytes sind
von Hand gesetzt und hier wörtlich dokumentiert. Der Gast läuft im
IA-32e-Modus (VM-Eintrag direkt ins 64-Bit, Entscheidung M6-0/docs/22),
empfängt die Fensterbasis des Postkastens in RDI und tut zwei Dinge:

1. **Er malt** (M6-2): der Wirt legt die GPA des Bild-Fensters in die
   Schacht 5 (Offset 40) — die einzige Art, wie der Gast erfährt, wohin
   er malt (§23 V7: nur Fenster, die die EPT/Ross ihm zeigt). Er füllt
   640×512 px in acht Querstreifen à 64 Zeilen; jede Streifenfarbe steht
   als Immediate im Code (8 BGRA-Worte, fest wie `rosshyp::post::PALETTE`
   und am Blobende als Echtheitsblock wiederholt).
2. **Er schlägt** (M6-1b): danach legt er den Herzschlag-Brief nieder
   und erhöht den Takt unaufhörlich.

      mov rsi, rdi               Fensterbasis retten  (48 89 FE)
      mov r10, [rsi+40]          Bild-GPA aus Schacht 5 (4C 8B 56 28 — REX.R
                                 haelt R10 als reg-Feld, REX.B waere R15 im
                                 rm-Feld; dieselbe Lehre wie unten bei r10)
    je Band (8 Baender, aufgewickelt):
      mov edx, Farb-Immediate    (BA xx xx xx xx)
      mov ecx, 40960             (B9 00 A0 00 00 — Woerter je Band)
    schleife:
      mov [r10], edx             (41 89 12 — rm=010 mit REX.B ist echtes
                                  [r10]; "mov [rdi],eax" waere mit 89 07
                                  NICHT [rdi], sondern absolute disp32 —
                                  ModRM-Falle, mod=00 rm=111!)
      add r10, 4 / sub ecx, 1 / jnz      (49 83 C2 04, 83 E9 01, 75 F4)
     mov rdi, rsi               Fensterbasis zurück  (48 89 F7)
     mov qword [rdi+8],  1      ART  = Herz          (48 C7 47 08 01*4)
     mov qword [rdi+16], 0      FELD1                (48 C7 47 10 00*4)
     mov qword [rdi+24], 0      FELD2                (48 C7 47 18 00*4)
     mov qword [rdi], 0x48534F52  ZAUBER zuletzt     (48 C7 07 52 4F 53 48)
   takt:
     inc qword [rdi+32]         TAKT++               (48 FF 47 20)
     jmp takt                                       (EB FA, -6)
     hlt                        (unerreicht; F4)
     ...                          (Auffüllung auf Wortgrenze)
   PAL: 8 × BGRA-Wort (32 Byte) — identisch zu rosshyp::post::PALETTE

Warum die Farben als Immediate und nicht als Lesezugriff auf die Palette:
ein wiederholter `mov` aus der Schleife heraus starb auf dem
verschachtelten KVM-Testwirt mit #GP(0) auf kanonischer Adresse — nach
SDM kann ein mov von einer kanonischen linearen Adresse im 64-Bit-Modus
kein #GP erzeugen; die Divergenz liegt am L0-Emulator, nicht am Gast,
und haengt keine Produktanforderung daran (M6-2a Ausstiegs-Spur). Die
Palette am Blobende ist darum datenlos: der Kernel prueft sie gegen
seine eigene `rosshyp::post::PALETTE` — Blob und Wirt müssen dieselbe
Farbenlehre haben, sonst weist Ross das Bild ab.

Die Schacht-Nummern sind der Vertrag aus `rosshyp/src/post.rs`:
0=Zauber, 1=Art, 2=FELD1, 3=FELD2, 4=TAKT, 5=GASTBILD — je 8 Byte,
daher Offset 40. Der Zauber steht zuletzt: solange die Nachricht
halbfertig ist, hebt Ross `Leere`. Der Wirt fuellt vor dem Einlass das
Bild mit dem Kanarienstein 0xCAFEB0BA, zaehlt nach dem Ausstieg die
Palette-Worte aus und prueft 72 Stichproben gegen dieselbe Palette.
"""
import struct
import sys

# Der Wortlaut des Vertrags (rosshyp/src/post.rs).
ZAUBER = 0x4853_4F52
BILD_SCHACHT_OFFSET = 40  # Schacht 5: die Bild-GPA legt der Wirt ab.
BREITE, HOEHE, STREIFEN = 640, 512, 8
# Dieselben BGRA-Worte wie `rosshyp::post::PALETTE` (Blau, Grün, Rot,
# Gelb, Cyan, Magenta, Weiß, Schwarz) — der Wirt prüft die Pixel dagegen.
PALETTE = [
    0xFF00_00FF,
    0xFF00_FF00,
    0xFFFF_0000,
    0xFFFF_FF00,
    0xFF00_FFFF,
    0xFFFF_00FF,
    0xFFFF_FFFF,
    0xFF00_0000,
]


def bau() -> bytes:
    assert len(PALETTE) == STREIFEN and BREITE * HOEHE * 4 < 2 * 1024 * 1024
    b = bytearray()
    # 1) Basis retten, Bildadresse aus dem Fenster lesen.
    b += bytes([0x48, 0x89, 0xFE])  # mov rsi, rdi
    b += bytes([0x4C, 0x8B, 0x56, BILD_SCHACHT_OFFSET])  # mov r10, [rsi+40]
    # 2) Malen: 8 Bänder à 64 Zeilen × 640 px, Schreibzeiger ist R10 —
    #    `mov [r10],edx` (41 89 12) trifft rm=010 mit REX.B = [r10] echt.
    #    Achtung: `mov [rdi],eax` waere NICHT 89 07 — ModRM mod=00 rm=111
    #    ist die absolute disp32-Form, nicht [rdi]. [rdi] braucht SIB
    #    (89 04 27) oder disp8=0 (89 47 00). R10 umgeht die Falle.
    woerter_je_band = BREITE * HOEHE // STREIFEN  # 40960
    for farbe in PALETTE:
        b += bytes([0xBA]) + farbe.to_bytes(4, "little")  # mov edx, Farbe
        b += bytes([0xB9]) + woerter_je_band.to_bytes(4, "little")  # mov ecx, Woerter
        schleife = len(b)                       # Ziel des Ruecksprungs
        b += bytes([0x41, 0x89, 0x12])          # mov [r10], edx
        b += bytes([0x49, 0x83, 0xC2, 0x04])    # add r10, 4
        b += bytes([0x83, 0xE9, 0x01])          # sub ecx, 1
        rueck = schleife - (len(b) + 2)
        assert rueck == -12, f"Band-Sprungweite {rueck} statt -12"
        b += bytes([0x75, rueck & 0xFF])        # jnz schleife
    # 3) Herzschlag — die Postkarte bleibt der erste Beweis; der Zauber
    #    steht zuletzt, damit eine halbfertige Nachricht nie als Brief gilt.
    b += bytes([0x48, 0x89, 0xF7])  # mov rdi, rsi
    b += bytes([0x48, 0xC7, 0x47, 0x08]) + (1).to_bytes(4, "little")
    b += bytes([0x48, 0xC7, 0x47, 0x10]) + (0).to_bytes(4, "little")
    b += bytes([0x48, 0xC7, 0x47, 0x18]) + (0).to_bytes(4, "little")
    b += bytes([0x48, 0xC7, 0x07]) + ZAUBER.to_bytes(4, "little")
    takt = len(b)
    b += bytes([0x48, 0xFF, 0x47, 0x20])  # inc qword [rdi+32]
    sprung = takt - (len(b) + 2)
    assert sprung == -6, "Takt-Sprungweite geaendert"
    b += bytes([0xEB, sprung & 0xFF])  # jmp takt
    b += bytes([0xF4])  # unerreichbarer Sicherheitsfall
    # 4) Palette als Echtheitsblock ans Ende, wortgerecht aufgefüllt.
    while len(b) % 4 != 0:
        b += bytes([0x90])  # nop-Auffüllung
    for wort in PALETTE:
        b += struct.pack("<I", wort)
    assert len(b) % 4 == 0 and b[-32:] == b"".join(
        struct.pack("<I", w) for w in PALETTE
    )
    return bytes(b)


def main() -> int:
    if len(sys.argv) != 2:
        print("Nutzung: mkguest.py GAST.BIN", file=sys.stderr)
        return 2
    binarbild = bau()
    with open(sys.argv[1], "wb") as quelle:
        quelle.write(binarbild)
    print(f"Demo-Gast: {len(binarbild)} Byte -> {sys.argv[1]}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
