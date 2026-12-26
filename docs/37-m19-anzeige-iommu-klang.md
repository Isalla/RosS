# 37 — M19: Anzeige zur Laufzeit + IOMMU + echter Klang (M10-5/6 + M11-1 in QEMU)

**Geöffnet 2026-12-26 — geplant, nach M18.** Dritte und letzte Tafel der
QEMU-Gerätespur. Nach Enumeration (M17) und Block/Eingabe (M18) folgen die
**Laufzeit-Anzeige**, die **DMA-Isolation** und der **echte Sound-Codec** — alle
drei in q35 emuliert und damit QEMU-abnehmbar (docs/25). Was danach bleibt
(Vulkan-Vollbild, Blank-Metal, AMD-V/M9), braucht das echte Blech und bleibt
geparkt.

## Warum (die Lücken)

- **Anzeige ist Compile-Time:** Der Kopf wird heute fest gewählt (`secondary-vga`
  im Boot-Skript). Echte Maschinen liefern die Anzeige **per PCI-BAR zur
  Laufzeit**; Ross muss bochs/VGA/virtio **zum Boot** erkennen und wählen.
- **Kein IOMMU:** Eingebundene Geräte können heute frei in den RAM schreiben.
  docs/25 M10-6 will DMA-Isolation (AMD-Vi/Intel-VT-d), damit ein Gerät nicht
  Speicher fremder Bereiche trifft — die hardwareseitige Ergänzung zu V7.
- **Klang nur als intel-hda-Duplex:** `rosshda` spricht den Codec, aber der
  **PCI-Backend-Handschlag** (Gerät aus Inventar finden, BARs mappen, Format
  aushandeln) ist der M11-1-Schritt auf echtem Gerät.

## Grundlegende Entscheidung (festgelegt)

- **Laufzeit-Wahl, kein Compile-Zweig:** Anzeige-Gerät kommt aus der M17-
  Bindung; Ross malt den Desktop auf dem **zur Bootzeit gefundenen** Kopf.
- **IOMMU ist Schutz, nicht Funktion:** Ziel ist **Nachweis der Isolation**
  (fremder Bereich nicht erreichbar), nicht Performance. QEMU bietet
  `-device intel-iommu`/q35; AMD-Vi bleibt echter Rechner.
- **Ein Mixer, eine Grenze (docs/24 §22):** Echtklang läuft über denselben
  `rossaudio`-Mixer wie Gast-/Medien-Ton; M19 tauscht nur den **Backend-
  Handschlag** (Codec-Enumeration + PCI-Backend + Format), nicht den Mixer.

## Die Arbeitspakete

| Paket | Inhalt | Abnahme | Stand |
|---|---|---|---|
| **M19-1** · **Anzeige zur Laufzeit (M10-5)** | Display-Gerät per PCI-BAR gewählt (bochs/VGA/virtio zur Laufzeit); Desktop auf nicht-virtio-Kopf | QEMU: Boot mit **bochs-display** statt virtio zeigt Desktop; Kopf-Wahl steht im Inventar-Report; kein Compile-time-Umschalten nötig | ⏳ |
| **M19-2** · **IOMMU-Härtung (M10-6)** | DMA-Isolation für eingebundene Geräte (VT-d in QEMU); Gerät kann nicht frei im RAM schreiben | QEMU (`-device intel-iommu`): Nachweis, dass ein DMA-Zugriff auf fremden Bereich blockiert wird; erlaubter Bereich funktioniert; Isolation gemeldet | ⏳ |
| **M19-3** · **Echter AC-HDA-Klang (M11-1)** | `intel-hda` über echtes PCI-Backend: Codec-Enumeration aus M17-Inventar, BAR-Map, Format-Handschlag — **am selben `rossaudio`-Mixer** | QEMU: Tonbeweis (wav) läuft über den per Inventar gefundenen `intel-hda`, nicht per fest verdrahteter Instanz; Konsumptions-Nachweis (LPIB) grün | ⏳ |

## Bezug zu Bestand und Toren

- Baut auf M17 (Inventar/Bindung) und M18 (echter I/O-Weg) auf; nutzt
  `rossdisplay::koepfe`/`flaeche`, `rosshda` (`verb`/`treiber`/`regs`),
  `rossaudio`, `rossgpu::edid`. **Keine** neue Vertrauensgrenze; ergänzt die
  Laufzeitpfade.
- Nach M19 ist die **gesamte QEMU-abnehmbare V2-Spur erschlossen**; nur noch
  Vulkan-Vollbild und Blank-Metal-Boot (M9/M10 Rest) bleiben Hardware-Parker.

## §13-Tor (Audit vor Abnahme von M19)

1. **IOMMU-Nachweis echt:** ein blockierter DMA-Zugriff ist gemessen, nicht nur
   konfiguriert; erlaubter Bereich bleibt funktional (kein Brick).
2. **Anzeige-Wahl fail-closed:** kein Kopf gefunden ⇒ Console-Degradation, kein
   Panic; gefundener Kopf grenzgeprüft (BAR-Größe, `checked_*`).
3. **Mixer unverändert:** Echtklang nutzt denselben Latenzpfad wie M7; kein
   Zweit-Mixer; Kappen wie M6-Tor (F2) gelten weiter.
4. **kein unsafe außer Geräte-/IOMMU-Naht,** dort handgeprüft; keine Fremd-Crates.

## Ein-Satz-Fassung

*M19 schließt die QEMU-Gerätespur ab: Anzeige wird zur Laufzeit per PCI-BAR
gewählt statt compile-time verdrahtet, ein IOMMU weist DMA-Isolation nach, und
der echte AC-HDA-Codec spricht über dasselbe Audio-Mixer-Rückgrat — womit der
ganze virtuell beweisbare Teil von V2 erledigt ist und nur echtes Blech
(Vulkan/Blank-Metal/AMD-V) geparkt bleibt.*
