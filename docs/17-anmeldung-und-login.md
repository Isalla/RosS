# Anmeldung und Gruessungsklang (M3-7c)

Zu §10 (Ersteinrichtung + Login) und §18 (Konsole und Desktop sind
Beweis-Zwillinge). Dieses Dokument haelt die Lehren aus dem Login-Weg fest:
Maschine, Andock, Klang — und was davon schon bewiesen ist.

## Eine Maschine, zwei Ziele

`rossinstall::anmeldung` ist ein reiner Zeichen-Automat: der Kernel schiebt
Tasten hinein, die Maschine antwortet mit `Ereignis` (`Nichts`, `Weiter`,
`Angekommen`, `Abgewiesen`, `Abbruch`). Sie kennt das Kontentop, aber nie
ein Klartextarchiv — das Kennwortfeld wird bei Erfolg, bei Escape und beim
Verriegeln mit Nullen ueberdeckt, `Debug` zeigt nur Feld, Laengen und
Zaehler.

Warum so: Konsole und Desktop sollen sich **identisch** verhalten, und die
Entscheidung muss am Host pruefbar sein, ohne Firmware, ohne GOP. Die
Goldproben in `rossinstall/tests/goldanmeldung.rs` tippen dieselben
Zeichenfolgen, die spaeter QMP sendet. Regeln, die die Maschine haelt:

- Nutzerfeld nimmt nur das Zeichenset der Kontonamen an (`a-z 0-9 _ -`) —
  die Karte zeigt nie etwas, das die Pruefung sicher verwirft.
- Nach `MAX_VERSUCHE = 5` Fehlschlaegen ist der Anlauf fuer diese Boot-Runde
  verriegelt; auch das richtige Kennwort kommt dann nicht mehr durch. Ein
  Anschlagtafel-Sturmlauf endet am Zaehler, nicht am Glueck.
- Escape leert nur das Kennwortfeld: ein Vertippen ist kein Grund, den Namen
  erneut zu tippen.

Der Kernel malt dazu die Karte (360×96 Pixel, mittig — bei 1024×768 sitzt
der linke obere Eckpixel bei (332, 336)) oder Echo an der Konsole: Name
sichtbar, Kennwort als Punkt. Beide Zweige rufen dieselben Texte ab
(`feld_name`, `nutzer_eingabe`, `kennwort_anzahl`, `grund_text`).

## Der Kontentop-Findeweg

Das Kontentop wohnt auf der State-Partition bei
`state.first_lba + KONTO_LBA_ABSTAND` (LBA 1) — der Installierer (M3-7a)
schreibt es dorthin, der Login liesst es von dort. Der Kernel-Findeweg:
BlockIO-Handles suchen → `disks::UefiDisk` (read-only, Medium-Pflicht) →
`gpt::parse` → `plan::resolve` → State-Partition → `Kontentop::lies`.
Drei Ausgaenge, alle ehrlich benannt: kein Top (Erstinstallation steht aus)
→ Anmeldung vertagt; lauter Nullen → auch kein Top; unlesbarer Block →
Meldung, naechste Platte. Ein unlesbares Top ist kein Grund, das Booten
abzubrechen.

## Leihgabe-Falle: Taste gegen Karte

`SystemTable::stdin()` braucht `&mut st`, ein `ScopedProtocol<GraphicsOutput>`
haengt an `&BootServices` aus `st.boot_services()`. Wer beides gleichzeitig
haelt, verliert die Anleihepruefung. Loesung im Kernel-Modul `anmeldung`:
die Taste wird als **Wert** gelesen (`Key` ist `Copy`), die Leihgabe ist am
Ende der Bedingung zurueck, und die Leinwand wird fuer jeden Rahmen neu
geholt und wieder abgegeben. Kosten: ein GOP-Handle und eine Flaeche pro
Anschlag — bei einer Anmeldung, die hoechstens 64 Zeichen dauern soll, ein
preiswerter Tausch.

`Key::Printable(Char16)` traegt das Zeichen, `Key::Special(ScanCode)` hat
keines — Pfeile und Funktionstasten werden still verworfen, statt ein
Nullzeichen in die Maschine zu kippen.

## login.wav: erstes mehrsektriges EXTENT im Goldbild

Die Vorlage (`.share/ross/export/login.wav`, PCM16 Stereo 48 kHz, 9,6 s,
1 843 244 B) liegt als `scripts/fixtures/login.wav` im Repository;
`scripts/mkbtrfs.py --login <wav>` baut sie als echtes REG-Extent in das
Bild: eigener Inode, Verzeichniseintrag, dritter DATA-Chunk bei 3 MiB und
**ein Pruefsummen-Stein je Sektor** (451 Sektoren). Das Bild waechst dafuer
auf 5 MiB; Root A/B tragen je 6 MiB. Ohne die Flagge bleibt das Bild Byte
fuer Byte das alte — die aelteren Goldbeweise (M2/M3) gelten weiter.

Die Goldprobe dreht beide Seiten: `/login.wav` liest bytegleich durch alle
451 Pruefsummen, und ein einziges gebogenes Byte tief in Sektor 200 muss mit
`Pruefsumme` abbrechen. Damit geht erstmals ein echter Grossdatei-Pfad durch
den csum-gepruefen Scheibenweg — `daten.bin` war bisher ein einziger Sektor.

## Spielbudget als Grösse

`media::spiele` kannte nur den 3-Sekunden-Beweiston. Fuer den 9,6-s-
Gruessungsklang traegt der Aufrufer jetzt Titel und Budget mit
(`suche_controller(..., titel, budget_ms, ...)`): das Wanduhr-Budget ist
`24 MHz · budget_ms`, die Iterationskappe waechst mit (6 Mio. Anschläge bei
12 s). Der Greeting-Pfad laeuft ohne Film und ohne Spielerkarte — die
Login-Karte ist das Schlussbild. Klang-Fehlschlaege (keine Datei,
undekodierbar, Mischer lehnt ab, kein Controller) kippen das Boot nicht:
die Schlusskarte nennt „Gruessungsklang entfallen".

## Stand und Rest

Bewiesen (Host): 5 Goldproben der Anschlagtafel, die login.wav-Goldprobe in
`rossbtrfs/tests/goldbild.rs`, der Vollpfad-Selbsttest in `kernel/src/lib.rs`
(Kontentop + login.wav im eingebetteten Bild), UEFI-Bau des Kernels mit
Login-Modul.

Beweisen (M3-7d): `scripts/boot-qemu.sh` baut die Zielplatte durch den
Installierer (`examples/plattenbauer.rs`, kein Skript legt hinterruecks
Partitionen an), tippt per `scripts/qmp-tippen.py` Name und Kennwort,
laesst fuenf Fehlschlaege die Verriegelung holen und meldet die Anmeldung
zusatzlich auf der Konsole ohne GOP. Die Pixelprobe liest die Kartenlage
aus der seriellen Zeile — bewiesen bei 1280×800, nicht geraten.
