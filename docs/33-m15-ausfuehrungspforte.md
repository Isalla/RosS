# 33 — M15: Ausführungspforte (V3: nur Beglaubigtes läuft — als lebender Gate)

**Geöffnet 2026-12-26 — Baustelle seit 2026-12-28 aktiv (M15-1 genommen,
M15-1-B Zweck-Bürgschaft auf Unterordnung gestellt, M15-2 angebunden).**
Meilensteintafel zum Sicherheitspunkt **V3** (Allowliste als Ausführungspforte)
aus [`docs/23`](23-sicherheits-modell.md). M13 hat das **Backend** (echte
Signaturprüfung) geliefert; M15 macht aus der Prüfung eine **Pforte**, durch die
im Produktionspfad tatsächlich nichts Unbeglaubigtes kommt — und meldet jeden
Versuch ins Journal (M14).

## Warum (die Lücke ehrlich)

Die Bausteine sind da, aber nicht als **Gate verkettet**:
- `rosspaket::verlag` prüft **Beglaubigung** (Ist der Schlüssel ein Verleger?),
- `rossmod::container` + M13 prüfen **Signatur** (Stimmen die Bytes?),
- `rossmod::zweckpruefung` prüft **Zweck/Einstieg** (M12).

Was fehlt, ist der **eine Produktionspfad**, der bei jedem Start (Treiber,
Modul, Nutzerprogramm) diese Prüfung **erzwingt** und einen Fund „Start aus
fremder Quelle" **ins M14-Journal** schreibt statt nur zu drucken. docs/23 sagt
V3 offen ⏳. M15 schließt genau das — ohne eine neue Grenze.

## Grundlegende Entscheidung (festgelegt)

- **Prüfung ≠ Beglaubigung bleibt getrennt** (M13-Leitplanke): die Pforte fragt
  erst Signatur (echte Krypto), dann Verleger-Allowliste, dann Zweck. Ein
  kryptografisch gültiges Paket eines **Unbekannten** wird abgelehnt (V3-Kern).
- **Die Allowliste ist die Anker-Tafel** (seit M21 entschieden, docs/39:
  „M15s Allowliste ist diese Tafel"): der frühere Plan einer *separaten*
  Allowliste auf der State-Partition ist damit überholt — der **Stand**
  (`ROSSAFV1`, M21-2-B) liegt bereits persistiert auf der State-Partition
  und wird im Boot **vor** allen Verbrauchern geladen; Rotation/Revocation
  sind Tafel-Wechsel mit Quorum, keine zweite Liste.
- **Zweckbindung mit Unterordnung statt Mischliste:** die Aufnahme
  (`angebot::aufnehmen`) prüft `update` und `modul` in *einer* Verlegerliste;
  die Pforte prüft **zweckgebunden**, aber **asymmetrisch** (Nutzerentscheid
  M15-1-B, 2026-12-28): ein Depot (Schreibweg auf den A/B-Slot) verlangt
  ausschließlich den gültigen `update`-Anker — ein `modul`-Anker bürgt dafür
  **nie** (§17: Zweck ≠ Recht, wie bei `akte` in M21-2-D). Ein Modul lässt
  den `modul`- **oder** den `update`-Anker zu: der `update`-Anker dürfte
  bereits das ganze System überschreiben, die Modul-Auslieferung ist keine
  *neue* Erlaubnis, die aus einem Zweck herausgelesen würde — **Unterordnung**,
  nie umgekehrt. (Beide Starttafeln tragen keinen `modul`-Eintrag, und
  `scripts/mkpaket.py` signiert Modul-Pakete mit dem `update`-Saamen; die
  M21-2-B-Verlegerpflicht bündelte genau das schon bewusst.) Welcher Anker
  gebürgt hat, steht sichtbar in `Freigabe::buerge` — die Bindung bleibt
  entschieden, nicht verwischt. Und die Pforte prüft bei **jedem Start**
  gegen die aktive Tafel, nicht einmal bei der Aufnahme.
- **Nutzerprogramme erben dieselbe Pforte** wie Module — keine Zweit-Klasse.
- **Fail-closed:** Pfade nicht erfüllbar ⇒ Start verweigert, **und** Eintrag ins
  Journal (M14). Kein stillschweigendes Durchlassen. Der V3-Einspeiser
  `melde_fremde_quelle` (von M14-2 vorbereitet) ist der einzige Meldeweg.

## Die Arbeitspakete

| Paket | Inhalt | Abnahme | Stand |
|---|---|---|---|
| **M15-1** · **Pforten-Kern** | neues Modul `rosspaket::pforte` (`no_std`, kein I/O, nur `rosslib`/`rossmod`/`rossanker`): `erlaube(paket, tafel_bytes, zeit) -> Result<Freigabe, Abweisung>` verkettet die Stufen in **fester Reihenfolge** — 1. Signatur (reine Ed25519-Krypto, `Ed25519Verifier`, noch ohne jede Liste), 2. Verlag (= **Anker-Tafel**, pflichtgebunden mit Unterordnung: Ziel `kernel` ⇒ nur der `update`-Anker bürgt, Ziel Modul ⇒ `modul` **oder** `update`; die gültigen bürgenden Anker dieser Pflicht bilden die Verlegerliste — Regel `buergt`), 3. Zweck (volle Aufnahme-Kette: Deskriptor → Manifest → M12-2-Deckung/Einstieg). Voraussetzung vor der Kette: unlesbare Tafel ⇒ niemand beglaubigt (fail-closed). 19 Absagegründe **benannt** (`Abweisung`), jeder mit festem Journal-Text (`grund()`); `ist_vertrauenssache()` scheidet Vertrauenssachen (Journal-Art `FremdeQuelle`) von Struktur-/Zweckmängeln (V1-Kanal); leere Liste nennt den wahren Grund am eigenen Schlüssel (`AnkerGesperrt`/`AnkerAusgelaufen` statt Lücken-Raten); Fristen nur bei mitgegebener Zeit (offener Punkt docs/39/3) | **Host-Integrationstests mit echter Krypto (`rosspaket/tests/pforte.rs`, 17 grün):** Modul mit `modul`-Anker ⇒ frei (Herausgeber = Tafel-Eintrag, nie Paketfeld, §17); Depot mit `update`-Anker ⇒ frei; **`update`-Anker startet ein Modul sichtbar untergeordnet (`buerge = Update`), der `modul`-Anker startet kein Depot** (`ZweckFremd` — die scharfe Richtung, zugleich Referenzbeweis, dass die *Aufnahme* mit gemischter Liste dasselbe Depot-Paket durchlässt: die Pforte ist die Verschärfung); fremde Zwecke (`pruefung`, `tafel`, `akte`) bürgen für keinen Start (beide Richtungen benennen `ZweckFremd`, nicht „nicht auf der Liste”); unbekannter Schlüssel echt signiert ⇒ `KeinVerlag` + benannter Text; Signaturbruch bei unbekanntem Schlüssel nennt die **Signatur** (Stufe 1 vor Stufe 2); unlesbare Tafel ⇒ `TafelUnlesbar` auch bei bester Signatur; Tafel ohne bürgenden Anker ⇒ `KeineAnker` (nicht „leere Liste = frei”); widerrufener Anker ⇒ `AnkerGesperrt` — auch dann, wenn er der einzige `update`-Anker war (Sperre erscheint nicht als Lücke; zweiter Anker gilt unbenommen — Vorweg von M15-3, kein Brick); Frist nur mit Zeit (`AnkerAusgelaufen` bei `Some`, frei bei `None`); Geisterpfad ⇒ `Zweck(DateiFehlt)` benannt mit Pfad und **keine** Vertrauenssache; Kernel-Paket mit Manifest ⇒ `KernelZusatz`; `vorrat_durch_pforte` füllt das Regal nur nach Freigabe (Absage hinterlässt kein Angebot); jeder Grund eindeutig und nicht leer. Dazu: `rosspaket` erhält `rossanker`-Abhängigkeit (kein Zyklus), `schluessel_ident` wird crate-intern sichtbar. **M15-1-B** (Folgecommit, nicht amendiert): Zweckbindung auf die asymmetrische Regel umgestellt (Test `modul_anker_startet_kein_depot_zweckfremd` als Beweiskern, `update_anker_startet_modul_unterordnung` als Gegenrichtung). Workspace-Tests grün, Clippy Host + **UEFI** `-D warnings` clean (Pforte baut `no_std` in den Kernel), rustfmt clean | ✅ |
| **M15-2** · **Production-Anbindung** | beide Startpunkte des Kernels laufen durch die Pforte gegen die **aktive** Tafel (`wurzel_bytes()` — Stand überlebt den Boot, M21-2-B): (a) `paket_nachweis` füllt den Vorrat über `Verwaltung::vorrat_durch_pforte` (statt direkter Aufnahme; die Verlegerliste wird nicht mehr vorgeladen — die Pforte legt sie je Fund pflichtgebunden aus der Tafel aus), (b) `depot_anlegen` ruft `pforte::erlaube` **vor** Anti-Rollback und `root.bin`-Prüfung und verlangt zusätzlich die Pflicht `update` (ein Modul-Paket des Verlags schreibt den Slot nicht). Absage speist `journal::melde_start` ⇒ `melde_fremde_quelle` (`Art::FremdeQuelle`, V3 — seit M14-2 bereit, von M15-2 erstmals gerufen); Nicht-Vertrauenssachen bleiben im Kanal `melde_signatur`; Freigabe meldet nichts (Vollzug ist kein Fehlweg). Die eigene Grund-Raterei des Kernels (`signatur_absage`, `vertrauens_verifizierer`, `verleger_verifizierer`, `update_anker`) ist entfernt — eine Entscheidung, ein Grund; `verleger_anker` bleibt als Fail-closed-Frühcheck der Verwaltung. Harness nachgezogen: `tafel-qemu.sh` Lauf 1 erhält den **Journal-Rohcheck** des V3-Fundes („Start aus fremder Quelle” — dieser Präfix kommt ausschließlich aus `melde_fremde_quelle`), `journal-qemu.sh` erwartet den Depot-Fund nun als `fremde Quelle` im Report (statt `Signatur`); `boot-qemu.sh` E46/E65 zogen auf den ehrlichen Herausgeber-Text `von tafel-0` (die Erwartung „Ross-Werkstatt” stammte aus der Zeit der eingebrannten Einzelkonstante und war seit M21-2-A überfällig — der Name kommt nun aus dem Tafel-Eintrag, nie aus einem Paketfeld, §17) | QEMU grün: `tafel-qemu.sh` Lauf 1 weist das Fremd-Paket benannt ab **und** der V3-Fund steht im Journal-Rohcheck auf der Scheibe (S-3); `journal-qemu.sh` Boot 1/2 melden den Depot-Fund als `fremde Quelle`, Verkettung ok, Persistenz über den Neustart; `urkunden-qemu.sh` vier Läufe unverändert; `boot-qemu.sh` schwere A/B-Bahn ohne Regressionsfall — E13 „nonce 7 ueber Boden 0”, E14/E15 Slot B, E47/E63 „Vorrat gebaut — 0 abgewiesen”, Abnahme-Kette Fehlschläge 0 | ✅ |
| **M15-3** · **Rotation & Revocation** |Builder `tafel_bauen` erhält `--sperre SAAME` (wiederholbar): derselbe Anker wird mit `FLAG_GESPERRT` geschrieben — **Eintrag bleibt sichtbar auf der Tafel, nur die Geltung endet**; ein widerrufener Verwaltungs-Anker unterschreibt keinen Kandidaten mehr (Quorum-Ausnahme im Builder). Fünf neue Host-Tests (`rosspaket/tests/pforte.rs`, 22 grün): Widerruf des `update`-Ankers sperrt Depot **und** Modul (gleicher Schlüssel, `AnkerGesperrt`, Grund „Anker widerrufen”, Vertrauenssache), Widerruf des `modul`-Ankers nennt den **wahren Grund am eigenen Schlüssel** statt „nicht auf der Tafel” (S-3, kein Lücken-Raten), die übrigen Anker gelten unbenommen (keine Nebenwirkung), und `vorrat_durch_pforte` lässst widerrufenes Paket das Regal nicht erreichen. **QEMU-Wechselbeweis (`scripts/wechsel-qemu.sh`, neu, drei Bootes an derselben Platte, Wechsel jeweils per echter QMP-Taste `T`):** Lauf 1 seq 1→2 — Fremd-Anker und Prüfer-Anker treten bei, das Fremd-Paket steht mit gültiger Prüfer-Urkunde im Vorrat (Positivkontrolle), kein Widerruf im Journal; Lauf 2 seq 2→3 — derselbe Fremd-Anker widerrufen, **dasselbe Paket, das eben noch im Vorrat stand**, wird an der Ausführungspforte mit dem wahren Grund „Anker widerrufen” abgewiesen (nicht „Signaturschluessel nicht auf der Tafel” — die Tafel trägt ihn noch; die gültige Prüfer-Urkunde nützt dem widerrufenen Autor nichts, weil die Pforte **vor** der Zählstufe entscheidet) und steht als V3-Fund („Start aus fremder Quelle”) im Journal-Rohcheck; Lauf 3 seq 3→4 — zusätzlich der Verlags-Anker widerrufen: das A/B-Depot desselben Verlags, das bis eben angelegt wurde, sagt **vor** Anti-Rollback und `root.bin`-Prüfung ab („A/B-Depot: Anker widerrufen — Paket ignoriert”, Fund im Journal), Slot B bleibt byte-weise unverändert (S-5: die Absage schreibt nichts), die Verwaltung ruht fail-closed („Tafel ohne gültige update-/modul-Anker”), der Boot läuft durch (kein Brick); Stand-Prüfung am Bild: seq 4, Boden gemerkt seq 4, beide Widerrufe als „nicht gültig” gelistet, drei Wechsel-Sätze im Journal. Der Widerruf von **Prüfer**-Ankern zählte bereits seit M21-2-C nicht (`urkunde.rs` überspringt `gesperrt`) — unverändert, kein Rückfall | QEMU `wechsel-qemu.sh` grün (drei Bootes, Kette seq 1→4, Wechsel auf Befehl, Entzug wirksam, Slot-Inhalt erhalten); Wiederverwendung derselben Bild-Datei hält State/Journal über die Bootes — die letzten 33 LBAs (Backup-GPT) bleiben beim Depot-Umschreiben verschont; Wirt: Workspace-Tests grün (pforte 22), `tafel-/urkunden-/journal-/boot-/akte-qemu.sh` ohne Regressionsfall; die Update-Autor-Ausnahme der Zählstufe (`urkunden_gegen_tafel`) bleibt M21-2-C-Politik und ist hier bewusst nicht verschärft | ✅ |

## Bezug zu Bestand und Toren

- Nutzt `rosspaket::verlag`, `rossmod::{container, zweckpruefung}`, M13-Krypto,
  `rossblk::zustand` (State-Partition), `rossjournal` (M14). **Keine** neue Grenze.
- Setzt V3 von „⏳ Backend" auf „✅ lebende Pforte"; erfüllt docs/23 V3-Punkt
  („Fund geht ins Journal und ist damit unauslöschlich gemeldet") real.
- Liefert den V3-Fund-Einspeiser, den M14-2 vorbereitet.

## §13-Tor (Audit vor Abnahme von M15)

1. **Dreifachprüfung in fester Reihenfolge** (Signatur→Verlag→Zweck); kein Weg
   um eine Stufe herum; jede Absage hat einen benannten Grund.
2. **Jeder Fund im Journal** (M14) — kein Durchlassen ohne Spur; Test zählt
   Journal-Eintrag je Abweisung.
3. **fail-closed**; Widerruf brickt den Rechner nicht (read-only-Inhalt bleibt).
4. **kein unsafe / keine Fremd-Crates**; Allowlisten-Leser mit Längen-/Index-
   Kappen und `checked_*` (Muster M6-Tor).
5. **Nutzer-Souveränität:** Pforte erzwingt Herkunft, keine Gesinnung; kein
   Antivirus („bekanntes Schlecht"), nur „nur Beglaubigtes läuft".

## Ein-Satz-Fassung

*M15 verkettet die bestehenden Prüfungen (Signatur→Verleger-Allowliste→Zweck)
zu einer einzigen Ausführungspforte im Produktionspfad, die nichts
Unbeglaubigtes startet und jeden Versuch ins M14-Journal schreibt — und macht
damit V3 von einem Backend zu einer lebenden Grenze.*
