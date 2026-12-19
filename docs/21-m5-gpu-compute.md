# M5 — GPU-Compute + Multihead: Arbeitspakete

Ziel aus docs/00 §11/§13: **`gpu.compute` (Vulkan) + Multihead**. M5 hebt
den KI-Offload von der CPU auf die GPU und macht mehrere Ausgänge zu
Erstklass-Bürgern im Compositor (je Auflösung/HiDPI/Hz, Hotplug, Modi
Erweitern/Duplizieren). Es ist der schwerste Meilenstein seit M2, weil
drei Eben zusammenkommen: Geraetetreiber, Geraetesprache, Compositor.

## Die Ersetzung, ehrlich benannt (Entscheidung bei Arbeitsbeginn)

Ein Vulkan-Stack ohne Fremd-Crates und ohne fremde Treiber-Binaerbloecke
ist keine Frage von Bindings, sondern eine Frage des Treibers selbst. Vulkan ist ohne
Installations-Treiber (ICD) nicht zu sprechen. docs/00 nennt Vulkan als
Schnittstelle; Ross kann davon nur den **eigenen Teil** bauen. Zur
Entscheidung bei M5-Beginn stehen — wie bei M4 (llama.cpp → eigener Kern)
mit dem Nutzer zu treffen:

1. **VirGL/VirtIO-GPU-3D Weg (QEMU-beweisbar):** eigener VirtIO-GPU-Treiber
   (PCI, Common/Notify-Kapabilitys, Command-Queue) plus eigenes virgl-
   Protokoll-Ende; der Wirt fuehrt aus. Beweist Treiber-, Ring- und
   Protokollwerk an echtem Gerat unter QEMU — wie e1000 und HDA zuvor.
2. **Vulkan-Kopf eigener Bauart:** Loader + kleiner Befehlskopf gegen ICDs
   — ohne fremde ICDs auf diesem Rechner zunaechst ohne Ziel; ein
   Nutzer-freigegebener RadV-ICD waere ein Modul wie jedes andere.
3. **Rechen-Kern auf eigener Liste:** der KI-Vorwaertspfad (M4) erhaelt
   eine Geraete-Backend-Schiene (Puffer, Shader-artige Programme), deren
   erste Erfuellung der Wirt via VirGL ist; echte GPU-ICDs folgen demselben
   Vertrag.

Welcher Weg die Abnahme traegt, faellt als benannte Entscheidung in die
M5-1-Zeile, ehe Code entsteht. Kein Paket wird begonnen, waehrend die
Entscheidung offen ist.

## Arbeitspakete (Reihenfolge ist Pflicht; Details werden bei Arbeitsbeginn festgeschrieben)

| # | Paket | Beweis |
|---|---|---|
| M5-1 ⏳ | **Entscheidung + Geraetetreiber**: Weg oben gewaehlt und benannt; VirtIO-GPU-Treiber (PCI-Kopf, modern capability, Command-Queue, Resourcen, Transfer) — panikfrei, grenzgeprueft | Host-Goldproben am Protokollkopf; Boot-Beweis: Gerat gefunden, Ring steht, Bildtransfer rueckgelesen |
| M5-2 ⏳ | **Compute-Schiene** (`rossai::geraet`): Backend-Vertrag fuer den Vorwaertspfad (Puffer, Kommando-Zug, Ruecklesepfad); CPU-Pfad bleibt Referenz — gleiches Ergebnis, zwei Maschinen | Bitgenaue Gleichheit CPU gegen Geraet am mini-Bild; Fehlerpfade benannt |
| M5-3 ⏳ | **Multihead im Compositor** (`rossdisplay`): N Ausgaenge, je Modus/HiDPI, Hotplug; Fenster wandern; Konsolen-Pfad ohne GOP bleibt gueltig (§18) | Boot-Beweis mit zwei Ausgaengen (QEMU); Hotplug-Rueckgabe auf Konsole |
| M5-4 ⏳ | **KI am Geraet**: der chat.completion-Pfad laeuft ueber M5-2; Antwort bitgleich zur CPU-Referenz | Volltrieb: KI-Beweis-Zeile mit Geraet als Rechner |

## Grenzen, die M5 nicht verspricht

- Keine 3D-Spiele in M5 — das ist M6/M7 (Passthrough, Gaming-Modul).
- Ohne Entscheidung zu M5-1 beginnt kein Code; ein halb gewaehlter Weg
  ist teurer als eine Woche Wartens.
