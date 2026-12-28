# 39 — M21: Anker-Tafel & Prüfer-Nachweis (S-10: Vertrauen gehört keiner einzelnen Person)

**Geöffnet 2026-12-27 — Grundsatzentscheidung, noch nicht gebaut.** Diese Notiz
legt fest, **wie Ross Vertrauen verwaltet**, wenn andere Teams eigene Pakete
beitragen: eine **Anker-Tafel mit Zweckbindung und Quorum** statt eines
einzigen eingebrannten Verlegerschlüssels, und — auf Idee des Autors —
**Prüfer-Unterschriften im Paket selbst**, damit nachvollziehbar ist, wer das
Paket gegengeprüft hat. Sie zieht die Folgerung aus dem offenen Punkt
Schlüsselverwahrung in [`docs/32`](32-m14-ereignisjournal.md) und ist die
Voraussetzung für M15 (`docs/33`), dessen „Verleger-Allowliste" genau diese
Tafel ist.

## Warum jetzt (der Befund)

RosS ist Open Source — aber die Vertrauenswurzel war zur Zeit dieses Entwurfs
eine **einzelne Person**:

```
kernel/src/main.rs   VERLAG_ANKER: [u8; 32]   ← eine eingebrannte Konstante
                     PublicKey::try_from(&VERLAG_ANKER[..])
                     Paket-Signatur gegen fremden Schlüssel ⇒ „Depot abgewiesen — KeinVerlag"
```
> Seit M21-2-A ist diese Wurzel die eingebrannte `STARTTAFEL` (ROSTAF, seq 1):
> der Verlagsanker steht als `update`-Anker darauf, der Schlüssel ist unverändert.

Andere Teams *können* heute schon bauen und signieren (`mkpaket.py` akzeptiert
jeden Secret) — ihr Paket gilt auf keinem RosS-Gerät. Das Projekt hinge an
einem Menschen und würde **mit ihm sterben**. Genau davor warnt Grundregel 5
nicht (die meldet nur Fehlwege), sondern der offene Punkt aus M14-3: **Wo
echte Geräte-Saamen leben und wer Anker ausgibt und widerruft, ist
unentschieden.** M21 entscheidet es — im Linux-Weg: bekannte Pflegepersonen,
hinterlegte Schlüssel, der Name haftet an der Signatur, und **keine Aufnahme
ohne dass andere Leute darüber geschaut und es für gut befunden haben**.

## Die drei Fragen — sauber getrennt (§17: Zweck ≠ Recht gilt auch hier)

| Frage | Wer entscheidet | Mittel |
|---|---|---|
| 1. Ist das Paket echt von Person X? | Maschine | Ed25519-Signatur (seit M13 real) |
| 2. Darf X auf diesem Gerät etwas? | **Menschen, vorher** | Anker-Tafel (diese Notiz) |
| 3. Wurde X's Code geprüft? | Reviewer (menschlich) | Prüfer-Nachweis im Paket — macht Prüfung **zuschreibbar**, nie **beweisbar** |

Ehrlich bleiben: Krypto kann Review **nicht ersetzen**. Sie kann einzig
beweisen: *„Schlüssel X hat am Kopf-Digest Y gutgeheißen"* — mehr nicht. Ob X
wirklich hingeschaut hat, bleibt Menschenverantwortlichkeit, wie `Reviewed-by:`
im Kernel — nur eben fälschungssicher und maschinell zählbar.

## Die Anker-Tafel

Eine **abgestufte, fortlaufend nummerierte Liste von Anker-Einträgen** auf der
State-Partition (direkt neben dem Journal, gleiche Rückgrat-Logik):

- **Eintrag:** Fingerabdruck (SHA-256), Public Key, **Zweck**
  (`update` · `modul` · `akte` · `pruefung` · `tafel`), gültig ab / bis,
  Quorum-flag. **Zweckbindung** nutzt die vorhandene `zweckpruefung`:
  ein Modul-Signer kann nie ein System-Update signieren, ein
  Akten-Signer (M14) nie irgendetwas freigeben.
- **Tafel-Versionen** sind als Ganzes signiert und tragen eine `seq` —
  eine **ältere** Tafel wird fail-closed abgelehnt (kein Rückspiel alter
  Vertrauensstände), jeder Tafel-Wechsel geht als Satz ins Journal (S-3:
  auch dieser Fehlweg bleibt spürbar).
- **Änderungen brauchen Quorum, nicht den Gründer:** ein Änderungs-Befehl
  (Eintrag hinzufügen / sperren / verfallen lassen) gilt nur mit **N von M**
  gültigen Signaturen von Anker-Inhabern mit Zweck `tafel` (Startvorschlag
  3 von 5, Zahl ist offener Punkt). Damit kann **auch der Autor dieser Zeilen**
  die Tafel nicht allein kippen oder kapern — das ist der eigentliche
  „überlebt den Gründer"-Schalter.
- **Widerruf** läuft über die bestehende Sperrliste (erprobter Pfad seit M13):
  Schlüssel kompromittiert ⇒ Anker wird gesperrt (Quorum), fail-closed,
  Journal-Eintrag. Ein gesperrter Anker prüft nichts mehr, seine
  **Prüfer-Unterschriften an bereits aufgenommenen Paketen bleiben lesbar**
  (Historie) gelten aber nicht mehr für neue Zulassungen.
- **Erstbefüllung:** beim Werden des Geräts liegt die Starttafel auf dem
  Medium (Werden = der eine Vertrauensmoment, wie bei Linux die
  Distro-Keyring-Presse). Kein Web-of-Trust, keine automatische Anleihe:
  **eine Signatur erzeugt niemals Vertrauen, sie verbraucht es.**
- **Unlesbare/beschädigte Tafel ⇒ alles fremde bleibt draußen** (fail-closed);
  Update aus dem Rescue-Pfad bleibt als einziger Ausweg bestehen.

## Prüfer-Nachweis im Paket (die Idee: wer hat gegengeprüft?)

Jede Gegenprüfung legt eine **Prüf-Urkunde** (144 Byte, `ROSSRV`-Raster
`ROSPRV`) vor — seit M21-2-C reisen die Urkunden als **Bündel neben dem
Paket** (Seitenstück, nicht im Manifest: der Container ist unveränderlich
signiert, eine nachträgliche Beilage würde genau die Bytes verändern, an
die die Urkunden binden):

```
ROSPRV · Paket-Digest (SHA-256 über Inhalt) · Prüfzweck · Zeitstempel · Ed25519-Signatur des Prüfers
```

Das Bündel (`rossanker::urkunde::buendel_bauen`/`buendel_lesen`) steckt im
`datei`-Rahmen mit Magie `ROSSPRU1` (seq stets 1, höchstens 32 Urkunden);
es bindet **kryptografisch an die Paket-Bytes** (Digest), nie namentlich
(§17). Maschinell erzwungen (`BeglaubigterVerifizierer`, M13/§13: Prüfung ≠
Beglaubigung):

1. Prüfer-Signatur echt **und** Prüfer-Anker gültig mit Zweck `pruefung`;
2. **Digest passt zum Paketinhalt** — nachträgliche Änderung macht jede
   Urkunde ungültig (wie bei der Akte in M14);
3. **Der Autor zählt nicht als eigener Prüfer** — die Schlüsselpaare von
   Manifest-Verleger und Prüfern müssen verschieden sein;
4. **Zählregel der Zulassung** (M21-2-C, siehe nächster Abschnitt): ein
   unabhängiger Prüfer genügt der Schwelle; wer zählt, ist auf der Tafel
   nach Zweck `pruefung` ausgewiesen.

Zeitstempel-Ehrlichkeit: Ross hat **keine vertrauenswürdige Uhr**; der
Zeitstempel in einer Urkunde ist eine **Behauptung des Prüfers**, kein Beweis.
Der Beweis ist das Tripel *(Schlüssel, Digest, Signatur)*.

## Die Zählung als zweite Stufe (M21-2-C) — Gegenprüfung vor Anzeige

Die Pforte der Paketverwaltung prüft in **zwei Stufen**, und die zweite
klemmt sich nicht vor die erste:

1. **Signaturentscheidung** (unverändert seit M21-2-A/B): Anker-Kette,
   Sperren. Eine Signaturentscheidung **bleibt sichtbar** — das bewusst
   falsch verkettete Depot im Bild weist weiterhin ab; die Zählung kann
   eine Signaturentscheidung nicht aufheben.
2. **Gegenprüfung** (neu, nur im Ok-Zweig nach der Sperrenprüfung): Für
   jedes Paket eines **fremden Verlags** (Anker-Zweck `modul`) muss im
   Bündel-Ablageordner `/Pakete` ein lesbares Bündel liegen, das auf den
   Paket-Digest zeigt und **mindestens `GEGENPRUEFUNGEN_MIN = 1`**
   unabhängige Fremdprüfer zählt; Pakete des `update`-Ankers (des
   Verlags eigene Software) sind frei — **der Verlag prüft nie sich
   selbst**. Der Bündel-Leser sammelt `.rpk`-Dateien über die
   Dateiverzeichnis-Inhalte; Bündel sind **kein Vertrauensgegenstand**,
   darum keine Sperrliste — unlesbare, übergroße oder fremde Rahmen
   zählen nicht und werden benannt.
3. **Fehlweg**: fehlt die Zählung, **nimmt die Pforte ihr Angebot zurück**
   (`vorrat_entnehmen`) — das Paket wird nicht angezeigt, und jede
   Absage steht mit **benanntem Grund** im Journal
   (`journal::melde_gegenpruefung`, S-3): „keine gueltige
   Pruefer-Urkunde gefunden” nennt die Fundquelle als **Ablage-Pfad**,
   „Urkunde n: Schluessel nicht auf der Tafel” die einzelne Ursache.
   Ein echtes Siegel ohne Gegenprüfung öffnet nichts — die Taste `T`
   allein macht ein Fremd-Paket nicht aufnahmefähig.
4. **Nachprüfbarkeit**: `urkunden_gegen_tafel` ist reine Funktion über
   mitgegebene Bytes — Unit-Tests (§19) und die Sonde (§19/§20) teilen
   denselben Code; das Host-Beispiel `rossanker/examples/
   urkunden_bauen.rs` baut Bündel, `scripts/mkbtrfs.py --buendel` webt
   sie ins Goldbild (Inode 273). Was die Zählung im echten Boot tut,
   beweist `scripts/urkunden-qemu.sh` (Vierfachstart, GRÜN).


## Der Stand auf der Scheibe (M21-2-B) — Wechsel nur auf Befehl

Die aktive Tafel liegt **persistiert auf der State-Partition, direkt neben dem
Journal** (Abstand 36 LBA, also hinter dem Journal-Ring); ihr
**Anti-Rollback-Boden** liegt bei Abstand 68. Beide Gebiete und den Kandidaten
des Wechselmediums beschreibt ein einziger Rahmen-Codec in
`rossanker::datei`: 20 Byte Kopf (`Magie | Fassung 1 | seq | Leiblänge`), Leib =
die ROSTAF-Tafel, die Magie nennt den Zweck des Rahmens.

| Rahmen | Magie | Ort | Inhalt |
|---|---|---|---|
| Kandidat | `ROSSAFK1` | Wechselmedium, LBA 2048 (nackt, kein Dateisystem) | Tafel + Wechsel-Signaturen |
| Stand | `ROSSAFV1` | State-Partition, Abstand 36 | die zuletzt **befohlene** Tafel |
| Boden | `ROSSAFB1` | State-Partition, Abstand 68 | Leib-Byte `0xA1` + seq (kein Rahmen) |

Die Regeln, und nur diese:

- **Stand laden** (`tafel_stand_laden`): erst der Boden, dann der Stand. Kein
  Stand, aber ein gemerkter Boden ⇒ **Stand unlesbar** — der Rückbau wird nicht
  durch stillschweigendes Wegwerfen belohnt, die Starttafel gilt in diesem Fall
  ausdrücklich **nicht** weiter. Kein Stand und kein Boden ⇒ die eingebrannte
  Starttafel gilt weiter (Erstinstallation). Stand-`seq` unter dem gemerkten
  Boden ⇒ verworfen.
- **Pforte** (`tafel_pforte`): nur wenn ein Kandidat lesbar ist und **gegen die
  aktive (alte) Tafel** gilt (`tausch_pruefen`, Schwelle = Quorum der alten
  Tafel), fragt die Konsole — `Taste T fuer Wechsel`. Kein Tastendruck ⇒
  Wechsel unterbleibt und das Wechselmedium bleibt **unbeschrieben** (S-5:
  Schweigen ist kein Befehl). Jeder Fehlweg (fremde Magie, zu lang, Leib fehlt,
  Quorum verfehlt, eigene Wurzel unwirksam) ist benannt und steht im Journal
  (S-3).
- **Vollzug** (`wechsel_vollziehen`): Stand schreiben → zurücklesen → **Boden
  merken** (der höhere von gemerktem und neuem seq) → Journal-Satz
  `gewechselt seq A -> B`. Ein Kandidat, dessen seq nicht über der aktiven
  Tafel liegt, wird als Wiederholung abgelehnt — ein liegengebliebenes Medium
  wechselt nie zweimal.
- **Wurzellose Wurzel**: ist die aktive Tafel unwirksam, bürgt **niemand**:
  Absagen bleiben benannt, die Paketverwaltung ruht, und die Pforte handelt
  nicht mehr (`Wechsel nicht möglich (Rescue)`) — sonst baute der Rückbau sich
  selbst ein neues Vertrauen.
- **Zweckbindung der Absage** (§17): die Signatur-Stufe unterscheidet jetzt
  „Signatur passt nicht zum Anker”, „Anker gilt als modul, doch nicht als
  update — er buergt nicht”, „Anker auf der Tafel, doch nicht gültig (Frist
  oder Sperre)” und „Signaturschluessel nicht auf der Tafel”. Das A/B-Depot
  verlangt den `update`-Anker, die Modul-Sonde `update` **oder** `modul`.

## Nutzer-Souveränität (S-5) — niemand importiert still Vertrauen

Der Betreiber eines Geräts kann **eigene Anker** setzen (TOFU wie bei SSH):
die Konsole zeigt den Fingerabdruck vollständig, eine Bestätigung per Taste
nimmt ihn auf — genau das Muster, das M14-3 für den Exportbefehl gebaut hat.
Eigene Anker stehen in einem **getrennten Feld** und werden durch
Tafel-Aktualisierungen nie still ersetzt oder gelöscht. Der `akte`-Anker aus
M14-3 bleibt davon unberührt: Export ist **Beweis**, nicht **Zulassung**.

## Was das ausdrücklich NICHT ist

- **Kein Netzwerk-Dienst**: keine Anker-Distribution über Netz, kein
  Auto-Update der Tafel, kein Hochladen von Prüfungen (S-5/V5 wie bei M14).
  Tafel und Urkunden sind **Dateien auf Medien**.
- **Kein Qualitätsautomat**: die Urkunde beweist Zuschreibung, nicht Sorgfalt.
- **Kein Schlüsselrotations-Protokoll** über gültig-ab/bis und Sperrung
  hinaus — wer einen Saamen verliert, scheidet aus der Tafel aus (Quorum-
  Befehl), das ist der ganze Mechanismus.

## Abnahmeumfang (spätere Meilensteinarbeit, vorgemerkt)

- **Host:** Tafel-Parser mit Quorum — 2 von 5 ⇒ abgelehnt, 3 von 5 ⇒ gilt;
  alte `seq` ⇒ abgelehnt; gesperrter Anker ⇒ abgelehnt und genannt;
  Urkunden-Prüfung: Digest-Abweichung, Prüfer == Autor, fremder Zweck ⇒ je
  benannter Grund.
- **QEMU-Boot (M21-2-B, bewiesen):** Kandidat liegt bereit, keine Taste ⇒
  Wechsel unterbleibt, Wechselmedium bytegleich; Taste `T` ⇒ Wechsel auf seq 2,
  Boden gemerkt, **dasselbe** Paket-Bytes gilt; nächster Boot ⇒ Stand von der
  Scheibe, Wiederholung abgelehnt; Stand gelöscht bei gemerktem Boden ⇒
  niemand beglaubigt (fail-closed, Rescue).
- **QEMU-Boot (M21-2-C, bewiesen):** Paket von **fremdem Verlags-Anker**
  signiert, dazu ein echtes Urkunden-**Bündel** eines fremden Prüfers aus der
  Tafel ⇒ die Pforte lässt zu; Bündel fehlt / Prüferschlüssel fremd ⇒ die Pforte
  nimmt ihr Angebot zurück und die Absage nennt den Grund und **schreibt einen
  Journal-Satz** (benanntes Zählen erfüllt; die Quorum-Schwelle „3 von 5" ist
  offener Punkt, nicht Größe der Beweiskette).
- **QEMU-Boot (M21-2-D, bewiesen):** `akte`-Anker aus der **aktuellen** Tafel —
  Gültigkeit ist überlebt/revozierbar: Wechsel auf eine Tafel **ohne**
  `akte`-Eintrag ⇒ derselbe `E`-Befehl wird verweigert, fail-closed, und die
  Verweigerung steht im Journal; `pruefakte --tafel` prüft hostseitig gegen
  dieselbe Tafel (roh, Stand und Kandidat).

## Stand — Meilensteinarbeit

| Paket | Inhalt | Abnahme | Stand |
|---|---|---|---|
| **M21-1** · **Host-Kern** | neuer Crate `rossanker` (`no_std`, `forbid(unsafe_code)`, nur `rosslib`, kein I/O): **`tafel`** — ROSTAF-Format (Kopf mit `seq`/Quorum, zweckgebundene Einträge mit Frist und Flag-Bits, Signatur-Sektion), Parser `lese_tafel` streng fail-closed (fremde Magie/Fassung, Kürzung, Restbytes, unbekannte Kennung/Bits, Duplikate, toter Briefwechsel `N > M` ⇒ Formatfehler); Geltung getrennt davon: `genesis_pruefen` (gegen eingebrannte Startliste, `seq` muss 1 sein) und `tausch_pruefen` (nur Signaturen quorumfähiger, nicht gesperrter `tafel`-Anker der **alten** Tafel, Schwelle `alt.quorum()` — die neue senkt sich nicht selbst); unechte Signatur ⇒ benannter `SignaturFalsch(j)`, nie verpuffendes „zu wenige”. **`urkunde`** — ROSPRV-Urkunde (144 B: Paket-Digest, Prüfzweck, Zeitstempel, Prüfer-Schlüssel, Ed25519 über Marker ‖ Felder); `pruefen` in beweisender Reihenfolge (Bindung → Echtheit → Autoren-Ausschluss → Grundlage Zweck `pruefung`/Sperre/Frist); `zaehle_pruefen` zählt unabhängig (Duplikat ⇒ `Doppeleintrag`, jede Absage nennt Grund und Index). Fristen **nur** bei mitgegebener echter Zeit (`Option<u64>` — Ross hat keine vertrauenswürdige Uhr) | **Host-Unit-Tests (20 grün):** 3 von 5 gilt / 2 von 5 abgelehnt; fremder Unterzeichner unterschreibt echt, zählt aber nicht; `seq`-Rücklauf benannt; Wechsel nimmt neuen Anker auf; Quorum senkt sich nicht selbst; Gesperrter zählt nicht; gekippeltes Signatur-Byte ⇒ `SignaturFalsch(2)`; Urkunden: Zweck/Digest-Bindung, Autor ≠ Prüfer, Fremd/Gesperrt/ZweckFehlt je benannt, Zeitstempel-Tausch bricht Signatur, Digest-Tausch bricht Signatur **und** Bindung; Format-Grenzen (Kürzung, Rest, Magie, Kennung, Bits, Duplikat, Frist `ab ≥ bis`) ⇒ Ablehnung. Clippy Host **und** UEFI `-D warnings` clean; UEFI-Build läuft (`no_std`-fähig bewiesen); Workspace-Tests grün; rustfmt clean | ✅ |
| **M21-2-A** · **Starttafel als Root** | eingebrannte `STARTTAFEL` (ROSTAF seq 1) ersetzt `VERLAG_ANKER` als **einzige** Wurzel: `update`-Anker = Verlagschlüssel (unverändert), `tafel`-Anker = Verwaltung (Platzhalter-Saame, s. offene Punkte); Verifizierer und Verlegerliste tafel-getrieben, Absagen benannt (§17) | Unit: `rossanker/tests/starttafel.rs` (Wurzel fest verglichen, Zweckbindung, Wechsel braucht Verwaltungssignatur); QEMU: `journal-qemu.sh` + `akte-qemu.sh` grün — fremd-signiertes Depot bleibt abgewiesen, Verkettung ok, seq-Folge über Boot 2 bewiesen | ✅ |
| **M21-2-B** · **Wechsel-Pforte + QEMU** | persistierter Tafel-**Stand** (`ROSSAFV1`, State-Partition Abstand 36) und **Anti-Rollback-Boden** (`ROSSAFB1`, Abstand 68) im gemeinsamen Rahmen-Codec `rossanker::datei`; Boot-Reihenfolge Boden → Stand → Pforte; **Kandidat** (`ROSSAFK1`) nackt auf dem Wechselmedium bei LBA 2048, geprüft **gegen die alte Tafel**; Wechsel nur auf echten Tastendruck `T`, Vollzug = schreiben + rücklesen + Boden merken + Journal-Satz; Stand-`seq` unter dem Boden ⇒ verworfen, Stand fehlt bei gemerktem Boden ⇒ niemand beglaubigt (kein Rückfall auf die Starttafel); Pforte ruht bei wurzelloser Wurzel (Rescue); Signatur-Absagen nach Pflicht benannt (§17: `update` fürs Depot, `update`/`modul` für Modul-Sonde) | QEMU-Vierfachstart unter KVM (`scripts/tafel-qemu.sh`, Bilder bleiben zwischen den Läufen erhalten): **Lauf 1** Kandidat seq 2 liegt, keine Taste ⇒ „keine Taste — Wechsel unterbleibt”, Wechselmedium per SHA-256 bytegleich, Fremd-Paket benannt abgewiesen („Signaturschluessel nicht auf der Tafel”); **Lauf 2** Taste `T` per QMP ⇒ „gewechselt seq 1 -> 2”, „gesichert”, Boden gemerkt, **dasselbe Fremd-Paket** (Saame „Ross M21 Fremdanker Probe”, `c6950869…`) jetzt angenommen *(seit M21-2-C wandert hier der Grund eine Stufe vor: die Signatur gilt, die Zählung fehlt — `urkunden-qemu.sh` beweist die Aufnahme mit Bündel)*; **Stand-Prüfung** mit derselben Lesebahn (`kernel/examples/tafel_stand.rs`): seq 2, drei Anker, Boden seq 2 und Journal-Satz „Anker-Tafel: gewechselt seq 1 -> 2” (S-3); **Lauf 3** ohne Befehl ⇒ „Stand von der Scheibe — seq 2”, liegengebliebener Kandidat als Wiederholung abgelehnt, Fremd-Paket gilt weiter; **Lauf 4** Stand-Gebiet gelöscht, Boden erhalten ⇒ „Tafelstand fehlt, Boden merkt seq 2 — niemand beglaubigt (fail-closed)”, Pforte ruht, Paketverwaltung ruht. Dazu 24 Unit-Tests des Rahmen-Codecs (`rossanker::datei`), Host-Prüfer `tafel_pruefen.rs`, Fremd-Saame in `scripts/mkpaket.py`/`mkbtrfs.py --fremdpaket`; Regressionen `journal-qemu.sh` und `akte-qemu.sh` grün; Workspace-Tests und Clippy (Host **und** UEFI) `-D warnings` clean, rustfmt clean | ✅ |
| **M21-2-C** · **Urkunden-Zählung (zweite Stufe)** | Zählung **hinter** der Signaturentscheidung: Im Ok-Zweig nach der Sperrenprüfung muss für jedes Paket eines **fremden Verlags** (Anker-Zweck `modul`) ein **Bündel** (`ROSSPRU1`-Rahmen, 144-Byte-Urkunden, ≤ 32) in `/Pakete` auf den **Paket-Digest** zeigen und **≥ 1 unabhängigen Prüfer** der Tafel zählen; des Verlags eigene Pakete (`update`-Anker) sind frei — **der Verlag prüft nie sich selbst**, der Autor zählt nie mit; fehlt die Zählung, **nimmt die Pforte ihr Angebot zurück** (`vorrat_entnehmen`), jede Absage **benannt** im Journal (`melde_gegenpruefung`, S-3, Fundquelle = Ablage-Pfad); Bündel sind kein Vertrauensgegenstand ⇒ keine Sperrliste, unlesbare Rahmen zählen nicht und werden benannt (`Buendelfehler` vierfach: Rahmen/Leer/RasterFremd/ZuViele); reine Funktion `urkunden_gegen_tafel`, Host-Gerüst `urkunden_bauen.rs`, Bild-Beilage `mkbtrfs.py --buendel` (Inode 273) | QEMU-Vierfachstart (`scripts/urkunden-qemu.sh`): **Lauf 1** ohne Taste ⇒ Kette weist benannt ab, Zählung wirkte nie; **Lauf 2** Taste `T`, **kein Bündel** ⇒ Siegel echt, Angebot zurückgenommen, Vorrat 0, Journal-Rohcheck (`dd skip=24582`) findet „Paket /Pakete/fremd.schub.rpp — Gegenpruefung nicht erreicht: keine gueltige Pruefer-Urkunde gefunden”; **Lauf 3** echtes Bündel (Prüfer-Anker „Ross M21 Prueferanker Probe”, Bindung byte-identisch gegen das Bild-Paket geprüft) ⇒ Fremd-Paket im Vorrat 3/1; **Lauf 4** Bündel vom **fremden** Prüferschlüssel ⇒ „Urkunde 1: Schluessel nicht auf der Tafel”, Vorrat 0. Dazu 2 neue Unit-Tests (`buendel_rahmen_und_raster`, `zaehlung_am_gelesenen_buendel_…`: Duo zählt einfach, Autor und Nicht-Pruefer-Zweck nicht); Regressionen `tafel/journal/akte-qemu.sh` grün, Workspace-Tests, Clippy Host + UEFI `-D warnings`, rustfmt clean | ✅ |

| **M21-2-D** · **`akte`-Anker aus der Tafel** | die Geltung des Akten-Signierers wandert aus der Quelltext-Konstante in die Struktur: die eingebrannte `STARTTAFEL` wächst auf **drei** Einträge — der aus dem Anlagen-Saame geleitete Public Key steht als `akte`-Anker auf ihr (fest verglichen: `c75de289…`, Unit-Test, kein Neubau darf ihn stillschweigend ändern); der Kernel prüft **vor jedem Export** gegen die **aktive** Tafel (`gaeltiger_anker`, Zweck `akte`, fail-closed — keine Geltung, kein Export), die Verweigerung meldet er ins Journal und sichert es selbst (die reguläre Sicherung liegt vor der Akte-Frage); `BEWEIS_GEHEIM_ANLAGE` ist damit nur noch **Schlüssel-Speicher**, nicht mehr Geltungs-Quelle — wechselbar und sperrbar wie jedes andere Vertrauen; `pruefakte` erhält `--tafel <datei>` (Ankerliste = gültige `akte`-Einträge der Tafel, roh oder im Stand-/Kandidaten-Rahmen; Tafel ohne `akte`-Anker beglaubigt nichts) | QEMU-Dreifachstart (`scripts/akte-qemu.sh` nachgezogen): **Lauf B** echter Tastendruck `E` ⇒ Export, Verifizierer bestätigt Signierer `c75de289…`; **Tafel-Positiv** `pruefakte --tafel starttafel.bin` gegen das echte Medium ⇒ gilt; **Tafel-Negativ** gegen eine Tafel ohne `akte`-Eintrag ⇒ „nichts wird beglaubigt (fail-closed)”; **Lauf C** Wechsel (`T`) auf Kandidaten seq 2 **ohne** `akte`-Eintrag, dann `E` ⇒ „kein gueltiger akte-Anker in der Tafel — Export verweigert (fail-closed)”, kein Export, Journal-Rohcheck findet die Verweigerung auf der Scheibe (S-3). Dazu Unit `anlagen_anker_gilt_nur_fuer_akte` (Zweckbindung: derselbe Schlüssel gilt für `update`/`tafel`/`pruefung`/`modul` **nicht**); Regressionen `tafel/journal/urkunden-qemu.sh` grün; Workspace-Tests, Clippy Host + UEFI `-D warnings`, rustfmt clean | ✅ |

## Offene Punkte (nicht als erledigt ausgebucht)

1. **Starttafel-Besetzung**: wer sind die ersten M Anker-Inhaber, und wie ist
   ihr Saamen verwahrt (Offline-Saamen, Papier-Fingerabdruck)?
2. **Quorum-Zahlen** je Zweck (3/5-Vorschlag nur für `tafel`).
3. **Zählregel der Zulassung** — seit **M21-2-C** in Kraft (Schwelle 1
   unabhängiger Prüfer, nur Fremdverlage des Zwecks `modul`, Autor zählt
   nie, Bündel als Seitenstück, Abschnitt „Die Zählung als zweite Stufe”).
   **Offen bleibt die Fristen-Auslegung**: `gültig_bis` auf der Tafel und
   `zeit_stempeln` in der Urkunde kann der Kernel **ohne echte Uhr nicht
   prüfen** — bis eine Zeitquelle gesetzt ist (Netz-Bezug oder vom
   Benutzer gesetzte Uhr, beides noch unentschieden), ist jede Urkunde
   zeitlich unbeschränkt zugelassen; die Anzeige „abgelaufen” gilt nur im
   Host-Modell (`rossanker::urkunde::pruefen` mit `zeit`).
4. Der **Platzhalter-Anlagen-Saame** aus M14-3 (`BEWEIS_GEHEIM_ANLAGE`) — seit
   **M21-2-D** gilt sein Anker **über die Tafel**: die `akte`-Befugnis kommt
   aus dem `akte`-Eintrag der aktiven Tafel (Export-Gate im Kernel,
   `pruefakte --tafel`), die Konstante ist nur noch Schlüssel-Speicher.
   **Offen bleibt die Verwahrung**: wer den echten Geräte-Saamen hält, wer
   `akte`-Anker ausgibt und widerruft (docs/32) — bis dahin trägt die Tafel
   denselben dokumentierten Platzhalter, den M14-3 bewiesen hat (§17:
   Struktur ≠ Betrieb).

## Bezug zu Bestand und Toren

`rosslib::ed25519`/`sha` (M13, S-1 ✅) · `BeglaubigterVerifizierer` (Prüfung ≠
Beglaubigung, §13-Tor M13/5) · `zweckpruefung` (M12, `docs/30`) · Sperrliste
(Revocation-Pfad seit M13) · `pruefakte --anker <hex>` (übt Anker-Fremdprüfung
seit M14-3) · `mkpaket.py` (Signier-Spur beliebig vieler Schlüssel) ·
Journal-Satz-Pflicht (S-3, M14 ✅). **Erster Verbraucher ist M15**
(Ausführungspforte): ihre Allowliste **ist** diese Tafel. Meilenstein-Gate
(§13): jede Vertrauensänderung nennt Zweck und Quorum — oder benennt die
Lücke ehrlich.
