# 41 — M22: Glasfaser — 82599ES (ixgbe) per VFIO-Durchreichung

**Geöffnet 2026-12-30 — Auftrag des Autors.** Grund: „da Glasfaser zum neuen
Standard wird, sind Treiber für solche Anschlüsse ein Plus für Ross." Die
Mechanik-Regeln der V2-Spur (docs/25) gelten weiter: Bindung nur nach
genannten IDs, fail-closed, jeder Fehlweg benannt, nichts ungeprüft geglaubt.

## Das Gerät — gemessen, nicht geraten (§17)

Erster Blech-Korpus eingetroffen (docs/40 §5): **`wz`**, Ablage
`~/Projekt/.share/ross/blech-sammler/blech-wz-20261230-0529`
(SHA256SUMS sichern jeden Posten; `fehlwege.txt` leer — jeder Posten gelang).

| Fakt | Wert (aus dem Korpus) |
|---|---|
| Karte | Intel **82599ES** 10-Gigabit SFI/SFP+, **zwei Ports** |
| Kennung | Vendor `0x8086`, Device **`0x10FB`**, Revision `01` |
| BARs je Port | BAR0 **128 KiB MMIO (64-bit)** — Registerseite; BAR2 I/O (deaktiviert); BAR4 16 KiB MMIO |
| Host | `wz` — i3-N305, UEFI-Boot ja, **DMAR-Tafel vorhanden (136 B)** — IOMMU ist da, Durchreichung möglich |
| Weiteres Netz an `wz` | I226-V `0x125C` rev 04 (×2), Wi-Fi `0x272B` — *nicht* Zielthises Pakets |

Der 82599 ist die **ixgbe-Familie** — Registerlayout, Descriptor-Format und
PHY-Zugriff sind grundverschieden vom e1000 (docs/09). Ross' Netzschicht ist
deshalb seit je auf einer `Geraet`-Naht (kein UEFI, kein PCI im Treiber): Der
10G-Treiber wird ein **zweiter Treiberkern im selben Crate**, so wie NVMe und
AHCI zwei Treiber unter einer Blockebene sind.

## Warum nicht einfach QEMU

QEMU emuliert **keinen 82599** (Modelle: e1000/e1000e/igb=82576/vmxnet3/virtio).
Darum gilt für dieses Paket eine bewusst geänderte Beweisregel, die hier
ausdrücklich steht: **die Logik-Beweise laufen gegen einen datenblatt-treuen
Mock (Host), die Silizium-Abnahme läuft gegen echtes Blech per
VFIO-Durchreichung.** Auf `wz` ist der Autor das Blech: Die Karte wird beim
nächsten Neustart des Build-Gastes durchgereicht; der Ross-Harness in der VM
startet sie dann mit `-device vfio-pci,host=…` — Ross spricht **echte
Silizium-Register**, der Entwicklungs-Loop bleibt aber wie gewohnt (Seriellog,
Neustart, Screenshots).

## Arbeitspakete

| Paket | Ergebnis | Abnahme |
|---|---|---|
| **M22-0** Host-Kern | `rossnet::neun_zehn` (ixgbe-Logik, `no_std`): Register-Offset-Tabelle, Reset-/Init-Folge, Ring-Anlage (eine TX-/RX-Schlange zuerst, Legacy-Deskriptoren 16 B), Link-Prüfung — **jede Zahl dreifach verifiziert** (Intel 82599-Datenblatt, QEMU-`hw/net`-Nachbarixgbe, Linux `ixgbe`), an der Mock-Naht gepinnt wie bei e1000/NVMe/AHCI | Host-Goldproben: Init-Reihenfolge, Descriptor-Bits, **Link-Absage benannt** (fail-closed ohne PHY), Grenzen/Kappen geprüft; `cargo test` + clippy + fmt |
| **M22-1** Naht + Bindung | `ahci`-Muster wiederholt: Fähigkeits-Zeile `netz nach_ids(0x8086, 0x10FB)` **erst mit lebendem Code**; PciIo-MMIO-Adapter (BAR0, 128-KiB-Kappe); Start über `schleusse("netz", …)` | QEMU-Standardläufe bleiben GRÜN (andere Netze binden weiter); erlaubter Fall ohne Blech: fremdes/leeres Gerät ⇒ benannte Absage |
| **M22-2** vfio-Inbetriebnahme | Harness `scripts/glasfaser-qemu.sh`: `-device vfio-pci,…`; Inventar zeigt die Karte, Treiber erreicht BAR0, **MAC-RAL gelesen**, Reset-Folge am echten Silizium nachgewiesen; Vorbereitungs-Schritt in der VM: Gerät an `vfio-pci` binden (Sonst belegt es der Gast-Linux-Treiber `ixgbe`) | Seriellog: Bindungszeile, MAC-Wert, Reset quittiert; kein Link ⇒ benannte Absage, kein Abort |
| **M22-3** Pakete über Glas | RX/TX-Ring am echten Port; Link-Up gegen Linkpartner (der zweite Port derselben Karte per Kurzhantel/DAC, oder Switch); Datagramm sendet und holt antwortendes Paket | Beweis im Log: MAC-Filter, Link-Status, gesendetes/empfangenes Paket mit Längen-Deckel; Abnahme durch den Autor am Blech |
| **M22-4** Netz-Dienst am 10G | der Netzdienst (M4) fährt wahlweise auf `net10g` — eine Zeile im Journal nennt den Treiber beim Namen | `net status` zeigt `net10g`; Regression: e1000/virtio-Pfade unverändert GRÜN |

**Reihenfolge:** M22-0 braucht kein Blech und beginnt sofort. M22-2/3 kommen
nach dem nächsten Neustart des Build-Gastes (Durchreichung). **Tor (§13):**
Registerzahlen nur aus verifizierter Quelle; jeder Pfad ohne Medium/Link ist
eine benannte Absage; Bus-Master wird nie ungeprüft gesetzt.

## Was dieses Paket NICHT ist

- **Kein** voller USB-/PCIe-Stack, keine SR-IOV-VFs, keine Unterbrecher
  (pollend wie alles in Ross), kein Flow-Control/Ausverhandlung in Stufe 1.
- **Kein** IOMMU-Treiber — die DMAR-Tafel auf `wz` beweist nur die
  Durchreichungs-Fähigkeit; IOMMU-Härtung bleibt M19 (docs/37).
- **Kein** I226-V und kein Wi-Fi — andere Chips, je eigene Pakete, wenn ein
  Auftrag sie will.
