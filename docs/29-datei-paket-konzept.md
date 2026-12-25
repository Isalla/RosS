# 29 — Datei- und Paket-Konzept (Nachschlagewerk + SOLL-Entwurf)

**Status: angenommen → umgesetzt als Meilenstein [M12](30-m12-datei-paket-zweck.md).**
Dieses Dokument ist zweierlei: (1) ein **Nachschlagewerk**, das den IST-Stand des
Datei-/Paketwesens an einem Ort sammelt, damit eine künftige Frage nicht erneut
die ganze Quelltextbasis durchsuchen muss; und (2) die **Spezifikation** des
SOLL — das, was heute fehlt und M12 baut: das Wissen, **welche Datei wofür** da
ist. Die abarbeitbaren **Arbeitspakete, Abnahme und §13-Tor** liegen in
**[`docs/30`](30-m12-datei-paket-zweck.md)**; hier steht das *Was* und *Warum*,
dort das *Wie in Schritten*. Bis zur Umsetzung ist auch hier **kein Kode**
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
  (Nutzer, UI); der Dateizweck bekommt unten einen **eigenen** Namen. Ebenso
  vorbeugend: `rossgui::i18n::Katalog` meint den **Sprach**-Katalog (nicht
  Paket/Datei) und `rossblk::plan::rollen_name` die **Partition**srolle — der
  Laufzeit-Datei-**Katalog** unten heißt bewusst im Kontext „Datei-Katalog".

## 1.5 Was zur Laufzeit bekannt ist

- **App-Register** (`rossshell/src/programme.rs`, `App`/`Raster`): eine
  registrierte App = `name`, `hersteller`, `klasse`, `scope`, `faehigkeiten`
  (Capabilities für den Erststart-Dialog), `bereit` (Consent erteilt). Eine
  Bedeutungsliste — aber auf **Paket**-Ebene, nicht pro Datei.
- **Fester Spiele-Katalog** (`rossspiele/src/lib.rs`, `EINTRAGE` mit
  hartverdrahteten `RAIDER_MANIFEST`/`GAST_MANIFEST`/`DIENST_MANIFEST`; Launcher
  `rossspiele/src/befehle.rs`): eine zweite Bedeutungsliste — aber **verdrahtet,
  nicht zur Laufzeit gefunden**. Gegenbild zur echten Discovery (unten).
- **Datei-*Typ* ≠ Datei-*Zweck***: `rossbtrfs/src/vol.rs` `enum Art`
  (`Datei`/`Verzeichnis`/`Symlink`/`Geraet`/`Pipe`/`Socket`/`Unbekannt`, aus
  POSIX-`modus`-Bits) und `Direintrag` (`name`/`ino`/`art`/`groesse`) — das ist
  der **Dateisystem-Typ**, nicht die Bedeutung. **Kein MIME/ContentType im Repo.**
- **Drei Stufen: Finden → Prüfen → Zeigen.** Kernel `kernel/src/main.rs`
  (`mod pakete`) findet rohe Bytes: `ABLAGE = "/Pakete"` plus Depot-Partition,
  `eintrage_lesen` filtert `art == Datei` **und** `name.ends_with(".rpp")`, mit
  Sperrliste vor dem ersten Byte (§9). `rosspaket/src/verwaltung.rs::aufnehmen`
  macht daraus **nur aus geprüften** Angeboten einen `Vorrat` (CLI
  `rosspaket/src/befehle.rs`, §18-Parität). `rossshell/src/entdecker.rs` zeigt sie
  nach Rolle. **Grundsatz: gefunden = Pfad + Bytes; Bedeutung = erst das geprüfte
  Paket.** Kein Schritt davon kennt einen Datei-*Zweck*.
- **Partitionsschema (`rossblk/src/plan.rs`)**: Root A/B, Scratch, State, Depot
  (`T_ROOT_A`…`T_DEPOT`, `rollen_name()`). Das sagt, **wo** etwas liegt.
  **Bewusst keine ESP** — RosS bootet direkt UEFI→Kernel; eine ESP-GUID
  (`rossblk/src/probe.rs`, `T_ESP`) dient nur der Beschreibung *fremder* Platten.
  (Das ESP-Abbild für den QEMU-Start baut `scripts/mkfat.py` als Boot-Helfer —
  **kein** RosS-Partitionskonzept.)

## 1.6 Feststellung

Die **Paket-Ebene ist vollständig und sicher** (Identität, Rechte, Vertrauen,
Konsent, A/B) und führt sogar zwei **Bedeutungs-Listen auf Paket-Ebene** (das
App-Raster `rossshell::Raster` und den festen Spiele-Katalog `rossspiele::EINTRAGE`).
Die **Datei-Ebene existiert als Zweck-Konzept nicht**: kein deklarierter
Starteinstieg, kein Datei-*zweck* (nur der POSIX-*Typ* `Art`), kein Katalog, der
einem laufenden Gast sagt, welche Datei welche Rolle spielt. Bedeutung müsste aus
dem Pfad geraten werden — was §17 verbietet. Das ist die Lücke, um die es hier geht.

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

Anschluss an Bestand: docs/00 §17 legt schon fest, dass `.rex` die **launchbare**
Form ist (ELF64 + Signatur) und `.rpp` das Install-Paket (nicht ausführbar) — aber
es legt nicht fest, **welche Datei im Paket** die `.rex` ist. `einstieg` ergänzt
genau das; die Freigabe bleibt, wie §17 verlangt, über **Signatur + Hash +
Konsent**, nie über die Endung.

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

- **Kein Kodier-Format des Verzeichnisses festgeschrieben** — nur die Feldgruppen
  und Regeln; die konkrete TOML-Form entscheidet M12-1 (`docs/30`).
- **Meilenstein gesetzt:** dieser Entwurf ist als **M12** angenommen
  (`docs/30`). Die dortigen Arbeitspakete ersetzen die frühere Formulierung
  „kein Meilenstein"; Auslöser war die RustEngine, die den Dateibaum nach Zweck
  (statt nach Pfad zu raten) in ihr Programm aufnehmen will.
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
| App-Register (Paket-Sicht) | `rossshell/src/programme.rs` (`App`/`Raster`) |
| Fester Spiele-Katalog (verdrahtet) | `rossspiele/src/lib.rs` (`EINTRAGE`, `*_MANIFEST`); Launcher `rossspiele/src/befehle.rs` |
| Datei-*Typ* (nicht Zweck), `enum Art` | `rossbtrfs/src/vol.rs` (`Art`, `Direintrag`) |
| Discovery `/Pakete`+Depot → Prüfung → Ansicht | `kernel/src/main.rs` (`mod pakete`, `eintrage_lesen`); `rosspaket/src/verwaltung.rs::aufnehmen`; `rosspaket/src/befehle.rs`; `rossshell/src/entdecker.rs` |
| Update-Deskriptor (`target`/`nonce`) | `rossmod/src/update.rs` (`Target`, `UpdateManifest`) |
| `.rex` = launchbar (Signatur+Hash+Konsent), `.rpp` = Paket | docs/00 §17 (`bild.pdf.rex`-Trick); `rosspaket/src/verlag.rs:5` |
| RosS-Partitionen: Root A/B, Scratch, State, Depot — **keine ESP** | `rossblk/src/plan.rs` (`T_*`, `rollen_name`); ESP nur Fremdplatte: `rossblk/src/probe.rs` (`T_ESP`) |
| ESP-Abbild nur QEMU-Boot-Helfer | `scripts/mkfat.py` |
| Krypto durchgehend Platzhalter (FNV-1a, key „verlag-1") | `scripts/mkpaket.py`, `scripts/mkupdate.py` (`ROSSDEP1`); Backend via `Digester`/`Signer`/`SignatureVerifier` |

## Ein-Satz-Fassung

*Das Paket weiß schon alles über sich (Name, Klasse, Rechte, Verlag, Signatur);
dieses Dokument ergänzt die fehlende Dateiebene — einen signierten, fail-closed
durchgesetzten `Dateizweck` je Datei und einen deklarierten `einstieg`, damit ein
Spiel erkennt, welche Datei wofür da ist, ohne je eine Endung zu raten.*
