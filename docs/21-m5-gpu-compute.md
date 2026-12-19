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

**Entscheidung M5-3 (2026-12-19, bei Arbeitsbeginn festgeschrieben):**
Der Compositor fuehrt ein Kopf-Register (`rossdisplay::koepfe`): jeder
Ausgang hat Id, Name, physisches Maß und ganzzahlige HiDPI-Stufe; die
Wand reiht die Koepfe Kante an Kante. Ein Fenster **haengt an genau
einem Kopf** und spricht logische Koordinaten *seines* Kopfes
(physik ÷ Stufe) — ein Uebergreifen gibt es nicht, damit die
Pixel-Zuordnung eindeutig bleibt. Waechst ein Fenster ueber seinen
Rand, verliert es Pixel, nie den Kopf. Die Einkopf-Sitte bleibt
gueltig: `Stapel::zeichne` malt weiterhin alle Fenster stufe 1, der
bestehende Konsolen- und Login-Pfad ist unangetastet (§18-Paritaet).
Hotplug ist Registry-Weg: `abmelden` nimmt einen Kopf fort,
`Stapel::bergen` holt seine Fenster auf den groessten verbleibenden
(geklemmt, Fokus folgt dem Sichtbaren — §21); ist kein Kopf mehr da,
meldet das Register leer und der Kernel gibt die Sitzung ehrlich an
die Konsole zurueck. **Grenze, am Werkzeug verifiziert:** der
koerperliche Tausch ist unter QEMU nicht beweisbar — `device_del`
auf `vgz0` antwortet `GenericError: Bus 'pcie.0' does not support
hotplugging` (q35-Standard-Slot ohne Hotplug-Faehigkeit). Bewiesen
wird der Registry-Weg: Abmelden, Bergung, Rueckgabe. Der Volltrieb malt
zusaetzlich ein Zweitkopf-Fenster auf die Streifen-Tapete (Gate
M5-1b bleibt unveraendert) und liest Koerper und Ring aus dem
Linearspeicher zurueck — der Beweis kommt aus dem Geraet, nicht aus
dem Wunschpuffer.

**Entscheidung M5-4 (2026-12-19, bei Arbeitsbeginn festgeschrieben):**
Der chat.completion-Pfad des KI-Dienstes laeuft ueber die M5-2-Schiene:
der `Sprecher` erhaelt mit `mit_rechner` eine Maschine und pumpt jede
Stellung als Zug durch `schiene_vorwaerts` (`generiere_schiene` ist der
Spiegel der direkten Schleife — dieselben fuenf Grenzen, derselbe
Sammler, kein Rueckfall ins Kostuem). Die erfuellende Maschine ist
heute die **CPU-Referenz** (`cpu-referenz`): QEMU fuehrt keine
Rechen-GPU (M5-1-Entscheidung — die Geraet-Maschine folgt mit M6),
und die Ehrlichkeit verlangt, dass die Beweiszeile die Maschine beim
Namen nennt statt ein Geraet vorzutaeuschen. Der Beweis stapelt drei
Ebenen: (1) Host-Goldproben — Rede (Text *und* Tokenfolge) bitgleich
Schiene gegen direkt, Vollschlauch-Grenze an derselben Stelle,
Maschinen-Absage als benannter Fehler, Zaehler der Maschine als Beleg
dass der Zug lief; (2) Volltrieb — die serielle Zeile nennt Schiene
und Rechner; (3) Antwort-Gold — der Wirt-POST vergleicht den
chat.completion-Leib bytegenau gegen das Gold des direkten Pfades
("ij" x21, Lauf boot-m5c). Ein Abweichen waere ein echter Befund.

## Arbeitspakete (Reihenfolge ist Pflicht; Details werden bei Arbeitsbeginn festgeschrieben)

| # | Paket | Beweis |
|---|---|---|
| M5-1 ✅ | **Entscheidung + Geraetetreiber** (2026-12-19 abgeschlossen). **M5-1a** — Treiber-Kern `rossgpu` (no_std): Bochs-Dispi-Modusverhandlung mit Nachlesepflicht, Doppel-Puffer, Rahmenrechner ohne Umlauf, EDID-Lesung (Kopf, Quersumme, Vorzugsmaß, Name); host-geprueft gegen einen QEMU-treuen Spiegel (`vbe_fixup_regs` wörtlich nachgebaut). **M5-1b** — Kernel-Andock: PCI-Suche 1234:1111 Klasse 0380; Felder, QEXT und EDID laufen ueber BAR2 (EDK2-Besonderheit, am Vorbild verifiziert: der Mem-Zugriff traeegt die BAR-Nummer, der Offset gilt innerhalb des BARs — ein starrer Griff auf BAR 0 liest still den Linearspeicher), der Linearspeicher ueber das BAR0-Konfigurationswort (bis ExitBootServices 1:1 gemappt). Boot-Beweis: echtes EDID gelesen (QEMU meldet 1280x800), Doppel-Rahmen verhandelt und nachgelesen, Puffer 1 angefahren; die Zweitkopf-Pixelprobe liest die um vier Plaetze gedrehte Streifenfolge an drei Sonden und ist Erfolgsgate des Volltriebs | 13 Host-Goldproben: Setzung, Löschsitte, Abweisung ohne Geräteberuehrung, Pufferkante, Lügner-Erkennung, Bit-Fehlwurf, Doppel-Puffer-Adressrechnung; Volltrieb: Zweitkopf-Pixelprobe ja |
| M5-2 ✅ | **Compute-Schiene** (`rossai::geraet`, abgeschlossen 2026-12-19): Backend-Vertrag fuer den Vorwaertspfad — **Puffer** (nummerierte Speicher), **Kommando-Zug** (12 feste Befehle: ZeilenProdukt, ZeigerFenster, MittelRms, Drehung, Drehe, Weichmax, SwiGlu, AnteilAdd, Addier, Kopieren, Leeren, Warten) und **Ruecklesepfad**. Jede Teilung traegt ihre Laenge im Befehl, die Randwacht der Maschine meldet Ueberschreitungen mit Zahlen, jeder Fehlgriff ist benannt (PufferFehlt, PufferZuKlein, Masse, Speicher, Abgerissen). `Modell::schiene` richtet den Puffer-Plan auf und uebergibt Gewichte, `schiene_vorwaerts` baut den Zug einer Stellung und rueckt den Fuellstand nur bei Erfolg vor. Die `CpuRechner` erfuellt den Vertrag als **Referenz** — dieselben Hilfswerke wie der direkte Pfad, bitgenau per Bau; ihr Fehlerplan wirft sie an jeder Zugstelle. Eine echte Maschine (M6) muss genau diese Proben bestehen | 7 Host-Goldproben: bitgenaue Logit-Gleichheit direkter Pfad gegen Schiene in Haupt- und geteilter Ausgabeform ueber alle Stellungen, festgelegte Befehlszahl je Stellung (51, 55, 59), Handstufen jedes Befehls, Randwacht mit Zahlen, alle Fehlerpfade benannt; Fehlwurf laesst den Fuellstand unbewegt und der Neuversuch bitgleich |
| M5-3 ✅ | **Multihead im Compositor** (`rossdisplay::koepfe`, abgeschlossen 2026-12-19): Kopf-Register mit N Ausgaengen (Id, Name, Maß, HiDPI-Stufe, Wand-Zeile), Fenster haengen an genau einem Kopf und sprechen logische Koordinaten *seines* Kopfes; `Stapel::zeichne_kopf`-Pfad malt je Kopf nur seine Fenster in dessen Stufe, `text_geskaliert` verstaerkt Glyphen als Blocke; Hotplug ist Registry-Weg — `abmelden` + `Stapel::bergen` (Bergung auf den groessten Restkopf, geklemmt, Fokus folgt dem Sichtbaren; ohne Kopf bleibt das Fenster obdachlos und der Fokus frei). Der Kernel meldet GOP und rossgpu an, malt das Zweitkopf-Fenster auf die Streifen-Tapete (M5-1b-Gate unveraendert) und liest Koerper und Ring aus dem Linearspeicher zurueck; die Abmelde-Folge endet mit der Rueckgabe an die Konsole (§18). Grenze benannt und am Werkzeug geprueft: koerperlicher Tausch ist unter QEMU nicht beweisbar (`device_del`: `Bus 'pcie.0' does not support hotplugging`) | 7 Host-Goldproben (Register, Bindung am Pixel, HiDPI-Blocke, Bergung, Null-Koepfe, alte Einkopf-Sitte); 10 alte Pixelproben bleiben pixelidentisch; Volltrieb: Zweitkopf-Pixelprobe mit Fenster (Koerper 640,550 und Ring 480,400 im Dump), drei Boote mit Ruecklese-Beweiszeile und Konsole-Rueckgabe |
| M5-4 ✅ | **KI am Geraet** (abgeschlossen 2026-12-19): der chat.completion-Pfad laeuft ueber die M5-2-Schiene — `Sprecher::mit_rechner` pumpt jede Stellung durch `schiene_vorwaerts`, `generiere_schiene` ist der exakte Spiegel der direkten Schleife (fuenf Grenzen, derselbe Sammler); die erfuellende Maschine ist die CPU-Referenz (QEMU-fuehrt keine Rechen-GPU — Geraet-Maschine folgt mit M6) und nennt sich in der Beweiszeile beim Namen. Der direkten Pfad bleibt als `Sprecher::neu` unveraendert gueltig | 4 Host-Goldproben: Rede (Text *und* Tokenfolge) bitgleich Schiene gegen direkt ueber mehrere Bitten, Vollschlauch-Grenze an derselben Stelle, Maschinen-Absage benannt, Maschinen-Zaehler als Zug-Beweis; Volltrieb: Redner-Zeile 'auf der Schiene, Rechner cpu-referenz' und **Antwort-Gold** — der Wirt-POST vergleicht den chat.completion-Leib bytegenau gegen das Gold des direkten Pfades (ij x21), Erfolgsgate |

## Grenzen, die M5 nicht verspricht

- Keine 3D-Spiele in M5 — das ist M6/M7 (Passthrough, Gaming-Modul).
- Ohne Entscheidung zu M5-1 beginnt kein Code; ein halb gewaehlter Weg
  ist teurer als eine Woche Wartens.
