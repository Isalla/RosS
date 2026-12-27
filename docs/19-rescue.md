# Rescue: Werkzeug und Mini-Build (M3-8)

Zu §9 (Rettungsstand und Rescue-Pflichten: Hauptsystem read-only
einhaengen, Rollback, defektes Modul deaktivieren, Diagnose, signierte
Pakete nachladen). Der Rettungsstand ist ein **Zustand** (A/B-Slot, §8) —
Rescue ist das **Werkzeug**, das ihn wiederherstellt, wenn der Boot es
selbst nicht mehr schafft.

## Zwei Kisten, eine Wahrheit

- **`rossrecovery`** — die reine `no_std`-Logik auf dem
  `rossblk::BlockDevice`-Trait, host-geprueft (12 Goldproben):
  `bestand` (Plan + Boot-Zustand + Kontenzahl + Sperrliste; Unlesbares
  wird benannt, nie zu „keins" erklaert), `inventur` (Wurzelverzeichnis
  eines Slots ueber denselben Btrfs-Leseweg wie den Boot, read-only),
  `rollback` (Ziel-Slot aktiv und gut, Versuche null, Generation
  saettierend +1), `sperren` (Modulsperrliste), `paket::pruefen`
  (Signatur → Struktur → Deskriptor in fester Reihenfolge, Stufe benannt).
- **`ross-rescue`** — der Mini-Build als eigenes `.efi`
  (`required-features = efi`, Muster wie der Kernel): Firmware-BlockIO als
  schreibende Ross-Scheibe, Plattensuche ueber GPT-Plan mit State-Rolle,
  Aufnahme und Inventur, dann die Taste: `r` Rollback auf den guten Slot,
  `s` Sperrliste zeigen, `ESC` Ende; Budget 60 s wie die Anschlagtafel.

Der Leihkonflikt BlockIO-Leihgabe vs. `stdin()` um das SystemTable loest
sich wie bei der Anschlagtafel (M3-7d): keine Leihgabe ueber die
Warteschleife — jeder Befehl holt sich das Geraet neu, die Taste wird als
Copy-Wert herausgenommen.

## Die State-Partition traegt mehrere Saetze

| LBA (ab `state.first_lba`) | Inhalt | Urheber |
|---|---|---|
| 0 | Boot-Zustand (`OZT1`) | `rossblk::zustand` |
| 1 | Kontentop (`KONT`) | `rossinstall::nutzer` |
| 2 | Modulsperrliste (`SPER`) | `rossrecovery::sperren` |
| 3 … 34 | Ereignisjournal (Ring, 64 × 256 B) | `rossjournal::ablage` |
| 36 … 67 | Anker-Tafel-Stand (`ROSSAFV1`) | `rossanker::datei` (M21-2-B) |
| 68 … 99 | Anti-Rollback-Boden der Tafel (`ROSSAFB1`) | `rossanker::datei` (M21-2-B) |

Die Grundzahlen 0 bis 2 sind vergeben und bleiben es: Journal wie Tafel
schreiben fail-closed nur in ihrem eigenen Gebiet und nie unter ihre Grundzahl.
Der Rescue **senkt keinen dieser Boeden** — auch nicht den Tafel-Boden: ist der
Stand weg, obwohl der Boden eine hohere `seq` merkt, gilt die Tafel als
unlesbar und niemand beglaubigt (docs/39, M21-2-B).

Alle drei urprunglichen Saetze: Magie + Fassung + CRC ueber den Datensatz + Null-Reservat
dahinter; Null heisst „kein Satz", Muell heisst Fehler — die gefaehrliche
Antwort im Rescue waere eine falsche Entwarnung. Die Sperrliste haelt bis
zu 8 Namen (`a-z 0-9 . _ -`, je 40 Byte), Doppelnamen lehnt der Leser ab.
Ein gesperrtes Modul laedt der Boot nicht mehr, egal woher es kommt — das
ist der §9-Schalter, und er wirkt, ohne das Systembild anzufassen.

## Grundregel: pruefen, schreiben, zuruecklesen

Jeder Schreibvorgang gilt erst mit der Ruecklesung
(`Bootzustand::schreibe` und `Sperren::schreibe` bestaetigen selbst). Und
der Rescue **senkt keine Anti-Rollback-Boeden**: `boden_nonce` und
`anhaenge_nonce` bleiben unveraendert — ein Werkzeug, das den Boden
senkte, waere ein Einbrecher mit Schraubenschluessel.

## Werkzeuge von aussen: `sperretafel` und `mkstate --zeigen`

Der Boot-Beweis braucht Fehlerlagen, die kein Boot selbst erzeugt.
`rossrecovery/examples/sperretafel.rs` legt die Sperrliste eines
Plattenbildes durch **dieselbe Bibliothek**, die der Mini-Build liest —
keine zweite Parse-Realitaet. `scripts/mkstate.py --zeigen` liest den
Boot-Zustand als Zweit-Implementierung zurueck (Layout dokumentiert,
CRC geprueft) und verifiziert damit den Rollback am Bild.

## Boot-Beweis (M3-8c, `scripts/boot-qemu.sh`)

Auf einer **Kopie** der Installer-Platte (die Anschlagtafel-Protokolle
bleiben unangetastet): Slot B traegt das Login-Goldbild, der Zustand
haengt auf B (zwei Fehlversuche, Nonce 9 vorgemerkt, Generation 5), die
Sperrliste nennt `netz.e1000`. Dann bootet `ross-rescue.efi` von einer
zweiten ESP (`esp-rescue.img`, dieselbe Fallage `EFI/BOOT/BOOTX64.EFI`).
Bewiesen wird in der seriellen Ausgabe:

- Bestand: `Boot: aktiv B, gut A, Versuche 2/3, Boden 7, anhaengig 9
  (Gen 5)`, `Konten: 2`, `Gesperrte Module: netz.e1000`;
- Inventur (ro) auf dem aktiven Slot B bis zur `login.wav`;
- Taste `s` → `Sperrliste — 1 Modul(e): netz.e1000`;
- Taste `r` → `Rollback auf A — gut A (Gen 6)`, dann `Mini-Build endet`;
- Nachpruefung am Bild: `aktiv=A gut=A versuche=0 boden=7 anhaenge=9
  gen=6` — Boeden unveraendert, Geltung erst mit der Ruecklesung — und
  die Sperrliste liegt unveraendert auf der Scheibe.

## Was folgt

Das Nachladen signierter Pakete ueber Netz (§9) dockt in M3-9 an
(`paket::pruefen` steht bereit, die Krypto-Backend sind wie im
Kernel-Depotweg Platzhalter bis zur Freigabe, docs/08). Seit dem M3-Gate
liest auch der **Kernel** die Sperrliste: `disks::sperren_stand` sammelt
sie ueber alle Ross-Platten ein, der Netz-Treiber bleibt bei
`netz.e1000` zu, Depot- und Ablage-Pakete eines gesperrten Moduls werden
gar nicht erst gelesen (Vorfilter im Dateistamm) bzw. nach der Aufnahme
zurueckgenommen (`vorrat_entnehmen`) — Pruefung und Ruecknahme bleiben
getrennte Stufen. Der Pruefstand beweist es in `boot-qemu.sh` (Zeile
"Netz: netz.e1000 steht auf der Sperrliste"). Was bleibt: der
geschuetzte Firmware-Eintrag `Ross Rescue` auf echter Hardware.

## Architektur-Fragen notiert (2026-12-18, Nutzeranfrage)

Eine Kernel-Fassung fuer x86- **und** ARM64-Kerne zur selben Zeit ist
nicht moeglich
und die Hardware liefert es auch nicht: ein Binary ist ein Instruction
Set, und x86- und ARM-Kerne sitzen nie in einem Paket. Was gemeint sein
kann und was Ross dazu waere — als Follow-ups notiert, nicht als
Meilenstein gesetzt:

- **Heterogene x86-Kerne (P-/E-Scheduling).** Alder-Lake-artige
  Mischungen sind ein ISA, nur verschiedene Kerntypen. Ross koennte
  CPUID/ACPI-Topologie lesen und Faden-Affinitaet setzen — echte
  Scheduling-Arbeit, passend zu M4 (KI auf CPU), kein Architektur-Mix.
- **`arch`-Feld im Modulpaket.** Der ehrliche Weg zu „beide Welten" in
  einer Ablage: der Deskriptor (docs/08, rossmod::manifest) koennte ein
  optionales Architekturelement bekommen; das Paket traefe dann beide
  Binars, der Boot nahm den Build-passenden Zweig und verwirfe den
  anderen mit benanntem Grund. Nur eine Form-Ergaenzung, keine zweite
  Pruefkette — und nutzlich erst, wenn ein zweiter Ross-Rechner
  (aarch64-Build) am Netz haengt: Ross auf beiden Maschinen, verbunden
  per rossnet, ist das Ziel, nicht ein Kernel fuer beide.
