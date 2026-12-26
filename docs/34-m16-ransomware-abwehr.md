# 34 — M16: Ransomware-Abwehr — Änderungswächter & Köderfeld (S-2 + S-6; V4 + V8)

**Geöffnet 2026-12-26 — geplant, nach M15 (noch keine aktive Baustelle).**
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
- **Wächter sitzt in der FS-Schicht** (Btrfs-Lese-/Schreibweg), zählt Raten pro
  Zeitfenster mit **festen Kappen** (kein unbegrenzter Zähler); meldet an `rossjournal`.
- **Köder sind Daten, keine Fallen für Unbeteiligte:** Lockvogel-Dateien und
  Tarpits gehören Ross' eigenem FS/Explorer; ihr Antreffen ist ein **Ereignis**,
  kein Grund, einen Nutzer zu bestrafen.

## Die Arbeitspakete

| Paket | Inhalt | Abnahme | Stand |
|---|---|---|---|
| **M16-1** · **Änderungsraten-Wächter (S-2)** | Zähler je Akteur im FS-Schreibpfad: neue Dateien / Umbennungen / neue Endung / Löschquotient über Zeitfenster; überschreitet ⇒ Auto-Sperre + Konsole + Karte + Journaleintrag | Host: Ross-Skript mit 1000 Schreibvorgängen ⇒ Wächter nennt es beim Namen, sperrt Verursacher, Rescue bleibt offen; legitimer Schub unter Kappe ⇒ keine Sperre; Zähler hat harte Obergrenze | ⏳ |
| **M16-2** · **Köderfeld (S-6)** | Lockvögel in FS + Explorer (versteckte Köder-Dateien), Tarpits (künstlich verlangsamte Pfade) als **Daten**; Antreffen ⇒ Ereignis ins Journal (V8) | QEMU: ein Lese-/Schreibgang, der einen Lockvogel berührt, erzeugt Journaleintrag; kein legitimer Nutzerpfad läuft in eine Tarpit (Test mit Normal-Explorer-Sitzung) | ⏳ |
| **M16-3** · **Muster-Report (V8)** | Kombination S-2 + S-6 + M15-Funde ergibt eine **Anomalie-Karte** (Konsole/Compositor), speist Journal; Schwellen dokumentiert, nicht versteckt | QEMU: inszenierter Angriff (fremde Quelle + Schreibsturm + Lockvogel) ⇒ eine Karte, mehrere Journal-Einträge, Rechner bleibt bedienbar | ⏳ |

## Bezug zu Bestand und Toren

- Nutzt Ross' Btrfs-Schreibpfad (`rossbtrfs`), `rossjournal` (M14),
  `rossdisplay`/Compositor (Meldung), `rossrescue` (offener Weg). **Keine** neue
  Vertrauensgrenze; ergänzt V4 um die fehlende aktive Hälfte.
- Erfüllt docs/23 V4(b), V8; S-2/S-6 von „⏳ vor M6-Tor" auf erfüllt.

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
