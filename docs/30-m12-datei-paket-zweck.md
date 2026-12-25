# 30 — M12: Datei- und Paket-Zweck (Dateibaum mit Bedeutung)

**Geöffnet 2026-12-25.** Dies ist die **Meilensteintafel** zu
[`docs/29`](29-datei-paket-konzept.md). Dort steht das *Was* und *Warum*
(Nachschlagewerk + Spezifikation); hier das *Wie in Schritten*: die
**Arbeitspakete**, ihre **Abnahme** und das **§13-Tor**.

M12 ist ein **Software-Meilenstein** und damit — anders als der geparkte
Hardware-Track M9/M10/M11 — **rein in QEMU und auf dem Host abnehmbar**. Er
öffnet keine neue Hardware-Baustelle und rührt keine GPU-Karte an.

## Abnahmeziel (der eine Satz)

> Ein `.rpp`-Paket deklariert **je Datei** ihren **Zweck** und benennt seinen
> **Starteinstieg**; ein laufendes Programm (Sinnbild: die **RustEngine**) kann
> seinen **Dateibaum nach Zweck** in sein Programm aufnehmen — und das System
> verweigert die Ausführung jeder Datei, die nicht der deklarierte Einstieg ist.

Kern ist die Lücke aus docs/29 Teil 1: bisher kennt RosS nur **Pfad + Bytes** pro
Datei; der Zweck müsste aus dem Namen geraten werden, was §17 verbietet. M12
schreibt den Zweck ins **signierte Manifest** und macht ihn **durchsetzbar**.

## Die Arbeitspakete (Reihenfolge ist der Hebel)

| Paket | Inhalt | Abnahme | Stand |
|---|---|---|---|
| **M12-1** · **`Dateizweck` + Manifest `ross/2`** | `enum Dateizweck` (docs/29 §2.1) einführen; Manifest-Felder `einstieg` und wiederholt `[[datei]]` (`pfad`/`zweck`/optional `sha256`); Parser um **ABI `ross/2`** erweitern; **strenge Regel bleibt**: unbekannter Schlüssel ⇒ abgelehnt, unbekannter `zweck` ⇒ abgelehnt; `ross/1` parst unverändert weiter | `rossmod`-Unit-Tests (Goldproben `ross/1` **und** `ross/2`, Fehlerfälle) | ✅ |
| **M12-2** · **Verzeichnis-Prüfung, fail-closed** | Beim Prüfen eines Pakets gilt: **genau ein** `einstieg`, er zeigt auf eine vorhandene Datei, **jede** Datei des Containers hat einen Zweck, keine Doppel-/Geisterpfade, Verzeichnis deckt die Dateimenge exakt. Verletzung ⇒ Paket **abgelehnt** (fail-closed, Grundregel 1). Signatur deckt das Manifest (und damit die Zwecke) bereits ab ⇒ Zweck-Manipulation ist beweisbar | `container`/`angebot`-Tests; Negativproben: fehlender/mehrdeutiger Einstieg, unbekannter Zweck, getauschte Datei gegen deklarierten Pfad | ✅ |
| **M12-3** · **Datei-Katalog zur Laufzeit** | Aus dem geprüften Verzeichnis einen **Katalog** bauen: `was_ist(pfad) -> Dateizweck` und `dateien_mit_zweck(zweck) -> [pfad]`. **Regel „registriert vs. nur auf Platte"** (docs/29 §2.5): nur deklarierte, signierte Paketdateien erscheinen; Scratch/Nutzerreste haben **keinen** Zweck. Katalog ist eine **Leseansicht** auf das eigene gemountete Paket — **keine** neue Pforte, die der Gast seitlich erreicht (V7) | Host-Tests (Katalog-Abfragen) + eine gast-sichtbare Schnittstelle; Nachweis, dass nicht deklarierte Dateien unsichtbar bleiben | ✅ |
| **M12-4** · **Gast-/Engine-Aufnahme (Abnahmeziel)** | Beweis im Repo: ein **Consumer-Programm** (Sinnbild RustEngine, Fixture) gewinnt seinen Dateibaum über die **echte Prüfkette** (`aufnehmen` → `Angebot::katalog`), zählt nach **Zweck** auf, lädt Assets ohne Pfad-Raten — und **verweigert die Ausführung** jeder Nicht-`Einstieg`-Datei. Das ist der Beleg, dass die (externe) **RustEngine** den Baum so aufnehmen *kann*; die eigentliche Engine-Anbindung ist ein **Downstream-Handoff** wie docs/28 (dokumentiert, nicht hier gebaut) | **Consumer-Beweis** `rosspaket/tests/engine_aufnahme.rs`: Dateien nach Zweck; eine `.rex`-Falle als `Bibliothek` ist **nicht** ausführbar; Zweck-Flip bricht die Signatur. Kein laufender VMX-Gast (siehe „Ehrliche Abnahme") | ✅ |

**Reihenfolge:** M12-1 (Parser/Felder) → M12-2 (Prüfung braucht Felder) →
M12-3 (Katalog braucht geprüfte Verzeichnisse) → M12-4 (Aufnahme braucht Katalog).
Jedes Paket ist **einzeln abnehmbar**, bevor das nächste beginnt — Prinzip des
Autors: eine Baustelle stabil, bevor die zweite folgt.

## Bezug zu Bestand und Toren

- **Spezifikation:** [`docs/29`](29-datei-paket-konzept.md) — Felder, Zwecke,
  Regeln, Fundstellen-Index.
- Baut auf dem **Manifest** (`rossmod/src/manifest.rs`) und dem **`.rpp`-Container**
  (`rossmod/src/container.rs`, Signatur über alles) — unverändert lesbar für
  `ross/1`.
- **`.rex`/`.rpp`-Rollen** aus docs/00 §17 (`.rex` launchbar, `.rpp` Paket, nie
  Endung) — `einstieg` ergänzt nur, *welche* Datei die `.rex` ist.
- Vertrauens-/Konsent-Kette bleibt: `rosspaket::angebot` (Zwei-Zeugnisse),
  `rosspaket::verlag` (Signatur, nie Name/Endung), §17-Erststart-Konsent.
- Abnahme erfolgt über ein eigenes **§13-Tor** (unten), Ergebnis als **Tor M12**
  in [`docs/23`](23-sicherheits-modell.md) wie bei M6–M8.

## §13-Tor (Audit vor Abnahme von M12)

Der M12-Zuwachs wird vor Abnahme auditiert; die zu prüfenden Punkte:

1. **Parser-Strenge `ross/2`:** unbekannte Schlüssel und unbekannte `zweck`-Werte
   werden abgelehnt; `ross/1` verhält sich byte-genau wie vorher.
2. **Einstieg eindeutig + fail-closed:** genau ein Einstieg, sonst kein Start;
   keine Ausführung aufgrund einer Endung.
3. **Zweck-Vollständigkeit:** jeder `Dateizweck` hat einen behandelten Pfad; kein
   Zweck führt unbemerkt zu Ausführung.
4. **Signatur deckt den Zweck:** ein getauschter Datei-/Zweck-Paar bricht die
   Signatur (Trägheit des Containers, §17).
5. **Keine neue Pforte:** der Katalog zeigt nur das eigene, geprüfte Paket; kein
   seitlicher Blick in Scratch oder andere Nutzer (V5/V7, kleinste Rechte).
6. **Zweck ≠ Recht:** ein deklariierter Zweck erteilt **keine** Capability; die
   Erlaubnis bleibt bei `capabilities` + Konsent (docs/23).

## Leitplanken (RosS-Kurs — unverrückbar)

- **fail-closed** (Grundregel 1): ohne deklarierten Einstieg kein Start.
- **nie aus der Endung schließen** (§17): Zweck ersetzt das Raten; Durchsetzung
  bleibt an der Signatur.
- **kleinste Rechte** (V5): nur deklarierte Dateien sind katalogisiert; der Rest
  bleibt zwecklos und damit unausführbar.
- **keine Hardware, kein Scheduler, keine neue Quergrenze** — alles Host-Tests +
  QEMU; M9/M10/M11 bleiben davon unberührt geparkt.

## Offene Punkte (Stand nach M12-1)

- **Heimat von `Dateizweck`: festgelegt** → `rosslib` (wie `Class`/`Scope`), damit
  Kernel/Gast/Engine denselben Typ teilen (`rosslib::Dateizweck`).
- **Konkrete TOML-Form: festgelegt** → wiederholter Abschnitt `[[datei]]` mit
  `pfad` (relativer POSIX-Pfad, fail-closed gegen Flucht nach außen), `zweck`
  (Kleinschreibungs-Kennung), optionalem `sha256` (64-stellig Hex). Top-Level-Feld
  `einstieg`. Fest eingefroren, weitere Formen lehnt der Parser streng ab.
- **`ross/2` manifest-seitig: festgelegt** → kein eigener Gast-/Loader-Handshake in
  M12-1; `ross/1` parst byte-genau wie vorher, `ross/2` ergänzt nur die Zweck-Felder
  und verbietet sie im Grund-ABI (`FeldNichtInAbi`).
- **Einzel-Hash `sha256` je Datei** ist erst mit der Krypto-Wurzel **S-1** real
  (bis dahin Platzhalter wie im Rest des Repos); Pflichtfeld ist er nicht — der
  Parser erkennt nur die Form.
- **Umsetzung M12-2 (nach Abschluss):** die Semantik-Prüfung lebt in
  `rossmod::zweckpruefung::pruefe(&Manifest, &[Entry], manifest_pfad)` und dockt in
  `rosspaket::angebot::aufnehmen` an (Fehler `AngebotFehler::Zweck`, lesbare Zeile in
  `verwalt_text`). Regeln: genau ein Zweck-`Einstieg`, `einstieg`-Feld == dieser Pfad,
  er existiert als Datei, Deckung in **beide** Richtungen (kein Geisterpfad, keine
  blinde Datei). Der Manifest-Eintrag selbst ist der Deklarationsträger und bleibt
  von der Deckung **ausgenommen** (deshalb der Parameter `manifest_pfad`). Für
  `ross/1` ist die Prüfung leer — ältere Pakete bleiben bitgenau gültig.
- **Umsetzung M12-3 (nach Abschluss):** `rossmod::katalog::DateiKatalog` — eine
  Leseansicht, gebaut aus dem **Manifest** (`aus_manifest`), nie aus dem
  Dateisystem. `was_ist(pfad)`, `dateien_mit_zweck(zweck)`, `einstieg()`,
  `ist_ausfuehrbar(pfad)` (nur der Zweck-`Einstieg`), `alle()`. Das geprüfte
  `rosspaket::angebot::Angebot` trägt den Katalog bei sich; für `ross/1` und
  Kernel ist er leer. „registriert vs. nur auf Platte" ist inhärent erfüllt:
  nur deklarierte Dateien erscheinen, Scratch-Reste sind `None`. 6 Unit-Tests +
  End-to-End-Andock-Test in rosspaket. Die gast-sichtbare Schnittstelle (IPC/
  Loader) ist bewusst M12-4.
- **Umsetzung M12-4 (nach Abschluss):** der Beweis lebt in
  `rosspaket/tests/engine_aufnahme.rs` (5 Tests). Ein Consumer gewinnt seinen
  Dateibaum über die **echte Prüfkette** — `aufnehmen` (Signatur → Verlag →
  Manifest → Verzeichnis-Deckung) liefert das `Angebot` und damit den
  `DateiKatalog`. Der Test fährt genau die Entscheidungsgrundlage, die eine
  Engine beim Aufnehmen braucht:
  1. Assets werden **nach Zweck** gefunden (`dateien_mit_zweck`), ohne eine
     einzige Endung anzusehen (§17).
  2. **Ausführbar** ist genau der deklarierte `Einstieg`
     (`ist_ausfuehrbar`/`einstieg`).
  3. **§17-Falle:** `lib/physik.rex` endet wie eine Startdatei und trägt sogar
     einen ELF-Kopf, ist aber als `Bibliothek` deklariert — sie wird
     **verweigert**. Eine naive Engine würde sie nach Endung starten.
  4. **Keine neue Pforte:** nichts außerhalb der Deklaration ist erreichbar
     (`was_ist` auf einen nicht deklarierten Pfad ⇒ `None`).
  5. **Signatur deckt den Zweck:** ein längentreuer Byte-Flip an einem
     Zweck-Wert bricht die Signatur — die Aufnahme schlägt fail-closed fehl,
     ehe die Verzeichnis-Prüfung überhaupt beginnt.

- **Ehrliche Abnahme (warum Host-Consumer statt laufender QEMU-Gast):** bis V2
  (docs/00 §13) kennt RosS **keine fremden Prozesse**; real ausgeführt werden
  nur der VMX-Demo-Gast (`guest.bin`, ein von Hand gebautes Flach-Binärbild)
  und In-Kernel-Spiele. Es gibt **keinen ELF-Lader** für `.rex` (docs/00 §17 ist
  Zielbild) und keinen Weg, `rosspaket`/`rossmod` in den VMX-Gast einzubetten.
  Eine QEMU-Zelle, die nur `was_ist` aufruft, wäre eine **Schein-Abnahme** —
  nach M8-Regel benannt, nicht gefahren. Stattdessen: der **Consumer-Beweis**
  spielt dieselbe Grundlage gegen die **echte Prüfkette** durch (kein Mock des
  Angebots), und die **no_std-Kompilierung** des Katalogs im Kernel ist über den
  EFI-Build (`x86_64-unknown-uefi`) erwiesen. Die Engine-Anbindung selbst — eine
  echte `.rex`/Prozess-Pforte, die den Katalog über IPC liest — ist der
  dokumentierte Downstream-Handoff.

- **Downstream-Handoff (RustEngine, wie docs/28):** RosS liefert die Datei-/
  Zweck-Seite fertig (Manifest `ross/2`, Prüfung, Katalog, Andockung ans
  `Angebot`). Was die Engine downstream selbst tut: (a) den Katalog über ihre
  Andockstelle (Loader/IPC) lesen, sobald V2 eine echte Prozess-Pforte öffnet;
  (b) bei jedem Datei-Griff `ist_ausfuehrbar`/`was_ist` befragen statt nach
  Endung zu raten; (c) Assets über `dateien_mit_zweck` laden. RosS-seitig ist
  nichts weiter zu bauen — die Schnittstelle ist das `Angebot::katalog`-Feld.

## Ein-Satz-Fassung

*M12 schreibt den Datei-Zweck und den Starteinstieg ins signierte Manifest
(`ross/2`), prüft sie fail-closed, stellt sie als Katalog bereit — und beweist
im Repo gegen die echte Prüfkette, dass ein aufnehmendes Programm (Sinnbild
RustEngine) seinen Dateibaum nach Zweck aufnehmen und jede Nicht-`Einstieg`-Datei
nicht ausführen kann. Die Engine-Anbindung ist ein dokumentierter
Downstream-Handoff.*
