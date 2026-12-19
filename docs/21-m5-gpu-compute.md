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

**Entscheidung M5-1 (2026-12-19, verifiziert am Werkzeug):** Die
projekt-lokale QEMU 10.0.13 (Debian-Bau) fuehrt **kein** `virtio-gpu`
und kein `virtio-vga` — Weg 1 in seiner Reinform faellt mit dem
Werkzeug, das wir haben (Paket-Installationen sind nicht erlaubt).
Weg 2 hat kein Ziel: auf diesem Rechner liegt kein Vulkan-ICD.
Verfuegbar und echt: `secondary-vga` — ein PCI-Bildwerk 1234:1111
(Klasse 0380) mit BAR0 als Linearspeicher, BAR2-MMIO fuer Bochs-Dispi
(+0x500), QEXT-Byteordnung (+0x600) und **EDID-Feld (+0x000)**; dazu
`-vga std` als ersten Ausgang. Ross waehlt deshalb: **Weg 1' — eigener
Bochs-VBE-Treiber-Kern (`rossgpu`), Zwei-Kopf-Beweis mit `std` und
`secondary-vga`** (Multihead mit echten, unabhaengigen Ausgaengen und
echtem EDID), und **Weg 3 als Schiene**: die Compute-Schiene des
Vorwaertspfads (M5-2) erhaelt den Vertrag, ihre erfuellende Maschine
folgt mit M6 (Passthrough-GPU) oder einem nutzerfreigegebenen ICD.
Das Zielbild nennt Vulkan — die Abnahme haengt an Mechanismus und
Beweis, nicht an einem Markennamen; die Verschiebung ist hier benannt.

## Arbeitspakete (Reihenfolge ist Pflicht; Details werden bei Arbeitsbeginn festgeschrieben)

| # | Paket | Beweis |
|---|---|---|
| M5-1 ✅ | **Entscheidung + Geraetetreiber** (2026-12-19 abgeschlossen). **M5-1a** — Treiber-Kern `rossgpu` (no_std): Bochs-Dispi-Modusverhandlung mit Nachlesepflicht, Doppel-Puffer, Rahmenrechner ohne Umlauf, EDID-Lesung (Kopf, Quersumme, Vorzugsmaß, Name); host-geprueft gegen einen QEMU-treuen Spiegel (`vbe_fixup_regs` wörtlich nachgebaut). **M5-1b** — Kernel-Andock: PCI-Suche 1234:1111 Klasse 0380; Felder, QEXT und EDID laufen ueber BAR2 (EDK2-Besonderheit, am Vorbild verifiziert: der Mem-Zugriff traeegt die BAR-Nummer, der Offset gilt innerhalb des BARs — ein starrer Griff auf BAR 0 liest still den Linearspeicher), der Linearspeicher ueber das BAR0-Konfigurationswort (bis ExitBootServices 1:1 gemappt). Boot-Beweis: echtes EDID gelesen (QEMU meldet 1280x800), Doppel-Rahmen verhandelt und nachgelesen, Puffer 1 angefahren; die Zweitkopf-Pixelprobe liest die um vier Plaetze gedrehte Streifenfolge an drei Sonden und ist Erfolgsgate des Volltriebs | 13 Host-Goldproben: Setzung, Löschsitte, Abweisung ohne Geräteberuehrung, Pufferkante, Lügner-Erkennung, Bit-Fehlwurf, Doppel-Puffer-Adressrechnung; Volltrieb: Zweitkopf-Pixelprobe ja |
| M5-2 ✅ | **Compute-Schiene** (`rossai::geraet`, abgeschlossen 2026-12-19): Backend-Vertrag fuer den Vorwaertspfad — **Puffer** (nummerierte Speicher), **Kommando-Zug** (12 feste Befehle: ZeilenProdukt, ZeigerFenster, MittelRms, Drehung, Drehe, Weichmax, SwiGlu, AnteilAdd, Addier, Kopieren, Leeren, Warten) und **Ruecklesepfad**. Jede Teilung traegt ihre Laenge im Befehl, die Randwacht der Maschine meldet Ueberschreitungen mit Zahlen, jeder Fehlgriff ist benannt (PufferFehlt, PufferZuKlein, Masse, Speicher, Abgerissen). `Modell::schiene` richtet den Puffer-Plan auf und uebergibt Gewichte, `schiene_vorwaerts` baut den Zug einer Stellung und rueckt den Fuellstand nur bei Erfolg vor. Die `CpuRechner` erfuellt den Vertrag als **Referenz** — dieselben Hilfswerke wie der direkte Pfad, bitgenau per Bau; ihr Fehlerplan wirft sie an jeder Zugstelle. Eine echte Maschine (M6) muss genau diese Proben bestehen | 7 Host-Goldproben: bitgenaue Logit-Gleichheit direkter Pfad gegen Schiene in Haupt- und geteilter Ausgabeform ueber alle Stellungen, festgelegte Befehlszahl je Stellung (51, 55, 59), Handstufen jedes Befehls, Randwacht mit Zahlen, alle Fehlerpfade benannt; Fehlwurf laesst den Fuellstand unbewegt und der Neuversuch bitgleich |
| M5-3 ⏳ | **Multihead im Compositor** (`rossdisplay`): N Ausgaenge, je Modus/HiDPI, Hotplug; Fenster wandern; Konsolen-Pfad ohne GOP bleibt gueltig (§18) | Boot-Beweis mit zwei Ausgaengen (QEMU); Hotplug-Rueckgabe auf Konsole |
| M5-4 ⏳ | **KI am Geraet**: der chat.completion-Pfad laeuft ueber M5-2; Antwort bitgleich zur CPU-Referenz | Volltrieb: KI-Beweis-Zeile mit Geraet als Rechner |

## Grenzen, die M5 nicht verspricht

- Keine 3D-Spiele in M5 — das ist M6/M7 (Passthrough, Gaming-Modul).
- Ohne Entscheidung zu M5-1 beginnt kein Code; ein halb gewaehlter Weg
  ist teurer als eine Woche Wartens.
