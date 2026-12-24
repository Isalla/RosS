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

## Arbeitspakete (Reihenfolge ist Pflicht)

| # | Status | Paket | Beweis |
|---|--------|-------|--------|
| M7-1 ✅ | **Crate `rossspiele`**: Spiel-Vertrag (Trait: `schritt`, `zeichne`, `ton`, `tastendruck` — no_std, `forbid(unsafe)`), Katalog (Manifeste nach `rossmod::Manifest`-Regeln, Cap-Prüfung: `game.*`, Klasse `optional`, Cap `audio` Pflicht), erstes Spiel `game.raider` (Spielfeld 320×200, Tastatur, xorshift-deterministisch, ganzzahlige PCM-Erzeugung mit Kappen) | Host-Goldproben grün (2026-12-24): 8 Kern-Tests + Launcher-Weg-Goldprobe (Katalog→Start→Bild→Ton), gleicher Seed gleiches Bild; Workspace 563 Tests |
| M7-2 | ⏳ | **Globaler Audio-Dienst im Kernel**: ein persistenter `rossaudio::Mixer` (Realtime), Andocken nur mit Cap,mischer→HDA-Pumpe; Underrun-Zähler im Laufbericht | Beweiszeile: `Audio-Dienst: Mischer läuft — …`; Sonde: durchgehender Ton ohne Underrun |
| M7-3 | ⏳ | **Launcher**: `spiel liste / starte NAME / ende` in `rossshell` + Startmenü-Eintrag; Manifest-Prüfung → Consent (`bereit_melden`) → Schleife im Takt; Rückweg-Taste | Host-Tests der Hülle; Volltrieb: Spiel startet aus dem Menü |
| M7-4 | ⏳ | **Beweislauf M7**: QEMU-Station: Launcher startet `game.raider`, Spiel bewegt sich (Screenshot-Pixel), **externer Ton-Sondenbeweis** (440-Hz-Analog zu M6-3, `probe.wav`-Verfahren), Rückweg zum Desktop | Beweiszeilen + Screenshot + Sonde in `.tmp/ross/m7/` |
| M7-5 | ⏳ | **Tor M7** (§13) | Audit, README, Docs |
