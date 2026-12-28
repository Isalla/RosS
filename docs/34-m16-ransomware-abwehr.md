# 34 — M16: Ransomware-Abwehr — Änderungswächter & Köderfeld (S-2 + S-6; V4 + V8)

**Geöffnet 2026-12-26 — M16-0 und M16-1 sind fertig (2026-12-28, Host +
QEMU-Sturmbeweis); M16-2/M16-3 offen.**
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
| **M16-2** · **Köderfeld (S-6)** | Lockvögel in FS + Explorer (versteckte Köder-Dateien), Tarpits (künstlich verlangsamte Pfade) als **Daten**; Antreffen ⇒ Ereignis ins Journal (V8) | QEMU: ein Lese-/Schreibgang, der einen Lockvogel berührt, erzeugt Journaleintrag; kein legitimer Nutzerpfad läuft in eine Tarpit (Test mit Normal-Explorer-Sitzung) | ⏳ |
| **M16-3** · **Muster-Report (V8)** | Kombination S-2 + S-6 + M15-Funde ergibt eine **Anomalie-Karte** (Konsole/Compositor), speist Journal; Schwellen dokumentiert, nicht versteckt | QEMU: inszenierter Angriff (fremde Quelle + Schreibsturm + Lockvogel) ⇒ eine Karte, mehrere Journal-Einträge, Rechner bleibt bedienbar | ⏳ |

## Bezug zu Bestand und Toren

- Nutzt Ross' eigenen Schreibpfad (`rossmappe`, M16-0 — **kein** Btrfs-Schreibweg,
  `rossbtrfs` bleibt read-only by design), `rossjournal` (M14), die Modulsperrliste
  `rossrecovery::sperren` (§9, dieselbe Liste, die der Rescue senkt),
  `rossdisplay`/Compositor (Meldung), `rossrescue` (offener Weg). **Keine** neue
  Vertrauensgrenze; ergänzt V4 um die fehlende aktive Hälfte.
- Erfüllt docs/23 V4(b) und S-2 (M16-1); S-6 bleibt bis M16-2 ⏳.

## Schwellen und Kappen (dokumentiert, nicht versteckt)

Alle Werte sind `pub`-Konstanten in `rossmappe`; keine Laufzeit-Verstimmung:

| Wert | Zahl | Ort | Bedeutung |
|---|---|---|---|
| `waechter::FENSTER_MS` | 30 000 ms | `rossmappe/src/waechter.rs` | Zeitfenster, in dem der Wächter zählt |
| `waechter::KAPPE` | 64 | ebd. | Taten je Akteur im Fenster ⇒ Sturm bei Kappe + 1 |
| `waechter::MAX_VERURSACHER` | 16 | ebd. | harte Obergrenze der Akteursliste (Überlauf ⇒ Sturm, nie Stille) |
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
