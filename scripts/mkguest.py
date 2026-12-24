#!/usr/bin/env python3
"""Ross-Demo-Gast (M6-1b, gemalt seit M6-2, tönt seit M6-3): flaches
64-Bit-Langmode-Binärbild.

Wie beim M4-Bild gilt: kein Fremdwerkzeug, kein Assembler — die Bytes sind
von Hand gesetzt und hier wörtlich dokumentiert. Der Gast läuft im
IA-32e-Modus (VM-Eintrag direkt ins 64-Bit, Entscheidung M6-0/docs/22),
empfängt die Fensterbasis des Postkastens in RDI und tut drei Dinge:

1. **Er malt** (M6-2): der Wirt legt die GPA des Bild-Fensters in die
   Schacht 5 (Offset 40) — die einzige Art, wie der Gast erfährt, wohin
   er malt (§23 V7: nur Fenster, die Ross ihm zeigt). Er füllt
   640×512 px in acht Querstreifen à 64 Zeilen; jede Streifenfarbe steht
   als Immediate im Code (8 BGRA-Worte, fest wie `rosshyp::post::PALETTE`
   und im Blob bei Offset 0x800 als Echtheitsblock wiederholt).
2. **Er tönt** (M6-3, docs/22 §M6-3): sein Geraet wohnt auf MMIO bei
   `GERAET_BASIS` (0xE000_0000) — die EPT laesst diese Stufe frei, jede
   Beruehrung steigt mit Grund 48 aus; Ross antwortet. Kein Geraet
   haengt an der Gnad der IO-Bitmap (die ist Wunsch, kein Recht).
   Er faehrt den Common-Cfg-Handschlag, traegt beide Split-Ringe ein,
   schickt einen `SET_PARAMS` ueber die controlq und **einen** txq-Brief
   mit der fest eingebauten Ton-Tabelle
   (9600 Proben à i16: 440 Hz Sinus bei 48 kHz = 200 ms). Ross
   verarbeitet jede Queue synchron im Ausstieg — der Gast liest die
   benutzte Liste danach durch Nachschlagen an und legt seine Belege in
   die Schächte 6–10 (Geraetemerkmal, ctrl-Wort, tx-Wort, Steuer-Antwort,
   Status-Ruecklesung). Kein einziges bedingtes Verzweigen: der
   Ton-Abschnitt ist gerade-linig, jede Beobachtung wird abgelegt statt
   verzweigt — was echt ist, beweist der Boot (LPIB im HDA).
3. **Er schlägt** (M6-1b): danach legt er den Herzschlag-Brief nieder
   und erhöht den Takt unaufhörlich (bis der Wirt ihn hebt).

Das Gast-Blatt hat acht Seiten (0x8000, die Kappe des Kernels):

    0x0000  Code (~1,3 KiB)
    0x0800  Palette-Echtheitsblock (32 Byte)
    0x1000  Ton-Tabelle (19 200 Byte i16 little endian, endet 0x5B00)
    0x5C00  controlq-Ringe, 0x5E00 Steuer-Brief/Antwort
    0x6000  txq-Ringe, 0x6200 Ton-Kopf/Status, Nullen bis 0x8000

Alle Geraet-Zugriffe sind 32-Bit-MMIO in moffs-Form: `67 A1 adr32`
liest nach EAX, `67 A3 adr32` schreibt EAX — Adresse ist die absolute
Zeile im Geraetefenster (`GERAET_BASIS + port - 0x6000`). Der Handler
im Hypervisor beantwortet jede Zeile groessengenau; darum fassen wir
je zwei 16-Bit-Felder zu EINEM Zugriff zusammen (queue_select+queue_size
bei 0x16, queue_enable+notify_off bei 0x1C). notify_off ist bei Ross die
Queue-Kennung (docs/22 §M6-3): controlq → 0, txq → 1.

Ring-Layouts (Norm, so auch `rosshyp::ton`): Beschreibungen
{addr u64 @0, len u32 @8, flags u16 @12, next u16 @14}, Avail
{flags @0, idx u16 @2, ring u16 @4…}, Used {flags @0, idx u16 @2,
Einträge {id u32, len u32} @4…}. Die Steuer-Antwort ist 12 Byte:
{code u32, status u32, grund u32}.

Die Schacht-Nummern sind der Vertrag aus `rosshyp/src/post.rs`:
0=Zauber, 1=Art, 2=FELD1, 3=FELD2, 4=TAKT, 5=GASTBILD, 6=TON_KENNUNG,
7=TON_CTRL, 8=TON_TX, 9=TON_ANTWORT, 10=TON_STATUS — je 8 Byte.
Schacht 3 (Offset 24) dient dem Ton-Abschnitt als Kratzraum.
"""
import math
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

# ——— Das Gast-Blatt (M6-3): acht Seiten, fest vertaut ————————
BLOB_GROESSE = 0x8000        # 8 Seiten, die Kappe des Gast-Blatts
PALETTE_AB = 0x800           # Echtheitsblock nach dem Code
TON_AB = 0x1000              # die Sinus-Tabelle (i16 little endian)
# Der Ton: 200 ms bei 48 kHz, eine Sinus-Frequenz, Amplitude 12000.
PROBEN, RATE, FREQUENZ, AMPLITUDE = 9600, 48000, 440, 12000
TON_BYTE = PROBEN * 2        # 19 200 Byte
# Ringe und Briefpuffer (Seiten 5–6; der Rest bis 0x8000 bleibt Null).
C_DESC, C_AVAIL, C_USED = 0x5C00, 0x5D00, 0x5D80
C_REQ, C_RSP = 0x5E00, 0x5E80
T_DESC, T_AVAIL, T_USED = 0x6000, 0x6100, 0x6180
T_HDR, T_STATUS = 0x6200, 0x6240

# ——— Die Tore des virtio-Sound-Geräts (docs/22 §M6-3) ————————
# MMIO-Fenster statt E/A: das Geraet soll nicht an der Gnad der
# IO-Bitmap haengen (Wunsch, kein Recht) — die EPT laesst dieses
# Fenster frei, jede Beruehrung ist ein Ausstieg Grund 48.
GERAET_BASIS = 0xE000_0000
COMMON, NOTIFY = GERAET_BASIS, GERAET_BASIS + 0x100
PCM_SET_PARAMS = 0x0101
# Common-Cfg-Versatz (Norm §4.1.4.3).
CFG_FEATURE_SELECT, CFG_FEATURE = 0x00, 0x04
CFG_DRIVER_SELECT, CFG_DRIVER = 0x08, 0x0C
CFG_STATUS, CFG_QSELECT = 0x14, 0x16
CFG_QENABLE = 0x1C
CFG_QDESC, CFG_QAVAIL, CFG_QUSED = 0x20, 0x28, 0x30
CFG_RESET = 0x40
ST_ACK_DRIVER, ST_DRIVER = 0x01, 0x02
ST_ACK_FEATURES, ST_DRIVER_OK = 0x04, 0x08
F_READ, F_WRITE, F_NAECHST = 1, 2, 8

# Fenster-Schächte als Offsets (Schacht × 8).
AB_KRATZ = 24              # Schacht 3 (FELD2): flüchtiger Kratzraum
AB_KENNUNG, AB_CTRL = 48, 56      # Schächte 6 und 7
AB_TX, AB_ANTWORT, AB_STATUS = 64, 72, 80  # Schächte 8, 9, 10


class Blob:
    """Baut den Code byteweise; jede Folge ist einzeln verifiziert."""

    def __init__(self) -> None:
        self.b = bytearray()
        self.io_ein = 0
        self.io_aus = 0

    # ——— Grundformen ———————————————————————————————————————————————

    def mov_eax(self, wert: int) -> None:  # B8+rd imm32 — 5 Byte
        self.b += bytes([0xB8]) + struct.pack("<I", wert)

    def mov_ecx(self, wert: int) -> None:  # B9 imm32 — 5 Byte
        self.b += bytes([0xB9]) + struct.pack("<I", wert)

    def mov_edx(self, wert: int) -> None:  # BA imm32 — 5 Byte
        self.b += bytes([0xBA]) + struct.pack("<I", wert)

    def mov_edi(self, wert: int) -> None:  # BF imm32 — 5 Byte
        self.b += bytes([0xBF]) + struct.pack("<I", wert)

    def mov_moffs_aus(self, adr: int) -> None:  # 67 A3 adr32 — 6 Byte
        # `mov [adr], eax`: Adresse groessenseitig 32 Bit (67-Praefix),
        # Operand 32 Bit — EAX ist die einzige Quelle, kein Decodieren.
        self.b += bytes([0x67, 0xA3]) + struct.pack("<I", adr)
        self.io_aus += 1

    def mov_moffs_ein(self, adr: int) -> None:  # 67 A1 adr32 — 6 Byte
        # `mov eax, [adr]`: die Gegenseite; die CPU loescht die oberen
        # 32 Bit von RAX selbst (Leseregeln).
        self.b += bytes([0x67, 0xA1]) + struct.pack("<I", adr)
        self.io_ein += 1

    def store(self, ab: int) -> None:  # mov [rsi+ab], eax — 3/6 Byte
        if ab < 128:
            self.b += bytes([0x89, 0x46, ab])
        else:
            self.b += bytes([0x89, 0x86]) + struct.pack("<I", ab)

    def shl_eax(self, n: int) -> None:  # C1 /4 ib — 3 Byte
        self.b += bytes([0xC1, 0xE0, n])

    def mov_eax_ecx(self) -> None:  # 89 C8 — 2 Byte
        self.b += bytes([0x89, 0xC8])

    def or_ecx_eax(self) -> None:  # 09 C1 — 2 Byte
        self.b += bytes([0x09, 0xC1])

    def strd(self, wert: int) -> None:  # mov [rdi], imm32 — 6 Byte
        self.b += bytes([0xC7, 0x07]) + struct.pack("<I", wert)

    def strd_ab(self, ab: int, wert: int) -> None:  # mov [rdi+ab], imm32
        assert 0 < ab < 128
        self.b += bytes([0xC7, 0x47, ab]) + struct.pack("<I", wert)

    def strw_ab(self, ab: int, wert: int) -> None:  # mov word [rdi+ab], imm16
        # Ross' Orakel gilt nur 32-Bit-Formen — wir fassen je zwei
        # 16-Bit-Felder zu EINEM 4-Byte-Schrieb zusammen (Seiten sind
        # nullinitialisiert, das zweite Feld bleibt, wie es gesetzt ist).
        raise NotImplementedError  # aus Drang nach 0x66-Präfixen verbannt

    def strd_ab_pair(self, ab: int, niedrig: int, hoch: int) -> None:
        """Zwei 16-Bit-Felder bei ab und ab+2 mit einem 4-Byte-Schrieb."""
        self.strd_ab(ab, niedrig | (hoch << 16))

    # ——— Ein/Aus-Makros —————————————————————————————————————————————

    def pio_aus(self, adr: int, wert: int) -> None:
        """Ein einzelner MMIO-Schrieb: Wert in EAX, Zeile fest in der Instruktion."""
        self.mov_eax(wert)
        self.mov_moffs_aus(adr)

    def common_aus(self, versatz: int, wert: int) -> None:
        self.pio_aus(COMMON + versatz, wert)

    def common_ein(self, versatz: int) -> None:
        """Eine MMIO-Lesung aus Common-Cfg — das Ergebnis liegt in EAX."""
        self.mov_moffs_ein(COMMON + versatz)

    def common_ein_in_feld(self, versatz: int, ab: int) -> None:
        """Eine Common-Cfg-Eingabe, unmittelbar in ein Fensterfeld gelegt."""
        self.common_ein(versatz)
        self.store(ab)

    # ——— Die benutzte Liste ablesen und zum Schacht-Wort fassen ——————
    # Ross hält die Queue synchron: nach dem Notify liegt das benutzte
    # Wort schon in `used`. Die used-Adresse steht in keiner Gast-
    # Variablen — wir holen sie jedes Mal neu per `in` (0x6030), legen
    # sie in den Kratzraum und lesen überEDI: idx (+2, untere 16 Bit),
    # id (+4), len (+8). Das Ergebnis `idx | id<<16 | len_low<<48`
    # wandert in den angegebenen Schacht.

    def used_wort(self, ab: int) -> None:
        used_adr = COMMON + CFG_QUSED  # niedere Adresse-Hälfte des used-Rings
        # 1) used.idx (untere 16 Bit vom Wort bei +2).
        self.mov_moffs_ein(used_adr)
        self.store(AB_KRATZ)
        self.b += bytes([0x8B, 0x7E, AB_KRATZ])       # mov edi, [rsi+24]
        self.b += bytes([0x8B, 0x4F, 0x02])           # mov ecx, [rdi+2]
        self.b += bytes([0x81, 0xE4]) + struct.pack("<I", 0xFFFF)  # and ecx,0xFFFF
        # 2) id des benutzten Eintrags (+4) → Bits 16..47.
        self.mov_moffs_ein(used_adr)
        self.store(AB_KRATZ)
        self.b += bytes([0x8B, 0x7E, AB_KRATZ])       # mov edi, [rsi+24]
        self.b += bytes([0x8B, 0x47, 0x04])           # mov eax, [rdi+4]
        self.shl_eax(16)
        self.or_ecx_eax()
        # 3) len (+8) → Bits 48..63 (niederes Wort; < 65536 hier).
        self.mov_moffs_ein(used_adr)
        self.store(AB_KRATZ)
        self.b += bytes([0x8B, 0x7E, AB_KRATZ])       # mov edi, [rsi+24]
        self.b += bytes([0x8B, 0x47, 0x08])           # mov eax, [rdi+8]
        self.shl_eax(48)
        self.or_ecx_eax()
        self.mov_eax_ecx()
        self.store(ab)

    # ——— Der Ton-Abschnitt (M6-3) ————————————————————————————————————

    def ton(self) -> None:
        # 1) Geraetemerkmal: die erste echte Antwort des Geraets —
        #    device_feature-Bank 0. Schacht 6 traegt, was das Geraet
        #    wirklich meldet (kein Selbstbekenntnis des Blobs).
        self.common_aus(CFG_FEATURE_SELECT, 0)
        self.common_ein(CFG_FEATURE)
        self.store(AB_KENNUNG)

        # 2) Reset und der Common-Cfg-Handschlag — gerade-linig.
        self.pio_aus(COMMON + CFG_RESET, 0)
        self.common_aus(CFG_FEATURE_SELECT, 0)
        self.common_aus(CFG_FEATURE, 0)    # niedrige Bits bestätigt (leer)
        self.common_aus(CFG_DRIVER_SELECT, 0)
        self.common_aus(CFG_DRIVER, 0x0000_1234)  # Treiber-Version
        self.common_aus(CFG_STATUS, ST_ACK_DRIVER | ST_ACK_FEATURES | ST_DRIVER)
        self.common_aus(CFG_STATUS, ST_ACK_DRIVER | ST_ACK_FEATURES | ST_DRIVER
                        | ST_DRIVER_OK)

        # 3) controlq: erst die Wahl (Kappe 8), dann die Ringe, dann
        #    scharf (notify_off = 0). Die Reihenfolge ist Pflicht: der
        #    Handler legt jeden Zeiger auf die WAHL, nicht auf eine
        #    selbsterklaerte Schlange — wer zuerst schreibt, fuellt die
        #    falsche Queue.
        self.common_aus(CFG_QSELECT, 0 | (8 << 16))   # Queue 0, Kappe 8
        self.common_aus(CFG_QDESC + 0, C_DESC)
        self.common_aus(CFG_QDESC + 4, 0)
        self.common_aus(CFG_QAVAIL + 0, C_AVAIL)
        self.common_aus(CFG_QAVAIL + 4, 0)
        self.common_aus(CFG_QUSED + 0, C_USED)
        self.common_aus(CFG_QUSED + 4, 0)
        self.common_aus(CFG_QENABLE, 1 | (0 << 16))   # enable, notify 0

        # 4) Der Steuer-Brief (virtio_snd_ctrl_command, 20 Byte Nutzstoff):
        #      code@0  stream@4  kan@8  str@9  rate@10  format@14  count@18
        # Die Norm-Offsets sind nicht alle 4-geteilt — jedes Feld bekommt
        # seinen eigenen lageechten 4-Byte-Schrieb (Handler ist byte-genau).
        self.mov_edi(C_REQ)
        self.strd(PCM_SET_PARAMS)                     # code = SET_PARAMS
        self.strd_ab(4, 0)                            # stream_id = 0
        self.strd_ab(8, 0x0000_0101)                  # 1 Kanal, 1 Stream
        self.strd_ab(10, RATE)                        # 48 000 Hz
        self.strd_ab(14, 5)                           # Format 5 = S16_LE
        self.strd_ab(18, 8)                           # Count = PCM-Stream
        # Avail: idx @2 = 1 (ein Brief), ring[0] @4 = 0 (Kette 0) — EIN
        # 4-Byte-Schrieb (keine 0x66-Präfixe: das Orakel gilt nur 32-Bit).
        self.mov_edi(C_AVAIL)
        self.strd_ab_pair(2, 1, 0)
        # Beschreibung 0: addr = C_REQ, len = 20, Flags READ, kein NEXT.
        self.mov_edi(C_DESC)
        self.strd(C_REQ)
        self.strd_ab(4, 0)
        self.strd_ab(8, 20)
        self.strd_ab_pair(12, F_READ, 0)
        self.pio_aus(NOTIFY + 0, 0)                   # controlq benachrichtigen
        self.used_wort(AB_CTRL)                       # ctrl-Wort ins Fenster

        # 5) txq: erst die Wahl (Queue 1, Kappe 8), dann die Ringe,
        #    dann scharf (notify_off = 1) — dieselbe Pflicht wie bei 3).
        self.common_aus(CFG_QSELECT, 1 | (8 << 16))   # Queue 1, Kappe 8
        self.common_aus(CFG_QDESC + 0, T_DESC)
        self.common_aus(CFG_QDESC + 4, 0)
        self.common_aus(CFG_QAVAIL + 0, T_AVAIL)
        self.common_aus(CFG_QAVAIL + 4, 0)
        self.common_aus(CFG_QUSED + 0, T_USED)
        self.common_aus(CFG_QUSED + 4, 0)
        self.common_aus(CFG_QENABLE, 1 | (1 << 16))   # enable, notify 1
        # Avail: ein Brief, Kette beginnt bei Beschreibung 0.
        self.mov_edi(T_AVAIL)
        self.strd_ab_pair(2, 1, 0)
        # Drei Beschreibungen: Kopf (12 B, READ|NEXT → 1), Ton-Tabelle
        # (19 200 B, READ|NEXT → 2), Status (4 B, WRITE, Ketten-Ende).
        # Der Ton-Kopf selbst bleibt Null (Seite 6 ist nullinitialisiert).
        self.mov_edi(T_DESC)
        self.strd(T_HDR)                              # desc[0].addr
        self.strd_ab(4, 0)
        self.strd_ab(8, 12)                           # desc[0].len
        self.strd_ab_pair(12, F_READ | F_NAECHST, 1)  # desc[0].flags/next
        self.strd_ab(16, TON_AB)                      # desc[1].addr
        self.strd_ab(20, 0)
        self.strd_ab(24, TON_BYTE)                    # desc[1].len
        self.strd_ab_pair(28, F_READ | F_NAECHST, 2)  # desc[1].flags/next
        self.strd_ab(32, T_STATUS)                    # desc[2].addr
        self.strd_ab(36, 0)
        self.strd_ab(40, 4)                           # desc[2].len
        self.strd_ab_pair(44, F_WRITE, 0)             # desc[2].flags (Ende)
        self.pio_aus(NOTIFY + 4, 1)                   # txq benachrichtigen
        self.used_wort(AB_TX)                         # tx-Wort ins Fenster

        # 6) Die Steuer-Antwort (12 Byte bei C_RSP): code(4) status(4)
        #    grund(4) — wir legen `code | status<<32` in Schacht 9.
        self.mov_edi(C_RSP)
        self.b += bytes([0x8B, 0x0F])                 # mov ecx, [rdi]  = code
        self.b += bytes([0x8B, 0x47, 0x04])           # mov eax, [rdi+4] = status
        self.shl_eax(32)
        self.or_ecx_eax()
        self.mov_eax_ecx()
        self.store(AB_ANTWORT)

        # 7) Geräte-Status nach dem Handshake rücklesen (Beleg in Schacht 10).
        self.common_ein_in_feld(CFG_STATUS, AB_STATUS)

    # ——— Malen und Herzschlag ————————————————————————————————————————

    def malen(self) -> None:
        self.b += bytes([0x48, 0x89, 0xFE])           # mov rsi, rdi
        self.b += bytes([0x4C, 0x8B, 0x56, BILD_SCHACHT_OFFSET])  # mov r10,[rsi+40]
        pixels = BREITE * (HOEHE // STREIFEN)         # 4096 px je Streifen
        for farbe in PALETTE:
            self.mov_edx(farbe)                       # edx = Farbwort
            self.mov_ecx(pixels)                      # Zähler
            anfang = len(self.b)
            self.b += bytes([0x41, 0x89, 0x12])       # mov [r10], edx
            self.b += bytes([0x49, 0x83, 0xC2, 0x04])  # add r10, 4
            self.b += bytes([0x83, 0xE9, 0x01])       # sub ecx, 1
            rueck = -(len(self.b) - anfang + 2)
            self.b += bytes([0x75, rueck & 0xFF])     # jne schleife

    def herzschlag(self) -> None:
        self.b += bytes([0x48, 0x89, 0xF7])           # mov rdi, rsi
        self.b += bytes([0x48, 0xC7, 0x47, 0x08, 1, 0, 0, 0])  # ART = Herz
        self.b += bytes([0x48, 0xC7, 0x07]) + struct.pack("<I", ZAUBER)
        takt = len(self.b)
        self.b += bytes([0x48, 0xFF, 0x47, 0x20])     # inc qword [rdi+32]
        rueck = -(len(self.b) - takt + 2)
        self.b += bytes([0xEB, rueck & 0xFF])         # jmp takt
        self.b += bytes([0xF4])                       # hlt (unerreicht)


def ton_tabelle() -> bytes:
    """9600 Proben: Sinus 440 Hz bei 48 kHz, Amplitude 12 000, i16 LE."""
    proben = [
        int(round(AMPLITUDE * math.sin(2 * math.pi * FREQUENZ * n / RATE)))
        for n in range(PROBEN)
    ]
    return b"".join(struct.pack("<h", p) for p in proben)


def build_blob() -> bytes:
    g = Blob()
    g.malen()
    g.ton()
    g.herzschlag()
    assert len(g.b) < PALETTE_AB, f"Code zu lang: {len(g.b)}"
    blob = bytearray(BLOB_GROESSE)
    blob[0:len(g.b)] = g.b
    for k, farbe in enumerate(PALETTE):
        blob[PALETTE_AB + 4 * k: PALETTE_AB + 4 * k + 4] = struct.pack("<I", farbe)
    ton = ton_tabelle()
    assert len(ton) == TON_BYTE
    assert TON_AB + TON_BYTE <= C_DESC, "Ton-Tabelle läuft in die Ringe"
    blob[TON_AB:TON_AB + TON_BYTE] = ton
    return bytes(blob)


def bau() -> bytes:
    """Alter Name für `build_blob` — `mkbtrfs.py` webt so das Gast-Bild ein."""
    return build_blob()


if __name__ == "__main__":
    if len(sys.argv) != 2:
        print("Nutzung: mkguest.py GAST.BIN", file=sys.stderr)
        sys.exit(1)
    blob = build_blob()
    with open(sys.argv[1], "wb") as f:
        f.write(blob)
    g = Blob()
    g.malen()
    g.ton()
    print(f"Gast geschrieben: {len(blob)} Byte "
          f"(Code {len(g.b)}, io ein/aus {g.io_ein}/{g.io_aus})")
