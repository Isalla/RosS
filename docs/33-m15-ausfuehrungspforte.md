# 33 — M15: Ausführungspforte (V3: nur Beglaubigtes läuft — als lebender Gate)

**Geöffnet 2026-12-26 — geplant, nach M14 (noch keine aktive Baustelle).**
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
- **Allowliste auf der State-Partition**, neben Sperrliste und Journal; sie wird
  **vor** jedem Treiberstart gelesen (Muster V2/Sperrliste). Rotation/Revocation
  = Änderungen an dieser Liste, signiert durch den Verleger-Anker.
- **Nutzerprogramme erben dieselbe Pforte** wie Module — keine Zweit-Klasse.
- **Fail-closed:** Pfade nicht erfüllbar ⇒ Start verweigert, **und** Eintrag ins
  Journal (M14). Kein stillschweigendes Durchlassen.

## Die Arbeitspakete

| Paket | Inhalt | Abnahme | Stand |
|---|---|---|---|
| **M15-1** · **Pforten-Kern** | `pforte::erlaube(quelle, signer, verlag, zweck) -> Ergebnis` vereint Signatur→Verlag→Zweck; jede Absage liefert Grund + speist `rossjournal` (M14) | Host-Tests: gültig+beglaubigt ⇒ durch; gültig+unbeglaubigt ⇒ `KeinVerlag` + Journaleintrag; Signatur falsch ⇒ `SignatureInvalid` + Eintrag; Zweck=Nicht-Einstieg ⇒ abgelehnt | ⏳ |
| **M15-2** · **Production-Anbindung** | Treiber-/Modulstart und Nutzerprogramm-Start laufen durch `pforte`; Allowliste von State-Partition gelesen **vor** Treiberstart | QEMU: ein unbenanntes/efremder Quellstart wird zur Bootzeit abgewiesen und steht im Journal-Report; beglaubigter Start läuft normal (kein Regressionsfall) | ⏳ |
| **M15-3** · **Rotation & Revocation** | Verleger-Key hinzufügen/entziehen über signierte Listenaktualisierung; widerrufener Key ⇒ frühere Pakete neuer Starts abgelehnt (Nonce/`min_version` wie V6) | Host: widerrufener Anker ⇒ betroffenes Paket ab jetzt `KeinVerlag`; bestehende Slot-Inhalte bleiben lesbar (kein Brick); Kette im Journal dokumentiert die Tat | ⏳ |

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
