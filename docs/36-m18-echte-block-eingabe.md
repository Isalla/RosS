# 36 — M18: Echte Block- & Eingabegeräte — AHCI + USB-HID (M10-3/4 in QEMU)

**Geöffnet 2026-12-26 — geplant, nach M17.** Zweite Tafel der QEMU-Gerätespur.
Baut auf der M17-Bindung auf und ersetzt zwei virtio-Konventionen durch **echte
PCI-Treiber**, beide in q35 emuliert und damit QEMU-abnehmbar (docs/25).

## Warum (die Lücke)

Heute liest Ross Btrfs **nur von virtio-blk/NVMe** und bekommt Eingabe **nur per
i8042**. Echte Maschinen liefern SATA-/NVMe-Basis über **AHCI** und Tastatur/Maus
über **xHCI/EHCI + HID-Boot-Protokoll**. Solange Ross nur die virtio-Bequemlichkeit
kennt, ist jeder reale Rechner ein Blindflug. QEMU stellt `ich9-ahci` und
`qemu-xhci`/`usb-kbd` bereit — genau diese Geräte.

## Grundlegende Entscheidung (festgelegt)

- **Pollend, ohne DMA-Abhängigkeit zuerst:** AHCI-Treiber pollt Command-Header/
  FIS/PRD (kein Interrupt nötig für die Abnahme); USB-HID nutzt das **Boot-
  Protokoll** (Bulk/Interrupt, kein voller USB-Stack).
- **Derselbe Inhalt, anderer Weg — Hash-Beweis:** Btrfs-Lesen von einer
  **AHCI-Disk** muss **dieselbe Datei auf denselben Hash** bringen wie der
  BlockIO-Pfad der Firmware auf derselben Scheibe (Gold gegen M13-Digest).
  Das ist der Ehrlichkeitsanker.
- **fail-closed:** AHCI-Port ohne Gerät / USB-Descriptor über Kappe ⇒ sauberer
  Abbruch, nie Überlauf (Muster M6-Tor F5).

## Die Arbeitspakete

| Paket | Inhalt | Abnahme | Stand |
|---|---|---|---|
| **M18-1** · **AHCI (M10-3)** | `ich9-ahci`-Treiber pollend (Command-Header, FIS, PRD-Liste); Btrfs-Lesen von AHCI-Disk | QEMU (zusätzlich eingefügter `ich9-ahci`): **Datei-Hash-Beweis** — dieselbe Datei über Ross' AHCI und den UEFI-BlockIO-Pfad ⇒ identischer SHA-256; fremder/leerer Port ⇒ fail-closed gemeldet | ✅ 2027-01-01 |
| **M18-2** · **USB-HID (M10-4)** | xHCI/EHCI + HID-Boot-Protokoll; Eingabe über `-device qemu-xhci -device usb-kbd`, nicht nur i8042 | QEMU: Terminal über **USB-Tastatur** bedienbar (Login-Passage tippt per usb-kbd); Eingabe-Descriptor mit harter Längen-Kappe; i8042 bleibt als Rückfall | ✅ 2027-01-01 |

## M18-1 — Abnahme (2027-01-01, grün)

**Was steht:** Crate [`rossahci`](../rossahci) (`no_std`,
`#![forbid(unsafe_code)]` — das ganze Crate; Registerzugriff, DMA-Rohstoff,
Seitenrahmen und Millisekunden-Uhr kommen durch eine einzige `Geraet`-Naht
von außen, die liegt im Kernel). Ross fährt GHC-Reset, Port-Engines und
IDENTIFY selbst und liest mit `READ DMA EXT` (LBA48) über eine PRD-Liste —
gepollt, ohne Interrupt, in harten Zeitbudgets. Gebunden wird über die
M17-Schleuse mit `TreiberKap::nach_progif("ahci", 0x01, 0x06, 0x01)`.
Datenblatt-Ersatz, weil kein freigegebenes ICH9-Datenblatt vorliegt: die
gespiegelten Quellen QEMU 10.0.13 (`hw/ide/ahci.c`, `hw/ide/core.c`) und
Linux `drivers/ata` (`libahci.c`, `libata-core.c`); jede Registerzahl und
jede Protokollzahl ist gegen sie verifiziert (Ablage
`.tmp/ross/m18/ahci/referenzen`).

**Beweis** (`scripts/ahci-qemu.sh`, drei Läufe): die Ross-Platte hängt an
einem zusätzlich eingefügten `ich9-ahci`, die ESP am q35-eigenen SATA.
Dieselbe Datei (`/login.wav`, 1,8 MiB — erzwingt Chunking über die
Befehlsgrenze von 256 Sektoren und den vollen GPT-/Plan-/Btrfs-Stapel)
liest der Gast einmal über den UEFI-BlockIO-Pfad (Firmware-Treiber) und
einmal über Ross' eigenen AHCI durch denselben Btrfs-Stapel. Anker ist die
**GPT-Platten-GUID**, nicht die Kapazität — zwei Bilder gleichen Zuschnitts
sind kapazitiv gleich, aber nie GUID-gleich:

```
AHCI: Firmware-Treiber von Ross' AHCI abgemeldet — kein Mitfahrer schreibt mehr in die Register.
AHCI-Controller (8086:2922): Ross' AHCI steht — Port 0, Scheibe "QEMU HARDDISK", 65536 Sektoren, Konformitaet 1.0.
AHCI-Beweis: /login.wav ueber BlockIO und Ross' AHCI — derselbe SHA-256 74b8415973c11f5e3c4fd5e80373216c5bbda4b6443799a4921c156b149bd3ac.
AHCI: Firmware-Treiber zurueckangebunden — der BlockIO-Weg ist wieder offen.
Login: anna (Admin) angemeldet.
```

Die Anmeldung nach dem Beweis läuft wieder über den BlockIO-Weg — die
Rückgabe des Controllers hat nichts kaputtgemacht. Die beiden Fail-closed-
Läufe (leerer Port / nur CD am Port) nennen ihren Grund und fahren den
Beweis nicht; der Boot läuft in beiden Fällen ohne Panik weiter:

```
AHCI-Controller (8086:2922): eigener Treiber gescheitert — KeinGeraet.
AHCI-Controller (8086:2922): eigener Treiber gescheitert — FremdeSignatur(3943956737).
AHCI-Beweis: kein AHCI-Laufwerk traegt die Fundplatte (GUID 524f53532d706c617474650000000000) — Beweis entfaellt.
```

**Vier Befunde, die erst echtes QEMU sichtbar machte** — der Mock war
jeweils grün, weil er nach demselben Irrtum gebaut war wie der Treiber;
keiner als „funktioniert jetzt einfach" abgetan:

1. **Unbekannter Befehl wird still abgebrochen.** `READ DMA EXT` ist
   Opcode **0x25**, nicht 0x34. QEMU brach das unbekannte Kommando ab und
   ließ falsche Bytes zurück — der Beweis meldete „keine GPT-Platte" auf
   heiler Scheibe. Der Mock decodiert jetzt nach QEMUs Befehlstabelle
   (`0x25`/`0x35`) und weist unbekannte Opcodes namentlich zurück.
2. **LBA48-Feldverteilung im Kommando-FIS.** libata (`ata_tf_to_fis`) legt
   LBA-Bits 24..27 in den oberen Halbbyte von Byte 7 und die oberen 28 Bits
   **um 28 geschoben** ab Byte 8 — nicht um 24, wie es auf den ersten Blick
   liegt. Unterhalb von 2²⁴ Sektoren sind beide Lesarten identisch; deshalb
   blieb der Fehler im Mock, bis die Verteilung zeile für zeile gespiegelt
   wurde.
3. **`PxSStatus` entscheidet, nicht `PxSIG`.** Ein leerer Port lässt in
   `PxSIG` einen Befehl FIS-Rest stehen (im Harness: `0xFFFF8201`) und galt
   als „fremde Signatur". libata (`ata_phys_link_offline`) klassifiziert
   nur Links mit DET-Feld (Bits 3:0) = 3. Seither: offline ⇒ `KeinGeraet`,
   online ⇒ Signaturklassifikation; der Mock liefert QEMUS wirkliche Werte
   (`0x113` besetzt / `0` leer).
4. **ATA-Texte sind wortweise little-endian.** Das Modell erschien als
   „EQUMH RADDSI"; Linux (`ata_id_c_string`) und EDK2 tauschen jedes
   Byte-Paar. Der Mock bettet sein IDENTIFY-Bild jetzt so ein wie QEMU
   (`padstr` + `put_le16`), damit der Treiber an der echten Form übt.

**§13-Tor, soweit M18-1 es trägt:** Punkt 1 (Hash-Identität gegen den
BlockIO-Pfad, Gold gegen `rosslib::sha`) ist durch die Beweiszeile erfüllt;
Punkt 2 (PRD-Eintragzahl und -längen hart an der Schlitztafel gekappt,
`checked_*` an Adressarithmetik), Punkt 3 (jedes Poll-Budget endet
namentlich: `ResetHaeltNicht`, `StartVerweigert`, `Zeitablauf(Ort)`,
`Bus`, `Ata` — kein Endlosloop, belegt durch die Abbruch-Prüfungen des
Mocks) und Punkt 4 (`#![forbid(unsafe_code)]` im ganzen Crate, `unsafe`
allein an der Kernel-Naht, keine Fremd-Crates; leerer und fremder Port
namentlich) sind im Lauf belegt.

## M18-2 — Abnahme (2027-01-01, grün)

**Was steht:** Crate [`rossusb`](../rossusb) (`no_std`,
`#![forbid(unsafe_code)]` — das ganze Crate; Registerzugriff und
Millisekunden-Uhr kommen durch die `Geraet`-Naht von außen, die liegt im
Kernel). Ross fährt HCRST, Ringe, Port-Reset und die Steuerübertragungen
selbst und nimmt die Tastatur im **HID-Boot-Protokoll** (Schnittstelle 0,
8-Byte-Bericht) in Betrieb. Gebunden wird allein über die M17-Schleuse mit
`TreiberKap::nach_progif("usb", 0x0c, 0x03, 0x30)` — der Kernel-Rückfall
(i8042/ConIn) bleibt unangetastet und wird nur aktiv, wenn Ross' Pfad
**namentlich** endet.

**Beweis** (`scripts/usbhid-qemu.sh`, kein i8042-Gerät angehängt):

```
USB-HID-Beweis: BESTANDEN — 6 sichtbare und 14 maskierte Anschlaege ueber Ross' xHCI.
```

Bindung durch Ross' Treiber (`USB-Tastatur (1b36:000d): Ross' xHCI steht`),
jeder Anschlag mit eigener Logzeile — im Namenfeld mit Zeichen, im
Kennwortfeld nur als Anschlag (das Kennwort taucht im Protokoll nirgends
auf), Anmeldung `Login: anna (Admin) angemeldet.` ausschließlich über den
eigenen Pfad, ohne `Ross' Pfad endet`.

**Drei Befunde, die erst dieser Lauf sichtbar machte** — jeder mit eigenem
Nachweis, keiner als „funktioniert jetzt einfach" abgetan:

1. **Firmware-Mitfahrer.** OVMF hatte den xHCI-Controller nicht freigegeben
   und schrieb beim Pollen in dieselben Register. Jetzt meldet Ross die
   Firmware vor `anschalten` per `disconnect_controller` ab (Gegenweg
   `firmware_zuruck`, wenn Ross' eigener Aufbau scheitert — der Rückfall
   verliert dann nichts); die Logzeile `USB: Firmware-Treiber von Ross' xHCI
   abgemeldet` belegt den Schritt.
2. **Ring-Umlauf (der eigentliche Treiberfehler).** `Ring::belegen()` lieferte
   beim Umlauf Stein 0 **und** ließ `naechster = 0` — der 17. Transfer legte
   also erneut Stein 0, während der Controller Stein 1 mit gekipptem
   Zyklus-Bit erwartete: stiller Tod nach genau einer Ring-Füllung (16 Steine),
   im QEMU-Trace als letzter Fetch auf `0x…1900` und danach nur
   Consumer-Pings sichtbar. Fix: `naechster = 1` im Umlaufzweig. Regressions-
   fang `mod ring_umlauf` in `rossusb/src/treiber.rs` (Consumer-Modell nach
   dem QEMU-Spiegel `xhci_ring_fetch`, denn der Mock prüfte die Consumer-Seite
   nie): ohne den Fix schlägt er bei „Schritt 16" fehl, mit Fix grün.
3. **Der blinde Takt des Beweises.** Der Tipp-Harness sendete Tasten im
   festen 60-ms-Takt und verlor damit genau den letzten Anschlag — der Beweis
   wäre mit einem Anschlag weniger durchgegangen, weil nur das Endergebnis
   gezählt wurde. `scripts/qmp-tippen.py` tippt jetzt **kausal**
   (`--serial` + `--pro-anschlag`): jeder Anschlag wartet auf seine
   Protokollzeile und bricht sonst mit dem Namen des Anschlags, der nie
   ankam.

**§13-Tor, soweit M18-2 es trägt:** Punkt 2 (harte Kappen an Deskriptor- und
Konfigurationslängen, `checked_*` an Adressarithmetik), Punkt 3 (alle Budgets
als Zeitüberschreitung mit benanntem Fehler, kein Endlosloop) und Punkt 4
(fail-closed, `unsafe` nur an der Geräte-Naht, keine Fremd-Crates) sind am
Lauf erfüllt; Punkt 1 trug M18-1 ein (siehe oben).

## Bezug zu Bestand und Toren

- Nutzt `rossblk` (GPT/Lesewege), `rossbtrfs` (Reader), M17-Bindung,
  `rossinstall::anmeldung`/Login-Pfad. **Keine** neue Grenze; tauscht nur den
  Transport unter bestehenden Leser-/Login-Grenzen.
- Nach M18 läuft Ross mit **echtem Block- und Eingabeweg** in QEMU — Schritt zu
  M19 und Vorbedingung für jeden Blank-Metal-Start später.

## §13-Tor (Audit vor Abnahme von M18)

1. **Hash-Identität:** AHCI-Lesepfad liefert bitgenau denselben Digest wie
   der UEFI-BlockIO-Pfad auf derselben Scheibe (kein „fast richtig");
   Gold gegen `rosslib::sha`.
2. **Descriptor-/PRD-Kappen:** jede gast-/gerätegesetzte Länge und Index hart
   begrenzt; `checked_*` an Adressarithmetik.
3. **Polling ohne Hängen:** Zeitüberschreitung/kein Gerät ⇒ sauberer Abbruch, kein Endlosloop,
   kein Panic.
4. **fail-closed** an beiden Geräten; **kein unsafe außer Geräte-Naht**, keine
   Fremd-Crates.

## Ein-Satz-Fassung

*M18 ersetzt zwei virtio-Bequemlichkeiten durch echte q35-Treiber — pollenden
AHCI-Datenträgerzugriff mit Hash-Identitäts-Beweis gegen den UEFI-BlockIO-Pfad
und USB-HID-Eingabe über xHCI/Boot-Protokoll — und macht Ross damit in QEMU für
echte Block- und Eingabegeräte blindflugfrei.*
