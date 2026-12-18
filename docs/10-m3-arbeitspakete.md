# M3 — Arbeitspakete (Shell + Apps + Ersteinrichtung + Rescue)

§13 macht M3 zum bisher grössten Meilenstein: Desktop, Startmenü, Explorer,
Einstellungen, Modul-/Programmverwaltung, Paketmanager; Installer
(Nutzer/Rollen) + Login; Rescue-Mini-Build; Medien-Abnahme (Musikspieler
Dateien + Streams, Video GOP mit syncronem Ton) → „Rechner läuft als
Medien-PC". Ross bleibt treu zum M2-Bewährten: **erst reine no_std-Logik
mit Goldtests auf dem Host, dann Andock im Kernel, dann Boot-Abnahme.**
Das Headless-Target (§18) ist schon jetzt der Beweis-Zwilling: jede
Aktion braucht ihr CLI-Gegenstück (Konfig-Parität) — die Abnahme darf
deshalb grossenteils kopflos erfolgen, der Desktop wird zusätzlich am
Screenshot bewiesen.

## Reihenfolge der Pakete

1. **M3-1 ✅ — `rossshell` (Domänenmodell).** Sitzung + Targets (§18),
   App-Raster mit Startmenü und den §10-Regeln (Standard-Nutzer
   installiert/entfernt `standard`/`optional` selbst, `system`/`core`
   nur Admin bzw. nie — mit lesbarem Grund), Verknüpfungen als
   Nutzerordner-Dateien (§19, verschwinden mit dem Nutzer),
   deterministische Fallback-Icon-Farbe (§19: gleicher Name → gleiche
   Fläche), Explorer-Sichtbarkeit nach Rolle (§6), Einstellungs-Schema
   mit Konfig-Parität (§18). Reine Logik, Goldtests.
2. **M3-2 ✅ — `rossdisplay` (Compositor minimal).** a11y-Baum
   (`rossgui`) → linearer Framebuffer: eigener Bitmap-Font
   (Ross-Design, GPL-rein), Rechtecke/Fokus, ein Fenster-Stapel.
   Host-Goldtest: erwartete Pixel.
3. **M3-3 ✅ — Kernel-Andock Desktop.** GOP-Framebuffer + SimpleText-
   Eingabe → `rossshell`-Zustand sichtbar und bedienbar; Abnahme:
   QMP-Screenshot zeigt Startmenü nach Tastendruck — bewiesen durch
   Rücklese-Guard, drei serielle Tore und Pixelprobe
   ([docs/13](docs/13-desktop-andock.md)).
4. **M3-4 ✅ — Netzwerk-Stack (`rossnet` wächst).** ARP → IPv4/UDP/TCP
   (pure Logik + Mock); Stream-Auftritt erst damit möglich. Abnahme:
   11 Paket-Goldproben + Echo durch den Mock-Ring + UDP-Rahmen per DD
   über den echten e1000-Ring ([docs/14](docs/14-udp-ring.md)).
5. **M3-5 — `rossmedia`: Musikspieler.** ✅ WAV (16-Bit-PCM) dekodieren
   → `rossaudio`-Mischer → `rosshda`-DMA; `ton.wav` von der Btrfs-Root
   (Goldbild + Kernel-Selbsttest), 9 Goldproben inkl. echter Vorlage
   `login.wav`; Verzehrsnachweis `Umlaeufe·Ring + LPIB ≥ Inhalt` und
   Spielerkarte als letzter Blt mit Pixelprobe — Boot Exit 0
   ([docs/15](docs/15-media-pfad.md)). Stream über M3-4 folgt mit dem
   ersten Gegenstellen-Verbraucher.
6. **M3-6 — `rossvideo`: GOP-Pfad.** ✅ Intra-Frame-Decoder (MJPEG-
   Teilmenge) + Chronometer-Sync auf `audio`-Takt; Abnahme: bewegtes
   Bild mit syncronem Ton am Screenshot-Stichprobe — drei
   JPEG-Blenden von der Btrfs-Root (Zweit-Implementierung
   `scripts/mkmjpeg.py`, 10 Goldproben), Blendenwechsel am
   Audio-Verzehrszähler, Filmkarte als letzter Blt mit Blauprobe,
   Boot Exit 0 ([docs/16](docs/16-video-pfad.md)).
7. **M3-7 — Installer + Ersteinrichtung + Login (§10).** ✅ Ross-Layout
   auf leere Platte (GPT+Slots+Depot über den eigenen NVMe-Schreibweg
   M2-12), geleiteter Flow (Disk → Admin → Nutzer/Rollen → Zeit/Land →
   Ziel), Login Konsole + grafisch je Target. Nach erfolgreichem
   Desktop-Login spielt der Player `login.wav` von der Btrfs-Root
   (Vorlage: `.share/ross/export/login.wav`, PCM16 Stereo 48 kHz, 9,6 s
   — im Decoder-Goldtest bewiesen; der Installierer übernimmt sie als
   echtes Stück auf das Zielvolumen). Teilpakete:
   **M3-7a** ✅ `rossinstall` — GPT-Schreibweg auf den Block-Trait,
   Inhalte-zuerst-Reihenfolge, Nachprüfung, Boot-Zustand,
   Nutzer-Kontentop (SHA-256-Eigenbau nach FIPS 180-4, Norm-Vektoren;
   salted iterierte Kette als benannter KDF-Platzhalter mit Runden-
   Kappe gegen DoS); 12 Goldproben auf RAM-Scheibe.
   **M3-7b** ✅ `fluss` — geführter Flow als reiner Zustandsautomat
   (fünf feste Schritte, Antwort auf falschem Schritt ist Fehler;
   Betriebsplatte nur mit Bestaetigung; Passwort-Schwellen 8–64,
   Name-in-Passwort in beide Richtungen ab; Salz je Konto aus
   Bootquelle gemischt; Flow verbraucht sich bei Ausfuehrung —
   auch im Fehlerfall, kein Blindnachschlag; kein `Clone`, eigenes
   `Debug` ohne Klartext, `Drop` ueberdeckt die Klartextfelder);
   9 Goldproben.
   **M3-7c** ✅ `anmeldung` — Login-Maschine als reiner Zeichen-Automat
   (Konsole und Desktop teilen dieselbe Maschine, §18; Nutzerfeld nur im
   Zeichenset der Kontonamen; Verriegelung nach 5 Fehlschlaegen bis
   Neustart; Kennwortfelder bei Erfolg, Escape und Aufgabe mit Nullen
   ueberdeckt, `Debug` ohne Klartext), Kernel-Andock: Kontentop-Findeweg
   ueber BlockIO → UefiDisk → Slot-Plan → State-LBA, Login-Karte 360×96
   mittig (Caret als Block, Punkte statt Kennwort, Statuszeile) oder
   Konsolen-Echo, `login.wav` nach gelungener Anmeldung durch denselben
   DMA-Weg wie der Beweiston (Wanduhr-Budget jetzt Aufrufer-Sache: 12 s),
   Schlusskarte als letzter Blt. Goldbild: `scripts/mkbtrfs.py --login`
   legt die WAV als erstes mehrsektriges REG-Extent ab (451
   Pruefsummen-Steine, Bild waechst auf 5 MiB) — eine gebogene Byte bricht
   mit `Pruefsumme`; 5 Goldproben der Anschlagtafel
   ([docs/17](docs/17-anmeldung-und-login.md)).
   **M3-7d** ✅ Boot-Beweis auf leerer Platte: `rossinstall/examples/
   plattenbauer.rs` baut die Zielplatte durch denselben gefuehrten Flow
   (kein Skript legt hinterruecks Partitionen an) und prueft das geschriebene
   Kontentop zurueck; `scripts/qmp-tippen.py` tippt echte Zeichenfolgen ueber
   QMP (unbekanntes Zeichen = Abbruch, kein Rateversuch). Drei Boote in
   `scripts/boot-qemu.sh`: Anmeldung an der Karte (Kontentop gelesen,
   `login.wav` durch den HDA-DMA: 460 800 Rahmen, 1 843 200 B verzehrt,
   0 Underruns), fuenf Fehlschlaege verriegeln bis zum Neustart, Anmeldung
   an der Konsole ohne GOP (§18-Beweis-Zwilling). Pixelbeweis: Rand,
   Koerper und Grund der Schlusskarte an den Stellen, die die serielle
   Zeile selbst nennt — die Karte wird nachgeprueft, nicht geraten
   (Aufloesung 1280×800 getroffen, Koordinaten dynamisch gelesen).
8. **M3-8 ✅ — Rescue-Mini-Build (§9).** `rossrecovery` als eigener
   signierter Build + geschützter Boot-Eintrag: Hauptsystem ro
   einhängen, Slot-Rollback, Modul deaktivieren, Diagnose, Nachladen
   über Netz. (Nachladen über Netz dockt in M3-9 an — `paket::pruefen`
   steht; der Kernel, der die Sperrliste beim Modul-Boot konsumiert,
   und der Firmware-NVRAM-Eintrag folgen mit dem M3-Gate.) Teilpakete:
   **M3-8a** ✅ `rossrecovery` — das Werkzeug als reine `no_std`-Logik
   auf dem Block-Trait, host-geprüft: `bestand` (Plan + Boot-Zustand +
   Konto- und Sperrliste, Schäden benannt statt verschwiegen),
   `inventur` (Wurzelverzeichnis eines Slots über denselben Btrfs-Leseweg
   wie der Boot), `rollback` (Ziel-Slot aktiv und gut, Versuche null,
   Anti-Rollback-Böden unverändert, Geltung erst nach Rücklesung),
   `sperren` (Modulsperrliste als eigenes LBA 2 auf der State-Partition —
   Magie/Fassung/Reservat/CRC wie das Kontentop, Namen streng, Doppelung
   abgelehnt), `bericht`/`rollen_text` (Diagnose-Text), `paket::pruefen`
   (Signatur → Struktur → Deskriptor, Stufen benannt); 12 Goldproben.
   **M3-8b** ✅ `ross-rescue` — der Mini-Build als eigenes `no_std`/`no_main`
   `.efi` (zweiter Bootneben dem Kernel): Firmware-BlockIO als schreibende
   Ross-Scheibe, Platten suche über GPT-Plan mit State-Rolle, Aufnahme +
   Inventur (ro) + Taste (`r` Rollback, `s` Sperrliste, ESC Ende, Budget
   60 s); Leihkonflikt-Muster wie die Anschlagtafel — nichts über die
   Schleife halten.
   **M3-8c** ✅ Boot-Beweis im Volltrieb: `ross-rescue.efi` bootet von
   zweiter ESP auf einer Kopie der Installer-Platte — haengende Lage
   (aktiv B, gut A, Versuche 2/3, Gen 5) erkannt, Inventur read-only bis
   zur `login.wav`, Sperrliste `netz.e1000` am echten Medium gezeigt,
   Rollback per Taste mit Ruecklesung am Bild bewiesen
   (`aktiv=A gut=A versuche=0 boden=7 anhaenge=9 gen=6` — Boeden
   unveraendert). Der geschuetzte Firmware-Eintrag auf echter Hardware
   folgt mit dem M3-Gate; das Host-Werkzeug `sperretafel` und
   `mkstate.py --zeigen` halten die Nachpruefung secondengut
   ([docs/19](19-rescue.md)).
9. **M3-9 — Modul-/Programmverwaltung + Paketmanager (UI + CLI).**
   Rechtklick-Pfade aus §10, Ersteinrichtungs-Dialog (§17 Konsent),
   Paket-Operationen über `rossmod`-Depot. Teilpakete:
   **M3-9a** ✅ `rosspaket` — die Brücke vom Paket-Byte zum App-Raster
   als reine `no_std`-Logik, host-geprüft (10 Goldproben): `verlag`
   (Vertrauensanker §15: Herausgeber nur über den beglaubigten
   Signaturschluessel, nie aus Name/Endung), `angebot` (feste Kette
   Signatur → Struktur → Verlag → Deskriptor → Manifest;
   Namens-Zwist-Prüfung Deskriptor↔Manifest; Kernel-Paket mit Manifest
   ist unplausibel), `konsent` (§17: Entscheidung bindet an den gezeigten Stand —
   neue Capabilities entwerten das alte Ja; strenge Textform, Muell ist
   Fehler, nie stiller Konsent), `verwaltung` (Vorrat nur nach Aufnahme;
   §10 durch `rossshell`: Nutzer installiert standard/optional selbst,
   Systemweites nur Admin, core/system nie entfernbar — Grund ist die
   Klasse; Kernel-Paket bleibt dem Update-Weg §8), `befehle` (CLI-
   Gegenstück §18: derselbe Grund in demselben Wort, `nein:`-Zeile statt
   Schweigen). `rossshell` bekam `bereit_melden` (§17-Echo) und
   Lese-Zugriff `apps()/find_app()`; `startmenue` filtert weiter auf
   bereite Apps.
   **M3-9b** ✅ Kernel-Andock: `mod pakete` liest die Paket-Bytes von der
   Scheibe (Depot-Partition mit CRC-Gegenprüfung, `/Pakete/*.rpp` über
   die Btrfs-Leser), legt den Vorrat durch `rosspaket::aufnehmen` an und
   übt §10 durch die Huelle — die Konsole (§18) antwortet wortgleich auf
   dem Leitstand. Erststart-Wächter vor und nach dem Konsent; die
   Konsent-Karte (§17) braucht eine echte Taste (`j`/`n`), ohne Antwort
   bleibt das Programm zu, der ohne GOP sitzt antwortet per Befehl.
   Pixelrücklese der Schlusskarte wie bei Login und Desktop. UEFI-Bau
   und -Clippy unverändert sauber.
   **M3-9c** ✅ Boot-Beweis: die Pruefstand-Platte traegt die Ablage —
   `scripts/mkpaket.py` ist die Zweit-Implementierung des RPP1-Layouts
   (derselbe dokumentierte Platzhalter-Digest wie `mkupdate.py` und
   `nvme::Platzhalter`, Schluessel `verlag-1`), `mkbtrfs.py --pakete`
   bettet `spiele.raider.rpp` (optional, Capabilities display+audio) und
   `werkzeug.platte.rpp` (system) als Inline-Extents unter `/Pakete` ein;
   der Installer schreibt sie mit dem Systembild auf die echte Platte.
   Host-Pin `rosspaket/tests/paket_bild.rs` haelt genau diese Bytes an
   die ganze Kette (Btrfs-Leser → Aufnahme → §10 → §17), das Goldbild
   bleibt byte-identisch (nur `--pakete` wachst). Serientore in
   `boot-qemu.sh` beweisen beide Wege: Karte mit echter `j`-Taste per
   QMP inkl. Pixelprobe UND Timeout „bleibt zu" (§17: Schweigen ist
   kein Ja) UND Konsole-Pfad mit `konsent NAME ja` (§18-Paritaet),
   dazu die §10-Ablehnung „systemweiter Eingriff braucht Admin".
   Nebenbefund behoben: Poll-Schleifen mit `stall()` driften auf diesem
   QEMU-Grund um Faktor ~10 (gemessen 119 s fuer ein 12-s-Fenster) —
   das Konsent-Budget haelt jetzt die Wandzeit ueber echte Ereignisse
   (ConIn-Warte-Ereignis + relativer Timer), Pollen bleibt Notpfad.
   Zweiter Nebenbefund: der HDA-DMA verzehrt auf diesem Grund nur bei
   ~80 % der Wanderzeit — das harte 12-s-Budget des Gruessungsklangs
   ließ 9,6 s login.wav immer bei ~97 % „STUCK" stehen (zwei Laeufe,
   fast identische 1,79 MB von 1,84 MB). Das Budget errechnet sich jetzt
   aus der Stuecklaenge (doppelte Dauer + 5 s Rand); der Volltrieb zeigt
   seither vollen Verzehr: 1843200 B von 1843200 B, Umlaeufe 450.

Gate (§13, nach M3-9): der Sicherheits-/Bug-Check des M3-Zuwachses
(`f27b8a9..HEAD`, ~15 000 Zeilen) fand und behebt:

1. **rossnet-Leser**: die reine API (`udp_lesen`/`tcp_lesen`) konnte bei
   einer >1514-B-Scheibe mit übergroßem `gesamt` in eine Rahmenteilung
   laufen, die die Datei-Doku als „nie ein Panic" verspricht — der
   Live-Pfad war durch den Treiber-Clamp (0 < laenge ≤ 256) längst
   sicher, aber die Klammer `gesamt > RAHMEN_MAX - ET_KOPF_B` sitzt now
   in beiden Lesern; Goldprobe `uebergrosses_gesamt_ueberlebt_ohne_panic`.
2. **Depot-Rand**: die Kommentar-Zusage, die Sektorenrundung passe
   „stets" in die Partition, galt am Rand nicht (paket_len knapp unter
   Kapazitaet); die Blockebene faengt es mit OutOfRange sauber ab — der
   Kommentar nennt jetzt die echte Garantie aus `kopf_lesen`.
3. **§9-Verbrauch**: der Kernel liest die Sperrliste endlich selbst —
   `disks::sperren_stand` ueber alle Ross-Platten (State-LBA
   pruefend addiert), der Netz-Treiber prueft vor der Suche, die
   Ablage-Lesung filtert im Dateistamm, und das Depot-Angebot wird nach
   der Aufnahme zurueckgenommen (`Verwaltung::vorrat_entnehmen`,
   Host-Goldprobe). Pruefen und Entscheiden bleiben getrennte Stufen.
   Der Pruefstand schreibt die Liste mit `sperretafel` auf die
   Installer-Platte; Boote beweisen Liste, „Treiber bleibt zu" (Karte
   und Konsole) und unangetasteten Login-Pfad bis `login.wav`.

Dazu Hygiene: die sechs alten Clippy-Warnungen des Kernels sind
geraeumt (`as_chunks_mut` ×2, begruendetes `too_many_arguments` ×2,
Einheit-`let` der Poll-Stalls ×2). Unsafe-Inventur: drei neue Stellen
im Kernel, alle belegt; alle Bibliotheken bleiben `forbid(unsafe_code)`.
Nachbarschaft geproeft und fuer gut befunden: rossinstall (Anmeldungs-
Kappen 32/64, Drop-nullt Klartext, Scheiben-Raender geprueft),
rossrecovery (sig-→Struktur→Deskriptor-Reihenfolge, Key-ID-Paritaet
mit rossmod), rossdisplay/rossshell/rossmedia (leerer Stapel, Division,
saturierende Rechnungen), Skripte (keine destruktiven Pfade, alles
quotiert). Follow-ups notiert (docs/19): P/E-Scheduling, `arch`-Feld.
Host-Gate: 308 Tests, Clippy 0 (Host und UEFI), CJK 0, Volltrieb EXIT=0.
README-Tafel: M3 ✅.

Siehe [`docs/11-shell-domane.md`](docs/11-shell-domane.md) für die
Domänenregeln von M3-1, [`docs/12-compositor.md`](docs/12-compositor.md)
für Font/Fläche/Stapel von M3-2,
[`docs/13-desktop-andock.md`](docs/13-desktop-andock.md) für die
Andock-Lektionen von M3-3 und
[`docs/14-udp-ring.md`](docs/14-udp-ring.md) für die Paketschicht von
M3-4.
