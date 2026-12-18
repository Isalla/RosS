# M3-5 — Der Medienpfad: ton.wav von der Platte durch den Controller

Das erste Stück Musik, das Ross aus eigener Kraft spielt: eine WAV-Datei
liegt auf der Btrfs-Root, der Kernel dekodiert sie, schiebt sie durch den
rossaudio-Mischer und der rosshda-Controller verzehrt sie per DMA. Beweis
ist nicht „ein Aufruf lief durch", sondern der **Verzehrszähler**:
`Umläufe × Ringlänge + LPIB` muss das Stück ganz verschlungen haben.

## Die Kette (und wer was nicht kennt)

```
Btrfs-Root ──rossbtrfs──► Bytes ──rossmedia──► Rahmen ──rossaudio──► Mischwerk ──rosshda──► DMA
   (mod disks)                (Decoder+Spieler)     (eine Spur)          (mod media pumpt)
```

Jedes Glied kennt nur das nächste: `rossmedia` weiß nichts vom Mischer,
`rossaudio` nichts vom WAV, `rosshda` nichts von beidem — der Kern
(`mod media`) verkettet sie. Das ist derselbe Schnitt wie bei M2-14 und
M3-4: Crate = reine Logik + Mechanik, Andocken = Kernel.

## `rossmedia` — Decoder und Spieler, host-geprüft

* `wav.rs`: RIFF → Chunks → `fmt ` → `data`, erwartet PCM (1), 16 Bit,
  ein/zwei Kanäle. jede Ablehnung ist ein benannter `WavFehler`
  (`KeinRiff`, `RiffZuLang`, `KeinPcm(3)`, `BreiteNicht16(8)`, `SampleRiss` …) —
  Längen werden **gegeneinander** geprüft (RIFF-Feld gegen Pufferende,
  Chunk gegen Pufferende, Datenlänge gegen das Sample-Raster).
* Samples landen als eigene little-endian-Wörter im `Vec` — der Leser
  raet niemals eine i16-Scheibe aus unguenstig gelegten Bytes (kein
  unsafe, keine Ausrichtungsannahme an der Btrfs-Lesestelle).
* `spieler.rs`: reiner Zustand — Position, Promille, Fertig-Meldung;
  Mono dupliziert den Kanal, damit der DMA immer Stereo sieht.
* Goldproben (`tests/wavgold.rs`, 9 Fälle): Roundtrip, Mono-Duplikat,
  zehn Kopf-Fehler Schicht um Schicht, LIST-Chunk dazwischen, leerer
  Inhalt, und die **echte Vorlage**: `login.wav` (PCM16, Stereo, 48 kHz,
  9,6 s) wird rahmenlos gelesen — 921 600 Samples, 460 800 Rahmen.

## Der Ton auf der Platte

`scripts/mkbtrfs.py` traegt jetzt `/ton.wav`: ein deterministischer
440-Hz-Sinus (0,25 s, 8 kHz, Mono, ~4 KB) als Inline-Extent im
Test-Bild. Der Gold-Test `ton_wav_liest_und_rossmedia_dekodiert_ihn`
(`rossbtrfs/tests/goldbild.rs`) laesst **Leser und Decoder an denselben
Bytes zusammentreffen**: was rossbtrfs aus der Platte holt, muss
rossmedia lesen koennen — zwei unabhaengige Python- und Rust-
Umsetzungen desselben Formats, die sich treffen, nicht selbstbehaupten.

Lektion dabei: das RIFF-Feld zaehlt **alles nach dem Doppelwort
„RIFF"+Groesse** — 36 + Daten, nicht 36 + Daten − 8. Ein um 8 zu kleines
Feld kippt den Fall von `DatenFehlt` nach `RiffZuLang`; der Goldtest
hat den Fehler im Bild erwischt, nicht erst der Kernel.

## `mod media` — das Andock im Kernel

1. **Datei:** `disks::datei_lesen(bs, "/ton.wav")` — Platte fuer Platte
   ueber GPT → Ross-Slot-Plan → Btrfs (erst Slot A, dann B); Stuecke
   ueber 16 MiB gibt der Leser nicht heraus. Lektion uebernommen:
   das Trait traegt `&dyn BlockDevice`, nicht `&UefiDisk`.
2. **Dekodieren:** jede Ablehnung wird mit Grund gedruckt, nie geraten.
3. **§22:** die Mischer-Spur dockt nur mit `audio` in der Allowliste der
   Klasse an — `Latency::Buffered`, damit Vorfuellen ohne Pacing-Zwang
   ehrlich moeglich ist.
4. **Controller:** eigener PciIo-Ring (M2-14-Lektion: nur `GetProtocol`,
   nie Exclusive-Open), dann `hda::UefiGeraet::neu` — dieselbe Naht,
   zweiter Blick, kein geteilter Zustand.
5. **Fuellen:** je Periode speist der Spieler bis zu 512 Rahmen in die
   Spur, der Mischer zapft 1024 Proben ab — der DMA sieht nur Mischwerk.
   Am Stueckende liefert der Mischer Stille und zaehlt Underruns honest
   mit (die Zeile nennt sie).
6. **Verzehr:** gepocht wird gegen die **Controller-Wanduhr** (3 s
   Budget), bis `Umlaeufe · PUFFER_B + LPIB ≥ Rahmen × 4 Byte` gilt.
   Lektion aus dem ersten Lauf: unter QEMU-TCG vergeht DMA-Verzehr
   langsamer als jede Schleifenrate — ein Iterationszaehler ist kein
   Taktgeber, die Wanduhr ist es. Der Fehlschlagsfall heisst benannt
   `ton.wav STUCK — nur X B von Y B verzehrt`.

## Was dieser Meilenstein **nicht** tut

* **Kein Resampler.** Der Stream laeuft fest mit 48 kHz; die 8-kHz-
  Uebungsdatei spielt deshalb sechsfach schneller (Tonhoeher +6 Oktaven
  minus etwas). Fuer den Beweis gleichgueltig, fuer das Ohr nicht: die
  echte Login-Vorlage ist bereits nativ 48 kHz und spielt korrekt.
  Lineare Resample-Stufe folgt mit dem ersten Verbraucher, der es
  braucht.
* **Kein Stream ueber UDP.** Die Verpackung wuerde an
  `rossnet::paket` andocken; sie braucht aber einen echten Verbraucher
  (Gegenstelle mit Port), der erst mit M3-6/M3-7 kommt.
* **Kein Login-Ton — noch nicht.** `login.wav` liegt als Vorlage im
  Repository (`rossmedia/testfixtures/`, Original:
  `.share/ross/export/login.wav`) und ist im Goldtest bewiesen; am
  Desktop nach erfolgreichem Login spielt sie **M3-7** (Installer +
  Login), sobald der Login-Pfad existiert. Dafuer muss die Datei als
  echtes Stueck auf der Btrfs-Root liegen — der Installierer schreibt
  sie, das 3-MiB-Testbild faasst 1,8 MB nicht.

## Abnahme (M3-5)

* 9 Goldproben `rossmedia` + 8 Goldproben `rossbtrfs` (inkl. Ton-Kette)
  grün; Workspace-Suiten grün; Clippy/Fmt sauber; UEFI-Bau sauber.
* QEMU-Boot (`scripts/boot-qemu.sh`, Exit 0) mit neuem Tor in Boot 3:
  `Medien (8086:2668): ton.wav gespielt — … B von 8000 B verzehrt,
  LPIB …, Umlaeufe …` — der Verzehrszaehler hat das Stueck ganz
  verbucht, sonst STUCK-Zeile und Exit 1.
* Screenshot-Beweis (Boot 1): die Spielerkarte malt zu M3-5-Zeiten
  zuletzt; seit M3-6 folgt ihr die Filmkarte als Schluss-Blt
  ([docs/16](docs/16-video-pfad.md)). Bewiesen bleibt dieselbe Zeile:
  `Spielerkarte gemalt — 320x72 bei (480,364), Goldbalken bei
  (492,419)`; die Pixelprobe liest Gold (224,176,48) am benannten
  Balkenpixel und Koerpergrau (42,42,56) darunter — Lage aus der
  seriellen Zeile, nicht aus dem Kopf. Das Boot-Skript wartet kausal
  auf die Kartenzeile, nicht auf Sekunden.
