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
  bestehende virtio-Pfad (Gold gegen M13-Digest). Das ist der Ehrlichkeitsanker.
- **fail-closed:** AHCI-Port ohne Gerät / USB-Descriptor über Kappe ⇒ sauberer
  Abbruch, nie Überlauf (Muster M6-Tor F5).

## Die Arbeitspakete

| Paket | Inhalt | Abnahme | Stand |
|---|---|---|---|
| **M18-1** · **AHCI (M10-3)** | `ich9-ahci`-Treiber pollend (Command-Header, FIS, PRD-Liste); Btrfs-Lesen von AHCI-Disk | QEMU (`-drive if=ide,if=ahci`/ich9-ahci): **Datei-Hash-Beweis** gegen dieselbe Datei wie virtio ⇒ identischer SHA-256; fremder/leerer Port ⇒ fail-closed gemeldet | ⏳ |
| **M18-2** · **USB-HID (M10-4)** | xHCI/EHCI + HID-Boot-Protokoll; Eingabe über `-device qemu-xhci -device usb-kbd`, nicht nur i8042 | QEMU: Terminal über **USB-Tastatur** bedienbar (Login-Passage tippt per usb-kbd); Eingabe-Descriptor mit harter Längen-Kappe; i8042 bleibt als Rückfall | ✅ 2027-01-01 |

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
Lauf erfüllt; Punkt 1 gehört zu M18-1.

## Bezug zu Bestand und Toren

- Nutzt `rossblk` (GPT/Lesewege), `rossbtrfs` (Reader), M17-Bindung,
  `rossinstall::anmeldung`/Login-Pfad. **Keine** neue Grenze; tauscht nur den
  Transport unter bestehenden Leser-/Login-Grenzen.
- Nach M18 läuft Ross mit **echtem Block- und Eingabeweg** in QEMU — Schritt zu
  M19 und Vorbedingung für jeden Blank-Metal-Start später.

## §13-Tor (Audit vor Abnahme von M18)

1. **Hash-Identität:** AHCI-Lesepfad liefert bitgenau denselben Digest wie
   virtio (kein „fast richtig"); Gold gegen `rosslib::sha`.
2. **Descriptor-/PRD-Kappen:** jede gast-/gerätegesetzte Länge und Index hart
   begrenzt; `checked_*` an Adressarithmetik.
3. **Polling ohne Hängen:** Zeitüberschreitung/kein Gerät ⇒ sauberer Abbruch, kein Endlosloop,
   kein Panic.
4. **fail-closed** an beiden Geräten; **kein unsafe außer Geräte-Naht**, keine
   Fremd-Crates.

## Ein-Satz-Fassung

*M18 ersetzt zwei virtio-Bequemlichkeiten durch echte q35-Treiber — pollenden
AHCI-Datenträgerzugriff mit Hash-Identitäts-Beweis gegen den virtio-Pfad und
USB-HID-Eingabe über xHCI/Boot-Protokoll — und macht Ross damit in QEMU für
echte Block- und Eingabegeräte blindflugfrei.*
