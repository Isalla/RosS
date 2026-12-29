# 34 — M16: Ransomware-Abwehr — Änderungswächter & Köderfeld (S-2 + S-6; V4 + V8)

**Geöffnet 2026-12-26 — M16-0 bis M16-3 sind fertig (2026-12-28/29, Host +
QEMU-Sturm-, Köderfeld- und Muster-Beweis).**
Meilensteintafel zu **S-2** (Änderungsraten-Wächter) und **S-6** (Köderfeld)
aus [`docs/23`](23-sicherheits-modell.md). Beide hingen nie an Krypto, sondern
am Journal (M14) und an der FS-Schicht; sie sind jetzt andockbar.

## Warum (die Lücke)

**V4 (Ransomware-Bremse)** hat bisher nur die *Hälfte* (a): A/B-Update,
Nonce-Boden, State-Partition, Rescue. Die *aktive* Hälfte (b) fehlt: ein Wächter,
der das **Verschlüsselungsmuster** (viele neue Dateien, Umbennungen, neue Endung,
klein Löschquotient) **erkennt und sperrt**, bevor Daten verloren sind.
**V8 (Täuschungsfeld)** — Lockvögel/Tarpits gegen KI-gesteuften Zugriff — ist
nur Entwurf. docs/23 listet S-2/S-6 ⏳ „vor dem M6-Tor"; der M6-Tor ist vorbei,
die Pakete sind überfällig.

## Grundlegende Entscheidung (festgelegt)

- **Gegen Ross' eigenes Dateisystem, nie gegen fremde Systeme.** Beweis ist ein
  **Ross-Skript**, das 1000 Schreibvorgänge feuert und beim Namen genannt wird.
  Kein Scanner gegen Windows/Linux-Platten (§17, Abwehr auf eigenem Boden).
- **Sperre, nicht Vernichtung.** Der Wächter setzt eine **Auto-Sperre auf den
  Verursacher** (Aktor/Modul), meldet auf **Konsole + Karte** und lässt den
  **Rescue-Weg offen** — nie Daten löschen, nie boot blockieren.
- **Wächter sitzt in Ross' eigener Dateiablage (Mappe, Crate `rossmappe`)**,
  zählt Raten pro Zeitfenster mit **festen Kappen** (kein unbegrenzter Zähler);
  meldet an `rossjournal`. *Abweichung vom Plan (2026-12-28):* `rossbtrfs` ist
  by design ein **reiner Leseweg** — ein Wächter braucht einen Schreibpfad, den
  er beherrscht. M16-0 legte dafür die Mappe an: append-eigene Datensätze auf
  der State-Partition, dieselbe fail-closed-Lesebahn wie Kontentop/Sperrliste
  (Magie, CRC, Null-Reservat, Rücklesung, Dual-Verzeichnis A/B).
- **Köder sind Daten, keine Fallen für Unbeteiligte:** Lockvogel-Dateien und
  Tarpits gehören Ross' eigenem FS/Explorer; ihr Antreffen ist ein **Ereignis**,
  kein Grund, einen Nutzer zu bestrafen.

## Die Arbeitspakete

| Paket | Inhalt | Abnahme | Stand |
|---|---|---|---|
| **M16-0** · **Eigener Schreibpfad (Vorarbeit)** | Crate `rossmappe`: Dateiablage auf der State-Partition (LBAs 128–1184, hinter Journal/Tafel/Boden), append-eigene Datensätze nach Kontentop-Muster; `rossbtrfs` bleibt der reine Leseweg | Host: anlegen/lesen/löschen (Grabmal)/Riss-Test (CRC, Dual-Verzeichnis A/B), jede Absage benannt (S-3); Geometrie per Const-Assert | ✅ |
| **M16-1** · **Änderungsraten-Wächter (S-2)** | Zähler je Akteur im Mappen-Schreibpfad: neue Dateien / Umbennungen / Überschreibungen / Löschungen über Zeitfenster; überschreitet ⇒ Auto-Sperre auf der Modulsperrliste + Konsole + Journaleintrag; Boot-Vorbelegung aus der Scheiben-Sperrliste | Host: Ross-Skript mit 1000 Schreibvorgängen ⇒ Wächter nennt es beim Namen, sperrt Verursacher, Rescue bleibt offen; legitimer Schub unter Kappe ⇒ keine Sperre; Sperre übersteht Wiederöffnung. QEMU (`scripts/sturm-qemu.sh`): Sturm auf Befehl `M` — 64 ergangen, ab Kappe+1 abgesagt und **nicht geschrieben**, Auto-Sperre mit Rücklesung, Boot 2 vorbelegt (0 Taten lassen), Beute bleibt lesbar | ✅ |
| **M16-2** · **Köderfeld (S-6)** | Lockvögel in Ross' eigener Dateiablage (Satz-Kennzeichnung `FLAG_KOEDER`, `lege_koeder`/`tritt_bei`/`lies_als`), Tarpit als **Verzögerung** je Leser (`koeder_treffer`/`hemmzeit`, 50 → 100 → 200 ms … Kappe 2000 ms), Antreffen ⇒ Journaleintrag (`Art::KoederTreffer`) | Host (`tests/koeder.rs`, 12 Tests): Stufen und Kappe, Gegenprobe, Treffer ≠ Tat, Entlassung, CRC-Riss beider Kopien. QEMU (`scripts/koeder-qemu.sh`): Lese-/Schreibgang (`ki-rolle`) trifft den Lockvogel ⇒ Journaleintrag und gestufte Bremsung; **kein legitimer Nutzerpfad läuft in eine Tarpit** (`ross-nutzer` vor und nach allen Treffern bei 0 ms); Köder-Inhalt sagt selbst „Attrappe", Entlassung hebt die Hemmung, Lockvogel überlebt den Neustart, Hemmung nicht; `mappe_stand` weist das Feld auf der Scheibe nach | ✅ |
| **M16-3** · **Muster-Report (V8)** | `rossjournal::muster`: drei Fund-Gruppen (Ausführung, Schreibsturm, Köderfeld) werden über Bitmaske gezählt, ab der Schwelle `GRUPPEN_MIN = 2` (pub, auf der Karte genannt) ergibt das Fenster genau **einen** Report-Satz (`Art::Musterbericht`, Kurzname `Muster`); der Report zählt sich nie selbst (kein Eigenfeuer); Kernel malt die **Anomalie-Karte** (`rossdisplay`) — dieselben Worte auf Konsole, Karte und Journal (§18-Parität) | QEMU (`scripts/muster-qemu.sh`): inszenierter Angriff auf Befehl `A` — Schreibsturm (Wächter stößt 65 Taten ab) und Lockvogel-Treffer geschehen **wirklich**; Ergebnisse: genau **eine** Karte (Pixelprobe an der vom Kern selbst benannten Blauprobe: Gold-Kopf, Rand, Körper, Text), genau **ein** Report-Satz in der Kette (`Verkettung ok (Loeschmuster, Koederfeld, Muster)`), die Funde bleiben eigene Einträge, und der Boot läuft bis zum Serienbericht weiter — **Rechner bedienbar, keine Sperre geschrieben** (`mappe_stand`: Sperrliste leer) | ✅ |

## Abweichungen (dokumentiert, nicht versteckt)

- **Köder sitzen in Ross' eigener Dateiablage, nicht im Btrfs/Explorer.** `rossbtrfs`
  bleibt der reine Leseweg (Schreibpfad verbaut), also liegt der Lockvogel als
  Satz mit Kennzeichnung `FLAG_KOEDER` in der Mappe; eine Explorer-Karte wäre
  M16-3 (Anomalie-Karte), nicht M16-2. Der Nachweis `mappe_stand` liest genau
  diese Scheibe und meldet das Feld.
- **Tarpit ist Verzögerung, nie Sperre.** Der Kernel bremst den Leser über
  `bs.stall` (Mikrosekunden), die Mappe selbst hat keine Uhr; es gibt **keinen**
  `Fehler::Gehemmt`. Ein Leser wird nie abgesagt, sondern nur langsamer — und
  die Verwaltung hebt die Hemmung mit `entschaerfen` wieder auf (Tor 2/4).
- **Die Firmware-Uhr misst die Bremsung nur in Sekunden.** QEMU/OVMF-`get_time`
  zählt im Sekunden-Takt, eine 50-ms-Bremsung ist darin nicht messbar. Der
  Beweis meldet das ehrlich als „von der Uhr nicht messbar bestätigt" statt
  eine Millisekunden-Verzögerung vorzutäuschen (§17: nicht deuten).
- **Volle Akteurtafel bremst nicht, meldet aber.** Ist kein Platz für einen
  neuen Akteur, zählt die Hemmung nicht weiter, doch der Fund bleibt meldefähig
  (fail-offen gebremst, im Journal genannt) — nie wird ein Treffer verschluckt.
- **M16-3: die Karte zählt nur, was das Fenster wirklich trägt.** Der Beweis
  inszeniert Sturm und Lockvogel auf Befehl `A` (S-5 — kein Dienst handelt von
  selbst); eine fremde Quelle zählt **nur**, wenn ihre Sätze tatsächlich im
  Fenster stehen — im Harness-Fixtur ist das nicht der Fall, also meldet die
  Karte ehrlich zwei Gruppen statt drei (§17: nichts erfinden). Der Report
  zählt sich nie selbst mit (kein Eigenfeuer: `Art::Musterbericht` berührt die
  Zählung nicht), und Arten außerhalb der drei Gruppen berührt die Muster-
  Zählung überhaupt nicht. Die Schwelle `GRUPPEN_MIN = 2` steht auf der Karte,
  nicht im Versteckten.

## Bezug zu Bestand und Toren

- Nutzt Ross' eigenen Schreibpfad (`rossmappe`, M16-0 — **kein** Btrfs-Schreibweg,
  `rossbtrfs` bleibt read-only by design), `rossjournal` (M14), die Modulsperrliste
  `rossrecovery::sperren` (§9, dieselbe Liste, die der Rescue senkt),
  `rossdisplay`/Compositor (Meldung), `rossrescue` (offener Weg). **Keine** neue
  Vertrauensgrenze; ergänzt V4 um die fehlende aktive Hälfte.
- Erfüllt docs/23 V4(b), S-2 (M16-1) und S-6 (M16-2: Lockvögel, Tarpit,
  Journaleintrag `Art::KoederTreffer`); mit M16-3 auch die V8-Kartenhälfte —
  Anomalie-Karte und `Musterbericht` (M15-Funde, etwa die Ausführung-Gruppe,
  zählt sie mit, sobald ihre Sätze wirklich im Fenster stehen).

## Schwellen und Kappen (dokumentiert, nicht versteckt)

Alle Werte sind `pub`-Konstanten (Wächter und Köderfeld in `rossmappe`, die
Muster-Schwelle in `rossjournal`); keine Laufzeit-Verstimmung:

| Wert | Zahl | Ort | Bedeutung |
|---|---|---|---|
| `waechter::FENSTER_MS` | 30 000 ms | `rossmappe/src/waechter.rs` | Zeitfenster, in dem der Wächter zählt |
| `waechter::KAPPE` | 64 | ebd. | Taten je Akteur im Fenster ⇒ Sturm bei Kappe + 1 |
| `waechter::MAX_VERURSACHER` | 16 | ebd. | harte Obergrenze der Akteursliste (Überlauf ⇒ Sturm, nie Stille) |
| `waechter::HEMM_GRUND_MS` | 50 ms | ebd. | Hemmung beim ersten Lockvogel-Treffer; Verdopplung je weiteren Treffer |
| `waechter::HEMM_KAPPE_MS` | 2000 ms | ebd. | harte Obergrenze der Hemmung (`checked_*`/`saturating` — nie Überlauf, nie Sperre) |
| `muster::GRUPPEN_MIN` | 2 Gruppen | `rossjournal/src/muster.rs` | Schwelle des Anomalie-Reports: ab so vielen verschiedenen Fund-Gruppen im Fenster ergibt es genau einen Report-Satz und eine Karte; die Zahl steht auf der Karte selbst |
| `waechter::AKTEUR_B` | 24 Byte | ebd. | Nennungsraum der Akteure (a–z 0–9 `. _ -`, wie die Sperrliste) |
| `mappe::MAX_DATEIEN` | 80 | `rossmappe/src/mappe.rs` | Tafelsätze (bewusst **über** der Wächterkappe: ein Sturm reißt vorher ab) |
| `mappe::MAX_DATEI_B` | 16 KiB | ebd. | Dateigrößenkappe |
| `mappe::DATEN_LBAS` | 1024 (= 512 KiB) | ebd. | Datenetat; erschöpft ⇒ `Voll`, benannt, kein Wachsen |
| Geometrie | Verz A +128, Verz B +144, Daten +160..1184 | ebd. | hinter Journal (+3), Tafel (+36) und Boden (+68); Polster bis `KAP` wandert |

Der Wächter zählt **Taten** (melde vor der Tat) — die abweisende Tat ist im
Zähler mitgezählt; was wirklich geschrieben wurde, sagt allein die Mappe
(Stand/Liste, stets mit Rücklesung). Umbenennen und Löschen zählen immer mit
(S-2: Löschquotient ist eine Tat, keine Fußnote).

## §13-Tor (Audit vor Abnahme von M16)

1. **Nur eigenes FS;** kein Pfad liest/scannt eine Fremd-Partition (Windows/Linux)
   — Abwehr nur auf Ross-Boden (§17, Zweck ≠ Recht).
2. **Sperre ist umkehrbar;** Rescue-/A/B-Weg bleibt immer offen; kein
   Datenverlust, kein Boot-Block durch den Wächter selbst.
3. **Feste Kappen** an allen Zählern/Fenstern; `checked_*`-Arithmetik; ein
   Angreifer kann den Wächter nicht durch Zähler-Überlauf blind machen.
4. **Köder sind harmlos;** keine ausführen Falle, kein Strafmechanismus gegen
   Nutzer; Lockvogel-Inhalt ist erkennbar Attrappe.
5. **Jede Aktion im Journal** (M14) — Meldung ist Beweismittel, keine Flucht.
6. **kein unsafe / keine Fremd-Crates.**

## Ein-Satz-Fassung

*M16 ergänzt die Ransomware-Bremse V4 um ihre aktive Hälfte — einen
Änderungsraten-Wächter in Ross' eigener FS-Schicht mit Auto-Sperre, plus ein
Köderfeld aus Lockvögeln und Tarpits (V8) — und meldet jedes erkannte Muster
auf Konsole, Karte und ins Journal, ohne je Daten zu vernichten oder den
Rescue-Weg zu blockieren.*
