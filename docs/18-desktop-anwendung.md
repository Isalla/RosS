# 18 — Desktop-Anwendung: datei-manager, spiele, medien-spieler, bild-betrachter und mal-programm (warum §14–17 die Voraussetzung sind)

> **Hinweis zur Fassung:** Die ursprüngliche Datei (angelegt in M3-3) ging am
> 18.12.2026 vor dem ersten Commit verloren — kein Backup, kein Git-Objekt.
> Diese Fassung rekonstruiert den §18-Text aus der letzten Sitzung und fasst
> den Vorgänger-Teil (§14–17 als Voraussetzung) aus den Lektions-Dokumenten
> docs/13–16 zusammen. Die Abschnitte sind dort im Einzelnen belegt.

## §14–17 als Voraussetzung — der Weg zum Desktop in Kürze

§18 kann erst entstehen, wenn die vier Grundlagen stehen; jedes Dokument
hält die Lektionen seines Pakets fest:

- **§14 / docs/13-desktop-andock.md** — rossdisplay-Rahmen auf echtem GOP:
  Protokoll-Anbindung (Compositor → GOP, ein `BltBuffer` pro Rahmen),
  echte Taste als Anlass, Bildschirm als Messgerät (zurückgelesener
  Rahmen + Screenshot-Pixel).
- **§15 / docs/14-udp-ring.md** — IPv4/UDP/TCP durch den e1000-Ring:
  DMA-Speicher unter 4 GiB, IDT-Falle 32 als Fundament, der Ringweg
  (TDT/LPIB), dass Treiber-Arbeit und Interrupt-Handler nie dieselben
  Register schreiben.
- **§16 / docs/15-media-pfad.md** — `ton.wav` von der Btrfs-Root durch
  Decoder, Mischer und HDA-DMA: der Audio-Verzehrszähler als Taktgeber.
- **§17 / docs/16-video-pfad.md** — JPEG-Intra-Decoder und Blendentakt am
  Audio-Verzehrszähler; `media::spiele` ist der einzige Ort, der GOP
  anfasst und BltPixel baut (Puffer-Lebensdauer-Falle).

## §18 — Desktop-Anwendung (M3)

Der Desktop ist Ross' **eigene** Oberfläche, kein Linux-Desktop; er lebt
vom Unterbau aus §14–17, nicht von einem Fremdsystem.

- **rossdeck** — Datei-Manager über `rossbtrfs`;
- **rossspiele** — vier Spiele, die ohne Emulator laufen: Minesweeper und
  Tetris als Gitterspiel, Snake als Schlange, Breakout als Prallkörper;
- **rossfotos** — Bildbetrachter: dekodiert BMP und JPEG mit
  `rossvideo::decode_jpeg` direkt auf `rossdisplay::Flaeche`;
- **rossvideo** — Medienspieler: WAV/JPEG-Blenden über denselben
  Decode-Pfad wie §16/§17;
- **rossmal** — Mal-Programm: Pinselstriche auf `Flaeche`, als PNG
  speicherbar (`rosspng`), Grundfarbe als Gradient.

Voraussetzung: M3-1 (`rossdisplay`), M3-2 (`rosscompositor`), M3-3
(Andock), M3-4 (Netz), M3-5/6 (Medien, Video) — alle ✅.

Umgesetzt: `rossdeck` (Datei-Manager), `rossspiele` (Minesweeper, Tetris,
Snake, Breakout), `rossfotos` (Bildbetrachter), `rossvideo`
(Media-Pfad), `rossmal` (Mal-Programm); der Anstoß kommt vom
Shell-Befehl bzw. der Desktop-Kachel, die Darstellung über `media::filme`
an der echten GOP; Beweise: Selbsttest + Wirtstests (`rossdeck`,
`rossspiele`, `rossfotos`, `rossmal`).

Lektions gewonnen: `rossvideo::decode_jpeg` und `rossdeck::Liste` sind
reine `no_std`-Logik am Host getestet — die Andockstelle im Kernel
(`media::filme`) ist dünn und verlässt sich auf denselben Weg wie §17
(`media::spiele`).

- RossFont ist der einzige Weg zu Text auf der Karte;
- der Desktop wartet **kausal** — erst die Zeile im Protokoll, dann der
  echte Tastendruck per QMP, kein `sleep`-Rateversuch;
- die Erfolgsmeldung trägt deshalb das Präfix des Andock-Schritts
  (`Desktop (rossdisplay):`) und die Zählung des Anstoßes
  (`auf Tastendruck`);
- **Pixel-Beweis**: Der Screenshot (`.tools/boot/screen.png`) wird
  hostseitig auf den Goldring geprüft (Kreis-Gold um Rot), damit der
  Desktop nicht nur behauptet, sondern gemessen ist.

Lektion M3-7c: Die Login-Maschine (`rossinstall::anmeldung`) ist ein
reiner Zeichen-Automat **unterhalb** von `rossdisplay` und wird von
Konsole und Desktop geteilt — die §18-Doktrin („die Desktop-Elemente
sind dieselben Logiken, die der Desktop nutzt") gilt jetzt bis zum
Anmeldefeld durch: beide Wege prüfen gegen dasselbe Kontentop,
dieselbe Verriegelung, dieselben Kapen; der Gast testet die Tafel
direkt (`rossinstall/tests/goldanmeldung.rs`).

Lektion M3-7d: Die Desktop-Spiele (`rossspiele`) und die Login-Karte
brauchen **längere Laufzeiten** als der 3-Sekunden-Beweiston — Titel und
Wanduhr-Budget sind jetzt Aufrufer-Sache (`media::spiele(.., titel,
budget_ms)`), nicht mehr Festlegung des Medienpfads. Beweiskette und
Nachweise bleiben unverändert: die letzte Zeile vor „Ross steht bereit"
und die letzten Pixel des Bootes gehören der Anmeldung.

Damit bleiben §14–§17 Voraussetzung und §18 das, was der Benutzer sieht:
ein Desktop mit **eigenen** Anwendungen, nicht mit fremden. Der
Datei-Manager liest dasselbe Btrfs wie der Installer, die Spiele nutzen
dieselbe Raster-Logik wie `rossdisplay`, der Medienspieler denselben
Decode-Pfad wie §16/§17.

§18 ist damit gegliedert: der Rahmen kommt aus §14, die Daten aus §15/§16,
die Medien aus §17, und die **Anwendung** ist Ross-eigen. Kein
compositing-Feld, keine Fenster.
