#!/usr/bin/env python3
"""Ross-Demo-Gast (M6-1b): flaches 64-Bit-Langmode-Binärbild, eigener Zweitbau.

Wie beim M4-Bild gilt: kein Fremdwerkzeug, kein Assembler — die Bytes sind
von Hand gesetzt und hier wörtlich dokumentiert. Der Gast läuft im
IA-32e-Modus (VM-Eintrag direkt ins 64-Bit, Entscheidung M6-0/docs/22),
empfängt die Fensterbasis des Postkastens in RDI und legt genau einen
Brief nieder, dessen Herzschlag-Zähler er unaufhörlich erhöht:

    mov qword [rdi+8],  1      ART  = Herz        (48 C7 47 08 01*4)
    mov qword [rdi+16], 0      FELD1              (48 C7 47 10 00*4)
    mov qword [rdi+24], 0      FELD2              (48 C7 47 18 00*4)
    mov qword [rdi], 0x48534F52  ZAUBER zuletzt   (48 C7 07 52 4F 53 48)
  loop:
    inc qword [rdi+32]         TAKT++             (48 FF 47 20)
    jmp loop                                     (EB FA, -6)
    hlt                        (unerreicht; F4)

Die Schacht-Nummern sind der Vertrag aus `rosshyp/src/post.rs`:
0=Zauber, 1=Art, 2/FELD1, 3/FELD2, 4=Takt — je 8 Byte, daher Offset 32.
Der Zauber steht zuletzt: solange die Nachricht halbfertig ist, hebt
Ross `Leere` und nie ein halbes Wort. Der Wirt liest den Takt zwischen
zwei Preemption-Ausgängen — wächst er, schlägt der Gast.
"""
import sys

# Der Wortlaut des Vertrags (rosshyp/src/post.rs).
ZAUBER = 0x4853_4F52


def bau() -> bytes:
    b = bytearray()
    # ART = Herz (1), FELD1 = 0, FELD2 = 0 — zuerst der Rumpf der Botschaft.
    b += bytes([0x48, 0xC7, 0x47, 0x08]) + (1).to_bytes(4, "little")
    b += bytes([0x48, 0xC7, 0x47, 0x10]) + (0).to_bytes(4, "little")
    b += bytes([0x48, 0xC7, 0x47, 0x18]) + (0).to_bytes(4, "little")
    # ZAUBER zuletzt: erst damit erklärt der Gast den Brief als fertig.
    b += bytes([0x48, 0xC7, 0x07]) + ZAUBER.to_bytes(4, "little")
    # loop: inc qword [rdi+32] (Takt-Schacht), dann sechs Byte zurück.
    schleife = len(b)
    b += bytes([0x48, 0xFF, 0x47, 0x20, 0xEB])
    sprung = schleife - len(b) - 1
    assert -128 <= sprung < 128, "Sprungweite geaendert"
    b += sprung.to_bytes(1, "little", signed=True)
    # Unerreichter Sicherheitsfall: hlt (der Wirt faengt ihn als Aus).
    b += bytes([0xF4])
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
