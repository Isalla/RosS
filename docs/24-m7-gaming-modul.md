# M7 — Gaming-Modul + Launcher: Arbeitspakete

Ziel aus docs/00 §13: **Optimierungen + Rust-Launcher auf M5/M6; Spiele
mit Ton sind hartes Abnahnekriterium (`audio`-Andockung, §22).**

## Der Stand, ehrlich benannt (Entscheidung bei Arbeitsbeginn, 2026-12-24)

Die Suche vor dem ersten Kode ergab: **alle Spiel-Regeln existieren
bereits host-geprüft, aber keine läuft im Betrieb.** Konkret:

- Der Broker (`rossmod::ipc`) prüft Capability und AllowListe richtig —
  als In-Process-Bibliothek im Kernel-Selbsttest. Es gibt keine
  laufenden Dienste, die zur Bootzeit einen Port `offer`en.
- Der Mischer (`rossaudio::Mixer`) hat den Realtime-Pfad (512 Frames,
  Underrun-Zähler) und die Andockregel (nur mit Cap `audio`), doch
  jeder Beweis-Nachweis baut sich seinen eigenen Mischer; ein
  **globaler Audio-Dienst existiert nicht**.
- Es gibt **keine Tasks, keinen Scheduler, keinen Timer/IDT, kein ELF-
  Laden** — der Kernel ist ein eindrähtiger UEFI-Loop. Der einzige
  fremde Code, der je lief, ist der M6-Demo-Gast per VMX.
- Die Hülle (`rossshell`) hat Startmenü, Installation und Consent —
  aber **kein `starten()`**; der einzige Startweg endet heute bei
  „startbereit".

Daraus die M7-Entscheidung, in der Logik der M5-Ersetzung:

1. **Spiel = geprüfte Ross-Bibliothek, nicht fremder Prozess.** Ein
   Ross-Spiel (Crate `rossspiele`) ist no_std-Bibliothekskode, den der
   Kernel nach Manifest-Prüfung und Consent **in sich aufnimmt** und
   dessen Spielschleife im Compositor-Takt läuft (Kooperation, wie der
   Desktop heute auch pollt). Kein Loader, kein Scheduler — die
   echte Prozess-Spiel-Laufzeit ist **V2** (docs/00 §13). Das ist eine
   Ersetzung, kein Versteck: §22-Andockung heißt hier *Aufruf über den
   geprüften Crate-Trait*, nicht Socket über Taskgrenze.
2. **Ton = der global Mischer.** Ein persistenter `Mixer` im Kernel
   (Realtime-Latenz), an den das Spiel andockt (Cap `audio` aus seinem
   Manifest); derselbe Mischer speist die HDA-Pumpe. Das ist der
   von docs/02 vorgeschriebene eine Mischer, an den „media player
   (M3), games (M7)" andocken.
3. **Launcher = Hülle + Katalog.** `spiel liste`, `spiel starte NAME`,
   `spiel ende` in der Shell-Hülle über den Spiel-Katalog
   (Manifeste nach `rossmod`-Regeln, Namensregel `game.*`); der
   Desktop-Eintrag im Startmenü ruft denselben Weg (§21: ein
   Aktionsraum, vier Zugänge).
4. **Gast-Spiele (V1-Weg) bleiben Startmenü-Gast.** Der M6-Gast ist
   bewiesen; ein Launcher-Eintrag `gast` kann ihn weiterhin durch-
   reichen (F12 zurück). Eigene Gast-Spiele sind nicht M7-Pflicht.

**Was M7 nicht verspricht (ehrliche Grenzen):** CPU-Pinning/SMP/
Preemption (setzt Scheduler voraus → V2), Fremdbinaries (.rpp-Code
wird nicht geladen → V2), Netzwerkspiele. „Optimierungen" meint in
M7 messbar: Realtime-Latenzpfad, Underrun-Haltung, Bildzeit-Budget des
Spiels — nicht Thread-Politik.

**Später — Onboard-Soundkarte außerhalb des Gasts (Nachforderung des
Autors, 2026-12-24):** Ross soll Ton auch auf echter Onboard-Soundkarte
bringen, nicht nur am QEMU-emulierten `intel-hda` (M2/M6/M7-Beweise) und
nicht nur im Gast. Der native Weg steht schon: `rossaudio::Mixer` →
`rosshda::treiber` (CORB/RIRB, Wiedergabe-DMA, `gesamt_verzehr`). Was
dafür noch fehlt, gehört zu V2 und wird hier nur festgehalten: (a) echte
Codec-Enumeration statt des einen QEMU-Widgets — `GET_CAPABILITIES`/
`CONVERTER_FORM_CAPS` des verbauten Codecs (Realtek/Conexant/IDT …)
auslesen statt annehmen; (b) ein PCI-Backend neben dem UEFI-MMIO-Backend
(`rosshda` kennt heute nur das eine), damit die Karte auch ohne GOP-Timing
des Boot-Schirms ansprechbar ist; (c) Format-Handschlag mit dem Codec
(Fähigkeitsliste, nicht 48 kHz als Fakt); (d) Jack-Erkennung als
E/A-Ereignis. Die Andockform des Masters (Cap `audio`, §22) bleibt
unverändert — die Karte ist unten, das Schild ist oben.

**Später — Studio-Modul (Vorschlag des Autors, 2026-12-24):** höhere
Abtastraten und Tiefen für Kino-Film und Musik mit kristallklarem
Klang (z. B. 96 kHz / 24 Bit). Die Mechanik ist vorbereitet: Das
HDA-Formatwort (`rosshda::verb::Format`) trägt Grundtakt, Breite und
Kanäle bereits als Felder, und der Mischer (`rossaudio`) arbeitet
ratenblind in Frames — je Client gilt ein Format, der Mischer summiert
mit Sättigung. Zu ergänzen wäre ein Format-Handschlag (Client-Wunsch
gegen Codec-Fähigkeit, `GET_PCM`-Fähigkeitsliste des Codecs) und ein
Studio-Crate mit eigenen Capabilityn; es gehört nicht zu M7 und wird
hier nur vermerkt, damit die Andockform es später trägt.

## Arbeitspakete (Reihenfolge ist Pflicht)

| # | Status | Paket | Beweis |
|---|--------|-------|--------|
| M7-1 ✅ | **Crate `rossspiele`**: Spiel-Vertrag (Trait: `schritt`, `zeichne`, `ton`, `tastendruck` — no_std, `forbid(unsafe)`), Katalog (Manifeste nach `rossmod::Manifest`-Regeln, Cap-Prüfung: `game.*`, Klasse `optional`, Cap `audio` Pflicht), erstes Spiel `game.raider` (Spielfeld 320×200, Tastatur, xorshift-deterministisch, ganzzahlige PCM-Erzeugung mit Kappen) | Host-Goldproben grün (2026-12-24): 8 Kern-Tests + Launcher-Weg-Goldprobe (Katalog→Start→Bild→Ton), gleicher Seed gleiches Bild; Workspace 563 Tests |
| M7-2 ✅ | **Globaler Audio-Dienst im Kernel** (`mod klang`): ein persistenter `rossaudio::Mixer` (Realtime, 512er-Kappe = eine HDA-Periode), Andocken nur mit Cap `audio` aus dem Rechtsschild (Manifest → `rossmod::policy::AllowList`), Mischer→HDA-Pumpe (mono-Mischung, unten zu stereo verbreitert); Dienst-Eigenton 440 Hz und Gast-Klang (M6) andocken an **denselben** Mischer und rollen in einem Strom; Underrun-Zähler im Laufbericht | EFI-Bau und Clippy rein (2026-12-24), Workspace 563 Tests grün; Beweiszeilen `Audio-Dienst: Mischer läuft …` / `… B verzehrt, Underruns …`; Sonde im Beweislauf M7-4 |
| M7-3 ✅ | **Launcher**: Befehlsregeln in `rossspiele::befehle` (`spiel liste / starte NAME / ende / status / hilfe` — Konsole und Karte in denselben Worten, §18), Kernseite `mod spiel`: Schleife im Bildtakt (ein Takt = eine HDA-Periode ≈ 11 ms), Ton über den Audio-Dienst (Andockung nur mit dem Manifest-Schild, §22), GOP als Leinwand mit Rücklese-Guard, ConIn als Taste (Pfeile/Enter/F12-Rückweg); Startmenü-Eintrag `spiel.raider` | Host: 6 neue Tests (Parse, Katalog, Zweitstart, Zeitkappe, Rückweg, Eigenende) — Workspace 569 grün (2026-12-24); EFI-Bau und Clippy rein; Volltrieb im Beweislauf M7-4 |
| M7-4 ✅ | **Beweislauf M7**: QEMU-Station: Launcher startet `game.raider`, Spiel bewegt sich (Screenshot-Pixel), **externer Ton-Sondenbeweis** (440-Hz-Analog zu M6-3, `probe.wav`-Verfahren), Rückweg zum Desktop | Beweislauf bestanden (2026-12-24): `spiel: game.raider startet — Ton über den Mischer (§22)` → `389 Rahmen, 794820 B Ton verzehrt, Underruns 0, Bild zurückgelesen` → Boot läuft weiter; Screenshot-Pixelbeweis (Schiffzone belebt, 183 unterschiedliche Feld-Pixel, 111 im Himmel); Sonde: 478,9-Hz-Gleitfenster 3,11 s bei Güte 0,720 (Grundton trägt den Spielerton extern messbar; Dienst/Gast streuen hier nicht hin). Beweise in `.tmp/ross/m7/` (`beweis-m74-final.log`, `probe-m74-final.wav`, `shot-m74-*-final.png`) |
| M7-5 ✅ | **Tor M7** (§13): Sicherheits-/Bug-Audit des M7-Zuwachses (`rossspiele`, Kernel-`mod klang`/`mod spiel`, `rossaudio`-Zuwachs) | Abgeschlossen (2026-12-24): 3 Funde behoben — **F1** Mischer-Ausleihe war im Kernel über den Client-Rückruf gehoben (zwei gleichzeitige `&mut`, gestapelte Anleihen/UB), jetzt kurze Ausleihen; **F2** Mischer ohne Strom-Obergrenze + Mischsumme ohne Sättigung (`STREAMS_KAPPE` 32, `saturating_add`/`saturating_mul`); **F3** `klange`-Liste ohne Kappe (`KLANG_KAPPE` 32, `ton` räumt Verstummte → totes Spiel endet in leerem PCM). Freigegeben: `parse` ohne Byte-Slicing, `zeichne_rahmen` begrenzt + GOP-`blt`-Ränder, Katalog Deny-by-default, `forbid(unsafe)` in den neuen Crates, kein neues Fremd-Crate, keine Repo-Skript-Änderung. Workspace **579 Tests grün**, Host- und EFI-Clippy rein, Funde in [`docs/23`](23-sicherheits-modell.md) |
