# Spur B / V2 — Echte Hardware: Arbeitspakete (M10 + M11)

Ziel aus docs/00 §11 und §13: **RosS vom QEMU-Zwinger auf echte Maschine
bringen.** Heute sind die Treiber als *virtio-Nachbauten fest einkompiliert*
(Anzeige, Disk, Netz, Ton laufen nur gegen die QEMU-Geräte). Diese Spur führt
ein **lauffähiges Geräte-Modell** ein — Treiber binden zur Bootzeit nach
PCI-/ACPI-IDs an echte Hardware — und ersetzt damit die Compile-time-Annahme.
Das ist der V2-Kern: echte Onboard-Soundkarte (§13, docs/24-Nachforderung) und
natives Gaming (Vulkan), damit RosS auf einem echten AMD-Rechner läuft.

## Der Stand, ehrlich benannt

- **Fest verdrahtete Geräte.** `rossgpu`/`rossdisplay`, `rossnvme`/`rossblk`,
  `rossnet`, `rossaudio`/`rosshda` kennen je *ein* virtio-/HDA-Gerät an
  festen Adressen. Es gibt **keine PCI-Enumeration und kein ACPI-Parsing** —
  nichts, das zur Bootzeit fragt „welche Geräte sitzen wirklich im Slot?".
- **`rossgpu` ist ein Gerätetreiber, kein Sammelbehälter.** `rossgpu` heute =
  der **Bochs-VBE-Anzeigetreiber** (M5-1, `docs/21`) für QEMU `bochs-display`/
  std-VGA — ein *Gerät*, nicht „alle Grafikkarten". Echte GPU-Hardware erhält
  **eigene, hersteller-getrennte Treiber** (unten §14a), gebaut auf demselben
  Bindungs-Mechanismus (M10-2), nicht in `rossgpu` hinein.
- **Eindrähtiger, kooperativer Loop.** Der Kernel ist ein UEFI-Loop ohne
  preemption-fähigen Scheduler (§11 nennt SMP/Preemption als Vision). Viele
  echte Geräte (AHCI-Befehls-Completion, USB-Transfers) lassen sich **pollend**
  betreiben — so bleibt M10 ohne Scheduler-Bau machbar; Interrupt-getriebene
 wege sind, wo nötig, ein eigener Punkt.
- **Zielhardware ist AMD (docs/00 §14).** Intel-Pfade (und IOMMU/VT-d) folgen
  später; AMD-Vi/IOMMU ist als Härtung in M10-5 vorgemerkt.

## Architektur-Entscheidung (bei Arbeitsbeginn)

1. **Lauffähiges Geräte-Modell statt Compile-time-virtio.** Ein neuer Kern-
   Pfad enumeriert zur Bootzeit **ACPI-Tabellen** (RSDP→XSDT, MADT, HPET —
   vom OVMF-Firmware-Loader bereitgestellt) und den **PCI-Konfigurationsraum**
   (Class/Subclass/Vendor/Device). Ein Treiber **registriert sich nach IDs**
   und **bindet** an ein enumeriertes Gerät. Bestehende virtio-Treiber werden
   zu *einer* Bindung unter vielen, nicht zur einzigen Wahrheit.
2. **Echte Spezifikation, nicht nur virtio.** Neue Treiber schreiben gegen
   den **echten Hardware-Standard** (PCI BAR/MMIO, AHCI-1.x, USB-xHCI/HID-
   Boot-Protokoll, Intel-HDA-CORB/RIRB + Codec-Verbs, VESA/Bochs-Display über
   PCI-BAR). Die Polling-Pfade bleiben im kooperativen Loop.
3. **QEMU emuliert genau diese echten Geräte — die Abnahme ist echt.** QEMU
   stellt **keine virtio-only**-Maschine dar, sondern echtes PCI: OVMF liefert
   echte ACPI-Tabellen; QEMU bietet `ich9-ahci` (SATA), `qemu-xhci`/`ehci`
   (USB), `intel-hda` (AC-HDA), `bochs-display`/VGA — **alle als echte
   PCI-Geräte nach der echten Spezifikation.** Ein Treiber, der gegen diese
   Geräte besteht, ist **portabel auf echte AMD-Hardware**. Deshalb ist M10
   und M11-1 **im QEMU gültig abnehmbar**; nur die letzte Bare-Metal-Station
   (M11-2 Vulkan am echten GPU, echte Codec-Caps, echtes USB-Gerät, Boot auf
  Blank-Metall) braucht den echten Rechner.

## §14a — GPU-Hersteller: getrennte Treiber, offenes Wissen (Klarstellung 2026-12-26)

Zwei frühere Sätze werden hier **richtiggestellt**, weil sie sonst als falsche
Begründung für „geparkt" weiterwirkten:

1. **„NVIDIA ist proprietär, es gibt keine öffentlichen Register wie bei
   AMD — deshalb nicht machbar."** Das war **für Turing+ überholt**. Das
   fehlende **Wissen** (Register, Init-Sequenzen, Command-Submission,
   GSP-RM-Protokoll, UVM-Seitentabellen) ist heute **publiziert**:
   - **`NVIDIA/open-gpu-kernel-modules`** (MIT/GPLv2) — NVIDIAs eigener
     Quellcode des RM-/Register-Pfads; die Register sind nicht mehr geheim.
   - **NVK** (Mesa) + **`nouveau`** — das über Jahre rückentwickelte
     Register-Wissen, v. a. **pre-GSP** (Kepler/Maxwell/Pascal).
   - **`nvdriver`** (MIT, **`#![no_std]`-Rust**) — sauber rückentwickelter
     Kern (`gpu, mmu, fifo, rmapi, uvm`), **OS-unabhängig**, nur die
     Linux-Ankopplung steckt in einem dünnen C-Shim; dazu Register-`abi/`.
2. **`rossgpu` ist nicht „der GPU-Treiber".** Er bleibt der Bochs-VBE-
   Gerätetreiber. Echte Grafikkarten bekommen **vendor-getrennte, eigene
   Crates**, jedes als Ross-eigener no_std-Treiber auf dem Bindungs-Mechanismus
   von M10-2 — **kein Fremd-Code im Kern**, die offenen Quellen sind
   **Nachschlage-Werk / Referenz** (lizenzrein ableiten, nicht übernehmen):

   | Hersteller | Geplanter Treiber (Name festzulegen) | Weg |
   |---|---|---|
   | **AMD GPU + APU** | gfx-Radeon (GFX9/…/GFX11) + Display | offenes AMD-Register-/Packet-Wissen; Zielhardware §14 |
   | **NVIDIA** | eigener no_std-Treiber | pre-GSP (Maxwell–Volta) = weniger Blob-Abhängigkeit; Turing+ = GSP-Firmware nötig |
   | **Intel ARC + iGPU** | eigener no_std-Treiber | Xe/Gen; Intel-Pfade folgen später (§14) |

   Die Crates teilen **keinen Monolithen**; gemeinsam sind nur Bindung (M10-2),
   MMIO-BAR-Mapping und die `rossdisplay`-Fläche als Abnehmer.

**Der eine echte Rest — und er ist keine Mauer.** *Code-Wissen* ist offen;
*GPU-Firmware* ist es nicht: Turing+ braucht den proprietären **GSP-RM-Blob**
(läuft auf der GPU), pre-GSP braucht **Falcon-uCode-Blobs**. Beide liefert nur
NVIDIA als Binary, nie quell-offen. Das ist eine **Provenienz-/Lizenz-Entscheidung**
(Firmware als bewusst konzertiertes Binary nach §15 laden, während der
Treiber-Code offen/no_std bleibt) — **nicht** mehr „Treiber unmöglich".

**Taktung.** Ein echter GPU-Treiber braucht zuerst **PCI-Enumeration +
BAR/MMIO (M17)**; er ist also **nach** M17 angesiedelt, aber nicht mehr als
„weil proprietär unmöglich" geparkt, sondern als **machbarer, hersteller-
getrennterhardware-Meilenstein** mit einer Firmware-Consent-Entscheidung.
QEMU-Vulkan bleibt davon unabhängig über **virtio-gpu/venus** beweisbar.



| Station | Im QEMU beweisbar? | Beweismittel |
|---|---|---|
| M10-1..M10-4 (PCI/ACPI, AHCI, USB-HID, Anzeige) | **Ja** — echte PCI-Geräte | Gerätetausch: identischer Treiber läuft gegen virtio **und** gegen ich9-ahci/xhci/intel-hda/bochs |
| M11-1 (echte AC-HDA-Soundkarte) | **Ja** — `intel-hda` emuliert die HDA-Spec | 440-Hz-Sonde durch den **HDA**-Pfad (CORB/RIRB, Codec-Verbs), nicht virtio-snd |
| M11-2 (natives Gaming / Vulkan) | **Teilweise** — init/Enum im QEMU-gl; Vollbild nur am echten AMD-GPU | Geräte-Enumeration + Pipeline-Aufbau beweisbar; FPS/Vollbild nur auf echter Maschine |
| Bare-Metal-Boot auf AMD | **Nein** (QEMU ≠ Ziel) | letzte Station: Boot-Image auf echtem Rechner, von **dir** abgenommen |

> **Taktung 2026-12-26:** Die im QEMU beweisbaren Stationen (M10-1…M10-6, M11-1)
> sind als eigene Software-Meilensteine geöffnet und **vor** dem echten Blech
> abnehmbar: **M17** = PCI-/ACPI-Enumeration + Bindung (M10-1/2, `docs/35`),
> **M18** = AHCI + USB-HID (M10-3/4, `docs/36`), **M19** = Anzeige-Laufzeit +
> IOMMU + Echtklang (M10-5/6 + M11-1, `docs/37`). Nur M11-2 Vollbild und
> Bare-Metal bleiben an das echte Blech gebunden. Die Meilentafel unten bleibt
> die Referenz für die Hardware-Spur; M17–M19 arbeiten ihre QEMU-Zeilen ab.

## Meilentafel

| Paket | Ergebnis | Status |
|---|---|---|
| M10-1 · **PCI- + ACPI-Enumeration** | Bootzeit-Inventar: ACPI-Tabellen parsen (Grenzen/Prüfsummen geprüft), PCI-Bus walk, Geräte nach Class/ID; Inventar-Report über Seriellog + Konsole | ⏳ |
| M10-2 · **Treiber-Bindung nach IDs** | Treiber registrieren sich (Vendor/Device/Class) und binden zur Bootzeit; virtio wird *eine* Bindung; **Gerätetausch-Beweis** | ⏳ |
| M10-3 · **AHCI (echtes SATA/NVMe-Basis)** | `ich9-ahci`-Treiber pollend (Command-Header, FIS, PRD-Liste); Btrfs-Lesen von einer AHCI-Disk; Datei-Hash-Beweis gegen dieselbe Datei wie virtio | ⏳ |
| M10-4 · **USB-HID (echte Tastatur/Maus)** | xHCI/EHCI + HID-Boot-Protokoll; Eingabe über `-device qemu-xhci -device usb-kbd`, nicht nur i8042; Terminal bedienbar | ⏳ |
| M10-5 · **Echte Anzeige (runtime, nicht Compile-time)** | Display-Gerät per PCI-BAR gewählt (bochs/VGA/virtio zur Laufzeit); Desktop auf nicht-virtio-Kopf | ⏳ |
| M10-6 · **IOMMU-Härtung (AMD-Vi)** *(optional, Sicherheit)* | DMA-Isolation für eingebundene Geräte; Gerät kann nicht frei im RAM schreiben | ⏳ |
| M11-1 · **Echte AC-HDA-Soundkarte (V2)** | Intel-HDA-Treiber gegen `intel-hda`: CORB/RIRB, Codec-Verb-Enumeration, Format-Handschlag, DAC-Pumpe; speist denselben `rossaudio::Mixer` wie M7; **440-Hz-Sonde durch den HDA-Pfad** | ⏳ |
| M11-2 · **Natives Gaming / Vulkan (V2)** | `gpu.compute` (docs/21-Vulkan) am echten Gerät; erste native Spiel-Laufzeit ohne Gast; Geräte-Enum + Pipeline beweisbar, Vollbild/FPS am echten AMD-GPU | ⏳ |

**Reihenfolge:** M10-1 → M10-2 ist der Hebel (ohne Enumeration keine
Bindung). M10-3/M10-4/M10-5 bauen unabhängig darauf und sind je einzeln
abnehmbar. M11-1 braucht M10-1/M10-2 (HDA ist ein PCI-Gerät). M11-2 ist die
abschließende V2-Station und die einzige mit harter Bare-Metal-Abhängigkeit.
**Tor (§13)** vor M11-2: Audit des gesamten Spur-B-Zuwachses, Funde in docs/23.

## Neue Sicherheitsflächen (docs/23-Gate) — vor der Abnahme zu impfen

Spur B öffnet Flächen, die M0–M7 nie hatten. Jede nennt ihre Impfung:

- **DMA von Geräten** (AHCI-PRD, xHCI-TRB, HDA-DBUF): ein Gerät kann ohne
  IOMMU frei schreiben → RCE. Impfung: feste, geprüfte Puffer; Ziel ist
  M10-6 (IOMMU). Bis dahin: nur an eigene, abgeschirmte Puffer DMA'en.
- **MMIO-BAR-Mapping**: BAR-Größen/Adressen aus Konfigurationsraum sind
  Geräte-gesteuert → Grenzen prüfen, bevor gemappt wird.
- **Parser fremder Hardware-Daten**: ACPI-Tabellen, PCI-IDs, HID-Desk-
 riptoren, HDA-Codec-Strings sind **nicht vertrauenswürdig** → jede
  Lese-Schleife mit harter Länge/Offset-Prüfung; kein `unsafe`-Zeiger ohne
  Prüfung (docs/23: Index-/Überlauf-Grundregel).
- **Interrupt-Zustellung**: wo wir von Polling auf IRQ wechseln, wird die
  IDT-Härtung (docs/23: ISR-Fehlerpfade) neu berührt.

## Was diese Spur **nicht** verspricht (ehrliche Grenzen)

- **Vollständiges SMP/Preemption** (§11) ist nicht M10-Pflicht — Polling-
  treiber genügen für die Abnahme; ein preemption-fähiger Scheduler ist ein
  eigener, späterer Meilenstein (Spur A, M8).
- **M11-2-Vollbild/FPS** ist **nur auf echter AMD-Hardware** beweisbar; die
  QEMU-Station liefert init + Enum + Pipeline-Aufbau, nicht die Spielbarkeit.
- **Intel/ARM-Pfade** und ein **echtes Secure-Boot-Hardware-Root** (§15)
  bleiben Anträge; RosS bootet auf Zielhardware, die Verifikationskette ist
  software-seitig wie in M0–M7.
