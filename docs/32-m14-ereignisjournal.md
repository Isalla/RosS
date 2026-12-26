# 32 — M14: Ereignisjournal & Beweiskette (S-3 + S-8: jeder Fehlweg bleibt spürbar)

**Geöffnet 2026-12-26 — aktive Baustelle.** Dies ist die Meilensteintafel zu den
Sicherheitspunkten **S-3** (Ereignisjournal) und **S-8** (Beweiskette) aus
[`docs/23`](23-sicherheits-modell.md). M14 ist der **direkte Nachfolger von M13**:
Seit der echten Krypto-Wurzel kann Ross Einträge **kryptografisch verketten** —
vorher war „unauslöschlich gemeldet" nur ein Versprechen, kein Beweis.

## Warum jetzt (die eine Lücke)

Grundregel 5 des Sicherheitsmodells lautet: *„Jeder Fehlweg wird benannt und bleibt
spürbar. Kein verschluckter Exit, keine verworfene Signatur **ohne Eintrag ins
Ereignisjournal (S-3)**."* Diese Regel gilt seit dem Entwurf — aber das **Journal
selbst existiert nicht**. today wird ein Fund (abgewiesene Signatur, fremde
Ausführungsquelle, EPT-Verletzung) auf Konsole/Seriellog gemeldet und ist danach
**flüchtig**: kein Boot-historischer, manipulationssicherer Beleg. Damit ist
weder V3 („Fund geht ins Journal") noch S-8 (Behörden-Übergabe) noch S-9
(Vorfall-Analyse) erfüllbar. M14 legt das Fundament, in das alle späteren
S-Pakete einspeisen.

> **M14 baut ein Anhängen-only, hashverkettetes Journal auf der bestehenden
> State-Partition.** Es verschiebt **keine** Grenze; es nutzt nur M13-Digest
> (`rosslib::sha` → `rossmod::krypto::Sha256Digester`).

## Grundlegende Entscheidung (festgelegt)

- **Ablage: State-Partition, anhängend (append-only).** Ross hat bereits
  `rossblk::zustand` (48-Byte-Datensätze, `plan::T_STATE`, gelesen ab `base_lba`)
  und die Modulsperrliste dort verankert. Das Journal ist ein **Ring aus
  festen Datensätzen** auf derselben Partition — kein neuer Speicherpfad, kein
  neues Dateisystem.
- **Integrität: Hashkette mit echter Krypto.** Jeder Eintrag trägt
  `fort = SHA-256(vorheriger_fort ‖ eintrag)`. Wer einen alten Eintrag ändert,
  bricht die Kette — Vorwärtsprüfung beim Lesen findet die Bruchstelle. Die
  Verkettung nutzt **ausschließlich** `Sha256Digester` aus M13; keine neue
  Krypto, kein Fremd-Crate.
- **Kein Auto-Upload (S-5-Grenze bleibt).** Das Journal ist **lokal**. Behörden-
  Übergabe (S-8) ist ein **vom Nutzer ausgelöster** Export einer signierten
  Akte, nie ein heimlicher Versand (docs/23 Grundregel + S-5-Antrag).
- **fail-closed beim Schreiben.** Ist die Partition voll/unkalzbar, bleibt der
  **Fehlweg selbst** eine Konsolen-/Serienmeldung („Journal voll — Ereignis nur
  flüchtig gemeldet"); ein Fund darf **nicht** stillschweigend verloren gehen,
  nur weil der Dauerpfad knapp ist.

## Die Arbeitspakete (Reihenfolge ist der Hebel)

| Paket | Inhalt | Abnahme | Stand |
|---|---|---|---|
| **M14-1** · **Journal-Kern** | `rossjournal` (no_std, `forbid(unsafe_code)`, nur `rosslib`): fester 256-Byte-Datensatz (explizite `Art`/`Quelle`-Codes, `zeit` optional, `text` ≤ 166 B mit Kürzungs-Flag), **Hashkette** über `rosslib::sha` (SHA-256, Genesis-Anker), gespeicherter Scheiben-Fort gegen Inhalt (`ist_unversehrt`), `pruefen`/`pruefen_gegen` (Lücke/Verkettung/Fort/Fall/Genesis/KopfVerloren), fester Ring (ältester weicht, Kopf bleibt prüfbar) | Host-Unit-Tests (18 grün): Anhängen↔Lesen-Rundlauf; Bit-Kipp im alten Eintrag ⇒ Kette nennt exakt die Bruchstelle; Ring voll ⇒ ältester weicht, `pruefen_gegen` findet Rollback/Abschneiden als `KopfVerloren`; leeres Journal ⇒ „0 Einträge", kein Panic; Clippy `-D warnings` + `fmt --check` clean | ✅ |
| **M14-2** · **Erste Einspeiser** | V1-Absagen (Signatur ungültig / `KeinVerlag`), V3-Funde (Start aus fremder Quelle — von M15 vorgesehen, hier die Schnittstelle), V7-EPT-Verletzungen (`rosshyp::ept`) rufen `journal::schreibe` statt nur zu drucken | QEMU: ein absichtlich falsch signiertes Paket und eine provozierte EPT-Verletzung erscheinen nach Boot **im Journal** (Serien-Report listet sie mit Verkettungsstatus `ok`); Host-Test: `rosshyp`-Ereignis → ein Journal-Datensatz | ⏳ |
| **M14-3** · **Beweiskette & Übergabe (S-8)** | signierter **Akte-Export** (Ed25519 über Kettenkopf, M13-`Ed25519Signer`) auf Wechseldatenträger/Cloud-Ordner, **nur auf ausdrücklichen Nutzerbefehl**; Verifizierer prüft Kette + Signatur | Host: exportierte Akte gegen fremden Anker ⇒ abgelehnt; Manipulation eines Eintrags ⇒ Verifizierer nennt Brichtstelle; kein Pfad schreibt/verschickt ohne Nutzerbefehl (Test: ohne Befehl bleibt die Partition unverändert) | ⏳ |

**Reihenfolge:** M14-1 (Kette ist Fundament) → M14-2 (Einspeiser brauchen den Kern)
→ M14-3 (Akte braucht volle Kette). Jedes Paket einzeln abnehmbar.

## Bezug zu Bestand und Toren

- Baut **nur** auf Bestehendem auf: `rossblk::zustand`/`plan` (State-Partition),
  `rosslib::sha` + `rossmod::krypto` (M13), `rosshyp::ept`/`gasttafel` (V7),
  `rosspaket::verlag`/`rossmod::container` (V1-Absagen). **Keine** neue Grenze,
  **kein** Interface-Wechsel.
- **Entblockt:** V3-Ausführungspforte (M15, speist Funde ein), S-2/S-6-Wächter
  (M16, meldet Muster ins Journal), S-9 Vorfall-Analyse (liest das Journal).
- Erfüllt Grundregel 5 **zum ersten Mal real** statt nur als Absicht.

## §13-Tor (Audit vor Abnahme von M14)

1. **Kein unsafe, keine Fremd-Crates:** `rossjournal` bleibt `no_std` +
   `forbid(unsafe_code)`; `Cargo.lock` bekommt **kein** neues Crate.
2. **Kette ist echt:** Verkettung nutzt `Sha256Digester` (M13), kein FNV/Toy;
   Bit-Änderung **irgendeines** Eintrags bricht die Vorwärtsprüfung.
3. **fail-closed:** Journal voll / Partition unkalzbar ⇒ Fehlweg bleibt als
   flüchtige Meldung sichtbar, nie stummer Verlust; abgeschnittener Export ⇒
   Verifizierer lehnt.
4. **Nutzer-Souveränität (S-5-Grenze):** kein Auto-Upload; Export nur auf
   ausdrücklichen Befehl; Test beweist: ohne Befehl bleibt alles lokal.
5. **Kein Lauschen:** Journal ist passiver Speicher; es öffnet keine Pforte
   (V5). Behörden-Übergabe ist Datei-Export, kein Netzwerk-Dienst.
6. **Ressourcen hart gekappt:** Eintragstext-Kappe, Ringgröße fest,
   Lese-/Exportpfad mit `checked_*`-Arithmetik (Muster M6-Tor F5).

## Leitplanken (RosS-Kurs — unverrückbar)

- **keine Fremd-Crates, kein unsafe**; Krypto nur über M13-Primitive.
- **Journal ist lokal;** Übergabe nur auf Nutzerbefehl (kein Auto-Upload).
- **Jeder Fehlweg sichtbar;** „schreib nicht ins Journal" ist ein Fund, kein Feature.
- **keine Hardware** — Host-Tests + QEMU; M9/M10/M11-Gerätespur bleibt unberührt.

## Ein-Satz-Fassung

*M14 baut ein anhängendes, mit echter Krypto (SHA-256, M13) verkettetes
Ereignisjournal auf der bestehenden State-Partition, speist die ersten Funde
(V1-Absagen, V7-EPT-Verletzungen) ein und macht damit „jeder Fehlweg bleibt
spürbar" erstmals zu einem manipulationssicheren, lokal übergebenen Beweis.*
