# M3-3: Desktop angedockt — GOP, ConIn und der Rücklese-Guard

`rossdisplay` malt (M3-2), `rossshell` entscheidet (M3-1) — in diesem
Paket docken beide an den echten Rechner an: der GOP-Framebuffer wird zur
Leinwand, ConIn zur Taste. Dieselbe Architektur wie jede Treiberbahn
(NVMe, HDA, e1000): **die Logik liegt in den host-geprüften Crates, im
Kernel wohnen nur Andock und Beweis** (`kernel/src/main.rs`,
`mod desktop`).

## Der Ablauf (Boot 1–3, jedes Mal)

1. **Rahmen:** Domäne aufbauen (`Huelle` anmelden, drei Apps
   `speicher.ross/ton.ross/netz.ross` als Admin), `Stapel` mit dem
   Konsole-Fenster malen, `BufferToVideo` auf den GOP, dann der
   **Rücklese-Guard**: `VideoToBltBuffer` holt die Pixel vom *echten*
   Framebuffer zurück und verlangt Gold (224,176,48) am Ring bei (40,40).
   Kommt das Gold nicht zurück, meldet Ross es — der Wunschpuffer gilt
   nicht.
2. **Taste:** ConIn-Poll (`read_key`, 10 ms Stall) bis Budget 12 s.
3. **Startmenü:** die echte `startmenue()`-Regelliste aus `rossshell`
   wird als Fenster (2) vorn aufgestapelt, die Punktenamen in den Körper
   gemalt; zweiter Guard: **Gold jetzt bei (8,8)**, Konsole-Ring-Grau bei
   **(40,159)** — ein Punkt, der nach dem Übereinanderstapeln noch *sichtbar*
   ist. Danach Status-println, dann derselbe Puffer ein **zweites Mal**
   geblitt: die Firmware malt jeden Text über die oberen Zeilen, das
   Schlussbild gehört dem Desktop (darauf zielt der Screenshot).

## Die Abnahme (`scripts/boot-qemu.sh`)

Vier neue Tore, alle in Boot 1 verlangt:
`Desktop (rossdisplay): … Goldring`, `Desktop: Startmenue offen`,
`auf Tastendruck` und eine **Pixelprobe im Screenshot** (PPM-Rohlesen:
(8,8)=Gold, (40,159)=Grau). Der Beweis ist damit zweifach: serielle
Behauptung *und* die Pixel selbst.

## Fünf Lektionen

1. **Diese QEMU-Fassung hat kein `sendkey` als QMP-Befehl**
   (CommandNotFound) — und `query-commands` listet selbst
   `human-monitor-command` nicht, obwohl er funktioniert. Der Weg ist
   `human-monitor-command {"command-line": "sendkey ret"}`;
   `qmp-shot.py --sendkey` versucht erst QMP, dann HMP und benennt beide
   Fehler. Nebenbefund repariert: `qmp_call` war an `error.message`
   zerplatzt (KeyError) — jetzt wird der Fehler-Rohtext als JSON gezeigt.
2. **Taste kausal senden, nicht raten:** ein `sendkey` vier Sekunden nach
   QEMU-Start ging verloren — das Skript wartet jetzt auf die
   Desktop-Zeile im seriellen Protokoll **und** sendet erst dann. Ross
   pollt dann schon; die Taste trifft innerhalb eines Polls.
3. **Der Guard darf nichts messen, was vorn zugedeckt ist:** der erste
   Marker (40,40) lag nach dem Menü-Öffnen *unter dem Menü* — gemessen
   wurde korrekt der Körper (42,42,56), nicht das erhoffte Randgrau. Die
   Stapelordnung ist Gesetz, auch im Beweis: Marker gehören auf freie,
   sichtbare Ecken.
4. **Shell-Falle `&`:** eine `A && B && qemu … &`-Kette stellt *die ganze
   Kette* hinters `&` — die Variablen fehlen im Vordergrund, Diagnosen
   liefen gegen leere Pfade. Diagnose-Läufe deshalb als echtes Skript.
5. **GOP-BLT in uefi-0.30 heißt anders als gemeint:** `BufferToVideo`
   trägt `{buffer, src, dest, dims}`, Zurücklesen heißt
   `VideoToBltBuffer` (nicht `VideoToBuffer`). Und zwischen den Phasen
   wird der exklusive GOP-Griff geöffnet/geschlossen, damit ConIn in
   Phase 2 die einzige Tür bleibt.

## Grenzen (bewusst)

- Kein Mauszeiger (GOP-Pointer/USB-Maus unangetastet); `klicke/punkt`
  ist im Crate bewiesen, andockt wird der Zeiger später.
- Kein Verschieben/Vergrößern am echten Desktop; `schieben` lebt im Crate.
- `rossgui`-Bäume gehen erst in den Folgepaketen in `körper_rect`; der
  Menüpunkt ist hier Text, kein Widget-Baum.
- Anmeldung hart auf `anna`/Admin verdrahtet — der echte Login kommt
  mit M3-7 (Installer/Ersteinrichtung).
