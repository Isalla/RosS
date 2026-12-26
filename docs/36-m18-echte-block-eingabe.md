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
| **M18-2** · **USB-HID (M10-4)** | xHCI/EHCI + HID-Boot-Protokoll; Eingabe über `-device qemu-xhci -device usb-kbd`, nicht nur i8042 | QEMU: Terminal über **USB-Tastatur** bedienbar (Login-Passage tippt per usb-kbd); Eingabe-Descriptor mit harter Längen-Kappe; i8042 bleibt als Rückfall | ⏳ |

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
