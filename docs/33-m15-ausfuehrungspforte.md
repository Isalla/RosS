# 33 — M15: Ausführungspforte (V3: nur Beglaubigtes läuft — als lebender Gate)

**Geöffnet 2026-12-26 — Baustelle seit 2026-12-28 aktiv (M15-1 genommen).**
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
- **Zweckbindung statt Mischliste:** die Aufnahme (`angebot::aufnehmen`)
  prüft `update` und `modul` in *einer* Verlegerliste; die Pforte prüft
  **zweckgebunden** — ein Depot startet nur mit gültigem `update`-Anker,
  ein Modul nur mit gültigem `modul`-Anker (§17: Zweck ≠ Recht, wie bei
  `akte` in M21-2-D). Und sie prüft bei **jedem Start** gegen die aktive
  Tafel, nicht einmal bei der Aufnahme.
- **Nutzerprogramme erben dieselbe Pforte** wie Module — keine Zweit-Klasse.
- **Fail-closed:** Pfade nicht erfüllbar ⇒ Start verweigert, **und** Eintrag ins
  Journal (M14). Kein stillschweigendes Durchlassen. Der V3-Einspeiser
  `melde_fremde_quelle` (von M14-2 vorbereitet) ist der einzige Meldeweg.

## Die Arbeitspakete

| Paket | Inhalt | Abnahme | Stand |
|---|---|---|---|
| **M15-1** · **Pforten-Kern** | neues Modul `rosspaket::pforte` (`no_std`, kein I/O, nur `rosslib`/`rossmod`/`rossanker`): `erlaube(paket, tafel_bytes, zeit) -> Result<Freigabe, Abweisung>` verkettet die Stufen in **fester Reihenfolge** — 1. Signatur (reine Ed25519-Krypto, `Ed25519Verifier`, noch ohne jede Liste), 2. Verlag (= **Anker-Tafel**, zweckgebunden: Ziel `kernel` ⇒ Anker-Zweck `update`, Ziel Modul ⇒ `modul`; die gültigen Anker genau dieses Zwecks bilden die Verlegerliste), 3. Zweck (volle Aufnahme-Kette: Deskriptor → Manifest → M12-2-Deckung/Einstieg). Voraussetzung vor der Kette: unlesbare Tafel ⇒ niemand beglaubigt (fail-closed). 19 Absagegründe **benannt** (`Abweisung`), jeder mit festem Journal-Text (`grund()`) zur Einspeisung in `melde_fremde_quelle`; Fristen nur bei mitgegebener Zeit (offener Punkt docs/39/3) | **Host-Integrationstests mit echter Krypto (`rosspaket/tests/pforte.rs`, 13 grün):** Modul mit `modul`-Anker ⇒ frei (Herausgeber = Tafel-Eintrag, nie Paketfeld, §17); Depot mit `update`-Anker ⇒ frei; **`update`-Anker startet kein Modul und `modul`-Anker kein Depot** (`ZweckFremd` — zugleich der Referenzbeweis, dass die *Aufnahme* mit gemischter Liste dasselbe Paket durchlässt: die Pforte ist die Verschärfung); unbekannter Schlüssel echt signiert ⇒ `KeinVerlag` + benannter Text; Signaturbruch bei unbekanntem Schlüssel nennt die **Signatur** (Stufe 1 vor Stufe 2); unlesbare Tafel ⇒ `TafelUnlesbar` auch bei bester Signatur; Tafel ohne Anker des Zwecks ⇒ `KeineAnker` (nicht „leere Liste = frei”); widerrufener Anker ⇒ `AnkerGesperrt` (zweiter Anker gilt unbenommen — Vorweg von M15-3, kein Brick); Frist nur mit Zeit (`AnkerAusgelaufen` bei `Some`, frei bei `None`); Geisterpfad ⇒ `Zweck(DateiFehlt)` benannt mit Pfad; Kernel-Paket mit Manifest ⇒ `KernelZusatz`; jeder Grund eindeutig und nicht leer. Dazu: `rosspaket` erhält `rossanker`-Abhängigkeit (kein Zyklus), `schluessel_ident` wird crate-intern sichtbar. Workspace-Tests grün, Clippy Host + **UEFI** `-D warnings` clean (Pforte baut `no_std` in den Kernel), rustfmt clean | ✅ |
| **M15-2** · **Production-Anbindung** | Startpunkte im Kernel rufen `pforte::erlaube` gegen die **aktive** Tafel (`wurzel_bytes()` — Stand überlebt den Boot, M21-2-B); Absage speist `journal::melde_start` ⇒ `melde_fremde_quelle` (`Art::FremdeQuelle`, V3 — seit M14-2 bereit, bis jetzt ungerufen); Freigabe meldet nichts (Vollzug ist kein Fehlweg) | QEMU: ein fremd-signierter/ankerloser Start wird zur Bootzeit abgewiesen und steht im Journal-Rohcheck; beglaubigter Start läuft ohne Regressionsfall | ⏳ |
| **M15-3** · **Rotation & Revocation** | über **Tafel-Wechsel** erledigt die Pforte das meiste bereits (Rotation = neuer Anker per Quorum, Revocation = `FLAG_GESPERRT` — Host-Vorweg `widerrufener_anker_startet_nicht_mehr` bleibt); offen: QEMU-Beweis Wechsel-auf-Entzug ⇒ derselbe Start jetzt `AnkerGesperrt`/`ZweckFremd`, Inhalt bestehender Slots bleibt lesbar (kein Brick) | QEMU: Wechsel auf Tafel ohne/gesperrten Anker, danach verweigert die Pforte den Start benannt; Depot-Inhalt weiter lesbar | ⏳ |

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
