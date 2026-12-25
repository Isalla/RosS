# 29 — Datei- und Paket-Konzept (Nachschlagewerk + SOLL-Entwurf)

**Status: Konzept-Dokument / Antrag — kein Kode geschrieben, keine Baustelle
offen.** Dieses Dokument ist zweierlei: (1) ein **Nachschlagewerk**, das den
IST-Stand des Datei-/Paketwesens an einem Ort sammelt, damit eine künftige Frage
nicht erneut die ganze Quelltextbasis durchsuchen muss; und (2) ein
**ausgearbeiteter SOLL-Entwurf** für das, was heute fehlt — nämlich das Wissen,
**welche Datei wofür** da ist. Wie [`docs/27`](27-gast-integritaets-waechter.md)
und [`docs/28`](28-anticheat-handoff.md) ist es ein dokumentierter Antrag; erst
wenn der Autor ihn auf einer Meilensteintafel als Baustelle ansetzt, wird Kode
geschrieben.

## Kurzfassung in einem Satz

RosS weiß heute sehr genau, **was ein PAKET** ist (Identität, Schutzklasse,
Rechte, Herausgeber, Signatur) — aber noch **nicht, was die einzelne DATEI** in
ihm ist. Dieses Dokument legt die fehlende Ebene fest: einen deklarierten
**Dateizweck** und einen **Starteinstieg**, beide vom Verlag signiert und vom
System **fail-closed** durchgesetzt.

## Die zwei Ebenen, sauber getrennt

| Ebene | Was sie beantwortet | Stand |
|---|---|---|
| **Paket** (Manifest + Container + Signatur) | *Wer* liefert, *welche* Rechte, *welche* Klasse, *ob* unverändert | **vorhanden** |
| **Datei** (Rolle / Zweck / Typ / Einstieg) | *Welche* Datei ist die Startdatei, *wofür* die übrigen da sind | **fehlt** (SOLL unten) |

Der Kern des Ganzen: Ein Programm oder Spiel erkennt heute nur **Pfade und
Bytes**. Dass ein Pfad die ausführbare `.rex` ist, eine Übersetzung, ein Modell
oder ein Lizenztext, steht **nirgends deklariert** — es müsste aus dem Namen
erraten werden, und Raten nach Endung ist ausdrücklich verboten (§17,
`bild.pdf.rex`-Trick). Genau diese Lücke schließt das Konzept.

---

# Teil 1 — IST-Stand (was heute existiert, mit Fundstellen)

## 1.1 Das Manifest — Paket-Identität und Rechte

Definiert und gestreng geparst in `rossmod/src/manifest.rs`. Es kennt **genau
fünf Schlüssel**; jeder unbekannte Schlüssel wird abgelehnt (`UnknownKey`), denn
„ein Feld, das der Kernel nicht interpretiert, darf niemals Vertrauen
beeinflussen" (`manifest.rs:1–4`).

| Feld | Bedeutung | Quelle |
|---|---|---|
| `name` | Reverse-Domain, z. B. `shell.ross`, `spiele.raider`, `game.raider` | `manifest.rs:148`, `valid_name` |
| `version` | exakt `x.y.z`, dezimal, keine führenden Nullen | `manifest.rs:162`, `Version::parse` |
| `class` | Schutzklasse `core` / `system` / `standard` / `optional` | `manifest.rs:168`, `rosslib::Class` |
| `abi` | das einzige verstandene ABI `ross/1` | `manifest.rs:170`, `SUPPORTED_ABI` (`manifest.rs:11`) |
| `capabilities` | Rechte-Liste, z. B. `display`, `audio`, `ai.inference` | `manifest.rs:180`, `valid_capability` |

Wichtig: **Das Manifest beschreibt das Paket als Ganzes — keine einzelne Datei.**
Es gibt **kein** Feld für die Startdatei und **keine** Liste von Dateien mit
ihrer Bedeutung.

## 1.2 Der `.rpp`-Container — wie Dateien gespeichert sind

Layout in `rossmod/src/container.rs:9–16` (little-endian):

```text
"RPP1" | manifest_len u32 | manifest | n_files u32 |
  [ path_len u16 | path | data_len u32 | data ]* |
  sig_block_len u32 | sig_block
sig_block = key_id_len u16 | key_id | sig
```

Ein Datei-Eintrag trägt also **nur `path` und `data`** (`container.rs:12`). Es
existiert **kein Typfeld, keine Rolle, kein Zweck** pro Datei. Signiert wird der
Bereich bis (ausschließlich) `sig_block_len` — Manipulation an Manifest **oder**
Datei bricht die Signatur (`container.rs:3–4`).

## 1.3 Vertrauensanker — der Verlag, nie die Endung

- Signatur über alles; Vertrauensanker ist die **Verleger-Signatur**, nie ein
  Dateiname und **nie die Endung** (`container.rs:5–7`).
- Die **Verlegerliste** bildet Signaturschlüssel auf Herausgeber-Namen ab
  (`rosspaket/src/verlag.rs:1–7`); Angebot und Konsent zeigen **nur** diesen
  Namen.
- Der `bild.pdf.rex`-Trick ist der benannte Regelfall: eine Datei darf **nicht**
  nach ihrer Endung beurteilt werden (`verlag.rs:5`, `rosspaket/src/angebot.rs:8`:
  „nie aus einem Feld, das der Paketautor frei drehen kann").

## 1.4 Schutzklassen, Scopes, Nutzerrollen, A/B

- `rosslib` (`rosslib/src/lib.rs:10–47`): `Class` (Core/System/Standard/
  Optional; `core`/`system` geschützt, nicht deinstallierbar), `Scope`
  (System nur Admin / User im Nutzerordner), `Deinstall` +
  `deinstallierbar()` (Rückwärts-Abhängigkeiten bremsen Entfernen), `Slot`/
  `Bootset` (A/B-Rückfall).
- `rossmod::Role` ist eine **Nutzer**-Rolle (`Admin` / `Standard`), nicht
  Datei (`rossmod/src/identity.rs:8–11`); `identity.rs` baut außerdem die
  Ordner-Scopes und Pfade (§5/§6: „Binaries einmal, Persönliches pro Nutzer").
- `rossgui::Rolle` ist eine **Barrierefrei**-Rolle eines UI-Elements
  (`rossgui/src/a11y.rs:26`). → Das Wort „Rolle" ist **schon zweimal belegt**
  (Nutzer, UI); der Dateizweck bekommt unten einen **eigenen** Namen.

## 1.5 Was zur Laufzeit bekannt ist

- **App-Register** (`rossshell/src/programme.rs`): eine registrierte App =
  `name`, `hersteller`, `klasse`, `scope`, `faehigkeiten` (Capabilities für den
  Erststart-Dialog), `bereit` (Consent erteilt). Auch das ist **Paket**-Sicht,
  keine Datei-Sicht.
- **Modell-Lager** (`rossmodell`, `Lager::lesen`): erfindet aus Pfaden einen
  `name` („ohne Verzeichnis und Endung") für Modelldateien — eine behelfsmäßige
  Datei-Inventarliste, aber **ohne Zweck/Rolle**, nur Name + Bytes.
- **Partitionsschema** (docs/00 §5, docs/03 GPT/Block, docs/07 NVMe, docs/04
  zram/Scratch, ESP via `scripts/mkfat.py`): Root A/B, State, Scratch, ESP —
  das sagt, **wo** etwas liegt, nicht **was** eine Datei bedeutet.

## 1.6 Feststellung

Die **Paket-Ebene ist vollständig und sicher** (Identität, Rechte, Vertrauen,
Konsent, A/B). Die **Datei-Ebene existiert als Konzept nicht**: kein deklarierter
Starteinstieg, kein Dateityp/-zweck, kein Katalog, der einem laufenden Gast sagt,
welche Datei welche Rolle spielt. Das ist die Lücke, um die es hier geht.

---

# Teil 2 — SOLL-Konzept (die fehlende Ebene ausgearbeitet)

Leitidee: **Der Zweck einer Datei wird deklariert, signiert und vom System
fail-closed durchgesetzt — nie aus dem Namen geraten.** Drei Bausteine.

## 2.1 `Dateizweck` — die Rolle einer Datei (neues Konzept)

Bewusster Eigenname (`Dateizweck`, nicht `Role`/`Rolle`, wegen 1.4). Vorgesehene
Varianten (Entwurf, erweiterbar; jede mit klarer Regel, wer sie starten/darf):

| Zweck | heisst | Beispiel | Darf ausgeführt werden? |
|---|---|---|---|
| `Einstieg` | die startbare `.rex` | `spiel.rex` | **ja** — die einzige |
| `Bibliothek` | mitgeführter Code | `libfoo.rso` | nein (nur geladen) |
| `Ressource` | Asset (Bild, Ton, Mesh) | `held.png`, `musik.ogg` | nein |
| `Modell` | KI-Modell-Gewichte | `klein.rmm` | nein |
| `Shader` | GPU-Programm | `post.rsgpu` | nein (nur GPU-Pipeline) |
| `Konfiguration` | Vorgaben des Pakets | `einstellung.rtc` | nein |
| `Uebersetzung` | Locale-Texte | `de.rtl` | nein |
| `Icon` | Anzeigebild | `icon.rpi` | nein |
| `Lizenz` | Rechts-/Quellennachweis | `LIZENZ.txt` | nein |
| `Daten` | Spielstand/Cache-Schema | `datenbank.rtd` | nein |
| `Sonstiges` | deklariert, aber ohne Sonderbehandlung | `README.md` | nein |

Regeln:
- **Nur `Einstieg` ist ausführbar.** Alles andere ist Daten, auch wenn die
  Endung etwas anderes vorgaukelt — der Zweck **ersetzt** das Endungen-Raten und
  erbt damit die §17-Lehre (Vertraue nie der Endung).
- Der Zweck sitzt **im signierten Manifest**, nicht frei im Datei-Eintrag — so
  kann ein nachträglicher Tausch einer Datei die Signatur nicht unbeschadet
  überstehen (Trägheit wie 1.2).

## 2.2 `einstieg` — welches Feld die Startdatei benennt

Eine neue Manifest-Angabe, die **genau einen Pfad** auf eine Datei mit Zweck
`Einstieg` zeigt. **fail-closed:** Ein Paket ohne deklarierten Einstieg wird
**nicht** gestartet — der Launcher rät nicht, welche `.rex` es sein könnte. Das
schließt die heutige Lücke „welche Datei ist die Startdatei".

## 2.3 Datei-Verzeichnis im Manifest — Zweck + Integrität pro Datei

Statt die Zweck-Liste lose neben den Dateien herzuzählen, trägt das Manifest ein
**Verzeichnis**, das jeden Datei-Pfad des Containers auf einen Eintrag bildet:

```text
[[datei]]
pfad    = "spiel.rex"
zweck   = "einstieg"
sha256  = "…"          # optionale Einzel-Integrität (Muster Messkette, docs/23)

[[datei]]
pfad    = "daten/held.png"
zweck   = "ressource"
```

Der Container (`RPP1`) bleibt **bytes-kompatibel lesbar** (Pfad + Daten wie
heute). Das Verzeichnis lebt **im Manifest**, das der Container ohnehin
einschließt — die Signatur über „alles Vorherige" (`container.rs:16`) deckt es
kostenlos mit ab. Ein Format versionslos zu erweitern wäre ein ABI-Bruch;
deshalb unten 2.4.

## 2.4 Kompatibilität und ABI — `ross/1` vs. `ross/2`

Das Manifest verweigert heute unbekannte Schlüssel (`manifest.rs:192`). Neue
Felder (`einstieg`, `[[datei]]`) sind für `ross/1`-Parser **unbekannt** und
würden abgelehnt. Sauberer Weg, der „Kompatibilität vor Aktivierung" (§15) wahrt:

- **Neue Manifest-Felder gehören zu einem neuen ABI `ross/2`.** Ein `ross/2`-
  Paket erklärt sich selbst über `abi = "ross/2"`; ein `ross/1`-Kernel lehnt es
  ab, **bevor** es aktiviert wird (bestehende Strenge, kein Risiko).
- Ein `ross/2`-Kernel liest weiterhin `ross/1` (abwärtskompatibel): dort gilt der
  heutige Zustand (kein deklarierter Zweck), Start nur für Pakete, bei denen der
 Launcher den Einstieg eindeutig kennt — oder gar nicht, wenn fail-closed
  gewollt.
- Kein `RPP1`-Layout-Bruch nötig; Zweck/Verzeichnis sind Manifest-Inhalt.

## 2.5 Der Datei-Katalog zur Laufzeit — „registriert vs. nur auf Platte"

Ein laufendes Spiel soll **nicht** das Dateisystem ablaufen und raten. Vorgesehen
ist eine **Katalog-Abfrage** (Antrag, keine API festgeschrieben), gespeist aus
dem Verzeichnis:

- `was_ist(pfad) -> Dateizweck` — die direkte Antwort auf die Ausgangsfrage.
- `dateien_mit_zweck(Einstieg|Ressource|…) -> [pfad]` — z. B. alle Assets einer
  Kategorie, ohne Verzeichnis-Annahmen.
- Registriert ist **nur, was ein signiertes Paket deklariert hat.** Dateien, die
  „nur auf der Platte liegen" (Scratch, Nutzerdaten, unverlegte Reste), sind
  **nicht** im Katalog und bekommen **keinen** Zweck zugesprochen — sie sind
  Daten ohne Bedeutung, bis ein Paket sie deklariert. Das hält die
  Angriffsfläche klein (V5: „wo keine Pforte lauscht …").

## 2.6 Zweck ≠ Recht — bewusst getrennt gehalten

Der `Dateizweck` **beschreibt nur**, was eine Datei ist; er **erlaubt nichts**.
Was das Programm *tun* darf, entscheiden weiterhin die **`capabilities`** des
Manifests und der Nutzer-Konsent (§17). Ein `Shader` zu haben heißt nicht, die
GPU zu bekommen (`display`/GPU-Cap); eine `Bibliothek` mitzuführen heißt nicht,
sie auszuführen. So bleibt die Sicherheits- und die Beschreibungs-Ebene sauber
getrennt (V1: nichts Unbeglaubigtes; kleinste Rechte, docs/23).

## 2.7 Abhängigkeiten — benannt, aber offen

Für „welches Paket braucht welches" fehlt heute ein Manifest-Feld (Abhängigkeiten
tauchen nur operativ als Rückwärts-Abhängigkeit bei der Deinstallation auf,
`rosslib::deinstallierbar`). Ein künftiges Feld `abhaengig = [...]` (Paket-Name +
Versionsbereich) ist hier **als Bedarf benannt, nicht entworfen** — es gehört zu
eigenen Update-/Auflösungsfragen (docs/02) und würde ein eigenes Kapitel füllen.

---

# Teil 3 — Leitplanken (RosS-Konformität)

- **fail-closed (Grundregel 1):** Kein deklarierter Einstieg ⇒ kein Start;
  unbekannte Datei ohne Zweck ⇒ Daten, nicht ausführbar.
- **Nie aus der Endung schließen (§17):** Der deklarierte Zweck **ersetzt** das
  Raten; die Durchsetzung bleibt an der Signatur, nicht am Namen.
- **Signatur deckt den Zweck mit:** Zweck/Verzeichnis leben im signierten
  Manifest; eine getauschte Datei mit falschem Zweck bricht sie (1.2/2.3).
- **Kleinste Rechte (V5):** Katalog zeigt nur deklarierte Pakete; Scratch und
  Nutzerreste bleiben zwecklos und damit unsichtbar für die Ausführung. Die
  Angriffsfläche bleibt klein.
- **Zweck ≠ Capability (2.6):** Beschreibung und Erlaubnis bleiben getrennt.
- **Keine neue Pforte im Gast:** Der Katalog ist eine Leseansicht auf das eigene,
  bereits gemountete Paket — keine neue Quergrenze (V7).
- Abnahme als Baustelle: über ein **§13-Tor** (Parser-Strenge für `ross/2`,
  Einstieg eindeutig, Zweck-Enum vollständig behandelt, keine Ausführung ohne
  deklarierten Einstieg, Signatur deckt Verzeichnis).

# Teil 4 — Was dieser Entwurf NICHT entscheidet

- Keine konkrete Crate-/API-Unterschrift, kein Kodier-Format des Verzeichnisses —
  nur die Feldgruppen und Regeln.
- Kein Meilenstein gesetzt. Auslöser: das erste **Gast-Spiel/Paket**, das mehr
  braucht als „eine ausführbare Datei + blinde Beilage-Dateien", oder die erste
  Engine-Integration, die Assets nach Rolle statt nach Pfad laden will.
- Das Abhängigkeits-Feld ist nur als Bedarf benannt (2.7), nicht entworfen.

---

# Fundstellen-Index (damit die nächste Frage hier nachschlägt)

| Fakt | Ort |
|---|---|
| Manifest-Felder + Strenge | `rossmod/src/manifest.rs` (Parse `:147–202`, `SUPPORTED_ABI` `:11`) |
| `.rpp`-Layout, Datei = `path`+`data` | `rossmod/src/container.rs:9–16` |
| Signatur über alles, Anker = Verlag | `rossmod/src/container.rs:3–7` |
| Verlegerliste, nie Endung (§17) | `rosspaket/src/verlag.rs:1–7`; `rosspaket/src/angebot.rs:8` |
| `Class` / `Scope` / A/B / Deinstall | `rosslib/src/lib.rs:10–47` |
| `Role` = **Nutzer**-Rolle + Pfade/Scopes | `rossmod/src/identity.rs:1–11` |
| `Rolle` = **UI**-Rolle (Namens-Kollision) | `rossgui/src/a11y.rs:26` |
| App-Register (Paket-Sicht) | `rossshell/src/programme.rs:1–19` |
| Modell-Inventar behelfsmäßig (nur Name) | `rossmodell` (`Lager::lesen`) |
| Partitionen (Root A/B, State, Scratch, ESP) | docs/00 §5, docs/03, docs/04, docs/07; `scripts/mkfat.py` |

## Ein-Satz-Fassung

*Das Paket weiß schon alles über sich (Name, Klasse, Rechte, Verlag, Signatur);
dieses Dokument ergänzt die fehlende Dateiebene — einen signierten, fail-closed
durchgesetzten `Dateizweck` je Datei und einen deklarierten `einstieg`, damit ein
Spiel erkennt, welche Datei wofür da ist, ohne je eine Endung zu raten.*
