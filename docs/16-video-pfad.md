# M3-6 — Der Videopfad: JPEG-Blenden im Takt des Audio-Zählers

Das erste bewegte Bild, das Ross aus eigener Kraft zeigt: drei
JPEG-Rahmen liegen auf der Btrfs-Root, der Kernel dekodiert sie mit
eigenem Intra-Decoder — und die Blendenwechsel hängen an **demselben
Zähler**, der den Ton durch den HDA-DMA schiebt. Kein zweiter Takt,
keine Wanduhr: was der Controller verzehrt hat, ist die aktuelle
Blende. Abnahmekriterium (docs/10): bewegtes Bild mit syncronem Ton an
der Screenshot-Stichprobe.

## Die Kette (und wer was nicht kennt)

```
Btrfs-Root ──rossbtrfs──► Bytes ──rossvideo/jpeg──► Pixel ──► Filmkarte
                              │                     (mod media zeigt jede Blende)
ton.wav ──rossmedia──► Rahmen ─rossaudio─► Mischwerk ─rosshda─► DMA
                              │        (verzehrte Proben)
                              └─────rossvideo/takt───► Blendennummer
```

`rossvideo` kennt weder Mischer noch Controller noch GOP — es dekodiert
Bytes zu Pixeln und rechnet aus einer Zahl (`Proben`) eine andere
(Blendenindex). Der Kern (`mod media`) verketet: derselbe
Verzehrszähler, der schon M3-5 den Ton bewies, stellt jetzt das Bild.

## `rossvideo` — welche Teilmenge (und was jede Ablehnung meldet)

* **Baseline-sequentiell, 8 Bit, genau ein Scan, genau drei Kanäle
  (YCbCr) mit Abtastung 1×1 (4:4:4), ohne Neustartmarken.** SOF0 und
  SOF1 werden akzeptiert (derselbe Sequenzial-Code); SOF2 ist
  `Profil("progressives JPEG (SOF2)")`, alles Weitere benannt:
  `Profil("nur 8 Bit je Abtastwert")`, `Profil("nur drei Kanale
  (YCbCr)")`, `Profil("Abtastung ausserhalb 1x1 (4:4:4)")`,
  `Profil("Neustartmarke im Datenstrom")`, `Profil("16-Bit-Quantisierung")` …
* **Tafeln gegen sich selbst geprüft:** BITS gegen HUFFVAL
  (`Tabelle("BITS und HUFFVAL verschieden")`), 256-Wort- und
  16-Bit-Wort-Grenzen, DC-Kategorie ≤ 11, AC-Symbol im Alphabet,
  DQT ohne Nullwerte (`Tabelle("Quantisierung mit Null")` — Division
  durch Null ist kein Laufzeitfehler, sondern ein Ablehnungsgrund).
* **Grenzen statt Größenwahn:** Kanten ≤ 2048, Pixel ≤ 2²⁰
  (`ZuGross`); jede Länge wird `checked` gegen das Pufferende
  gerechnet (`Abgeschnitten`, `DatenStromEnde`), ein fremdes Byte
  zwischen Marken ist `Marke(b)` — geraten wird nie.
* **Nach dem EOI ist Schluss:** ein angehängter zweiter Strom liefert
  das erste Bild und wirft den Rest weg — mehrdeutige Eingaben
  entscheiden sich für das Erklärliche.

## Die Mathematik ohne libm

`no_std` hat keine Cosinus-Funktion, also bringt der Decoder seine
eigene mit: Cosinus über Taylor-Reihe mit Quadrantenfaltung, die
Inverse-DCT 8×8 als ausmultiplizierte Schleifen über dieselbe
Konstantentabelle, YCbCr→RGB in Ganzzahl-Rechenkette mit
Übervollschutz (`i32`, Klemmen auf 0..255). Zigzag-Reihenfolge ist
tabelliert, nicht auswendig programmiert. Die Huffman-Tafel ist
kanonisch nach Art der Referenz-Decoder gebaut (mincode/maxcode/valptr
aus BITS), Dekodierung bitweise über einen Vorrat — ein Wort über 16
Bit ist `Huffman`, ein Koeffizient-Lauf über Blockende ist
`Block("Lauf ueber Blockende")`.

## Die Zweit-Implementierung: `scripts/mkmjpeg.py`

Wie bei Btrfs und WAV darf ein Format erst gelten, wenn **zwei
unabhängige Umsetzungen sich an denselben Bytes treffen**:

* `scripts/mkmjpeg.py` (reine Python-Standardbibliothek) schreibt die
  Fixtures — kanonische Annex-K-Tabellen, DQT in Zigzag-Reihenfolge,
  Standard-Quantisierung, Huffman-codierte DC/AC-Koeffizienten.
* `rossvideo/tests/goldvideo.rs` (10 Goldproben) läßt den Rust-Decoder
  gegen die **Vorlage** antreten: Farbwerte mit Toleranz ±8
  (`nah()`), Bewegung als `unterschied(rahmen0, rahmen2) > 20`, dazu
  die Ablehnungsproben (fremde Profile, abgebrochene Ströme,
  Widerspruch in den Tafeln) und der Takt.

Nebenbefund: `file` (libmagic) prüft nur den JPEG-Kopf —
"baseline, precision 8 …, components 3". Echte Formatbestätigung
liefert erst das Zusammentreffen von Schreib- und Lesepartner.

## Der `Takt` — ein Zähler für Ton und Bild

`Takt::neu(rate_hz, fps, rahmen)` setzt `schritt = rate / fps`
(ganzzahlig, mindestens 1) und rechnet daraus alles:

* `rahmen(proben)` = `min(proben / schritt, anzahl − 1)` — die letzte
  Blende bleibt stehen, der Zähler darf überlaufen;
* `fertig(proben)` ab `anzahl × schritt`; `promille(proben)` für Karten;
* `neu` verwirft Unmögliches (`rate < fps`, leere Rahmenliste) als `None`.

Der Clou ist, was **fehlt**: keine Timer, kein Timeout, keine zweite
Uhr. Im Pumpkreis von `mod media` ist `proben = verzehrt / 4`
(Stereo-Rahmen, 16 Bit) — exakt derselbe Wert, der M3-5 das
ton.wav-Ende bewies. Bild und Ton können nicht auseinanderdriften,
weil sie am selben Zähler hängen.

## Der Film auf der Platte

`scripts/mkbtrfs.py` importiert `mkmjpeg` und trägt drei Rahmen
`/film-0.jpg` bis `/film-2.jpg` (64×48, je ~720 B) als Inline-Extents
ein — **dieselben Bytes**, die als Goldproben in
`rossvideo/testfixtures/` liegen (`cmp`-geprüft). Die Balken wandern
pro Rahmen um 8 Zeilen (`band = ((y + i*8) // 16) % 3`), also ist
dieselbe Sonde (2,6) in Rahmen 0 rot und in Rahmen 2 grün. Die
Wurzel zählt damit 9 Einträge. Der Goldtest
`film_liest_und_rossvideo_dekodiert_ihn` (`rossbtrfs/tests/goldbild.rs`)
läßt Leser und Decoder an den Platten-Bytes zusammentreffen; der
Kernel-Selbsttest (`medienkette` in `kernel/src/lib.rs`) prüft
zusätzlich Blendengrenzen (`0/799→0, 800→1, 2000→2`) und Filmende.

## `mod media` — das Andock im Kernel

1. **Laden:** `film_laden` liest die drei Blenden über
   `disks::datei_lesen` und dekodiert; fehlt oder taugt eine, wird sie
   benannt und der Ton läuft allein (`Medien: kein Film — …`).
2. **Abspiel:** im Pumpkreis meldet `Film::naechste(proben)` jede
   fällige Blende — nach einer langen DMA-Periode können mehrere
   nachrücken, die Schleife zeigt sie der Reihe nach und zeichnet die
   **Grenzen** auf: bei welchen Proben der Zähler die Blende freigab.
   Die Zielkoordinate kommt aus `film_layout` — derselbe Rechner, den
   später die Filmkarte benutzt, kein Raten.
3. **Melden:** `Medien: Film gespielt — 3 Blenden synchron bei Proben
   0/822/1609` (die Grenzen liegen knapp über 800/1600, weil der
   Verzehr in Sprüngen von 1024 Proben läuft — die Blende wechselt,
   sobald der Zähler sie erreicht, nicht später). Hinkende
   Wiedergabe nennt Zahl: `Film hielt nicht mit — n von 3 Blenden`.
4. **Karten:** erst die Spielerkarte (M3-5), dann die **Filmkarte als
   allerletzter Blt** des Bootes — Kopfzeile, letzte Blende 2×
   (Nearest-Neighbor), Fortschrittszeile, Rand. Ihre serielle Zeile
   nennt die **Blauprobe**: `Filmkarte gemalt — 320x140 bei (480,452),
   Blauprobe bei (495,517)`. Das Boot-Skript wartet kausal auf diese
   Zeile und prüft im Screenshot Blau-**Dominanz** an genau diesem
   Pixel — JPEG ist verlustbehaftet, Exaktheit wäre hier der falsche
   Anspruch.

## Was dieser Meilenstein **nicht** tut

* **Keine Inter-Frames.** Keine Bewegungs­kompensation, keine
  Differenzrahmen. Jeder Rahmen ist ein
  vollständiges Intra-Bild (MJPEG-Teilmenge); eine echte Filmspur mit
  I/P-Brahmen wäre ein eigener Decoder-Tarif.
* **Kein 4:2:0.** Nur 4:4:4 (und der Umweg über drei volle Kanäle);
  chroma-subsamplete JPEGs anderer Programme lehnt der Decoder mit
  `Profil` ab, statt sie falsch zu dekodieren.
* **Kein Video aus dem Netz.** MJPEG über UDP (die Verpackung würde an
  `rossnet::paket` andocken), Container-Formate, Seeken und
  Streaming-Film bleiben spätere Tarife; der Film liegt vollständig in
  der Btrfs-Root.
* **Kein Film-Ton.** Die Synchronität ist der gemeinsame
  Verzehrszähler; als Ton läuft weiter die 440-Hz-Übungsdatei. Ein
  echter Soundtrack zum Film braucht den Resampler (48-kHz-Pfad,
  M3-5-Auslage) und längere Inhalte.
* **Kein Skalierungs-Formal** — die 2×-Nearest-Neighbor-Stufe ist
  Karten-Dekoration, keine allgemeine Videopipeline.

## Abnahme (M3-6)

* 10 Goldproben `rossvideo` (Farbe gegen Vorlage ±8, Bewegung,
  Ablehnungen, Takt) + Goldtest `rossbtrfs` (Film-Kette, 9
  Wurzeleinträge) + Kernel-Selbsttest (Dekodierung, Blendengrenzen,
  Filmende) grün; 42 Suiten / 255 Tests im Workspace; Clippy und Fmt
  sauber; UEFI-Bau sauber.
* QEMU-Boot (`scripts/boot-qemu.sh`, Exit 0) mit neuem Tor in Boot 3:
  `Medien: Film gespielt — 3 Blenden synchron bei Proben 0/822/1609`
  (über alle drei Boot-Läufe; Grenzen bei ~800/1600 Proben zum Takt
  `schritt = 8000/10 = 800`) — sonst „hielt nicht mit"-Zeile und
  Fehlschlag.
* Screenshot-Beweis (Boot 1): die Filmkarte malt **zuletzt**
  (`Filmkarte gemalt — 320x140 bei (480,452), Blauprobe bei
  (495,517)`); die Pixelprobe prüft Goldbalken und Körpergrau der
  Spielerkarte wie bisher und zusätzlich Blau-Dominanz an der
  benannten Blauprobe — Lage beider Karten aus den seriellen Zeilen,
  nicht aus dem Kopf. Das Boot-Skript wartet kausal auf die
  Filmkarten-Zeile.
