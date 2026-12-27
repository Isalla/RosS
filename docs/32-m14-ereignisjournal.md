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
selbst existiert nicht**. heute wird ein Fund (abgewiesene Signatur, fremde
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
- **Nachbarschaft ist Grenze.** Seit M21-2-B wohnen auf derselben
  State-Partition auch der **Anker-Tafel-Stand** (`ROSSAFV1`, Abstand 36 LBA) und
  sein **Anti-Rollback-Boden** (`ROSSAFB1`, Abstand 68) — direkt hinter dem
  Journal-Ring. Der Journal-Überzug (`journal::Ueberzug`) erzwingt fail-closed
  seine Grund- und Obergrenzen und fasst diese Gebiete **nie** an; die Tafel schreibt
  nie unter ihre Grundzahl. Zwei Schreiber, ein Adressplan, keine Überschneidung
  (§17: Nachbarschaft ist kein Recht).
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
| **M14-2** · **Erste Einspeiser + NVMe-Persistenz** | V1-Absagen (Signatur ungültig / `KeinVerlag`), V3-Funde (Start aus fremder Quelle — von M15 vorgesehen, hier die Schnittstelle), V7-EPT-Verletzungen (`rosshyp::ept`) rufen `journal::schreibe` statt nur zu drucken. **Persistenz:** der Ring liegt als Header (`ROJ1`) + fester Ring auf der State-Partition (LBA `state.first_lba+3`); Boot-Ende sichert, Boot-Anfang liest den Vorläufer und setzt die Folge fort | **Zwei-Boot-QEMU-Beweis (echtes KVM):** Boot 1 speist V1 (echt falsch signiertes Depot ⇒ „Depot abgewiesen — Signatur verworfen — Stufe 1") + V7 (EPT) und meldet „Verkettung ok (EPT, Signatur)", gesichert „seq 2 (Rücklesung ok)"; Boot 2 auf demselben Bild findet „Vorläufer von der Scheibe — 3 Sätze, seq 2 (**Kopf bestätigt**)" und wächst auf seq 5, Verkettung weiter `ok` ⇒ **Überleben des Neustarts bewiesen**. Host-Tests: `rossjournal`-Rundlauf (Anhängen↔Lesen, Bit-Kipp nennt Bruchstelle, Rollback ⇒ `KopfVerloren`); `rossnvme` 13 Tests inkl. fremde Spaetlingsantwort ⇒ Bahn bleibt frei | ✅ |
| **M14-3** · **Beweiskette & Übergabe (S-8)** | signierter **Akte-Export** (ROJA-Akte: Kettenkopf + Ring + Ed25519 über dieselbe M13-Wurzel) auf ein **erklärtes Wechselmedium** (NVMe-Seriennummer, nur ohne Ross-Layout), **nur auf ausdrücklichen Nutzerbefehl** (Taste `E` am Boot-Ende); Host-Verifizierer `pruefakte` prüft Format → Kette → Signatur → Anker → Kopf-Gleichheit | **Echter QEMU-Doppelboot (KVM, `scripts/akte-qemu.sh`):** Lauf A — Medium erkannt, niemand antwortet, Wechselmedium bleibt **byte-weise unverändert** (S-5-Wehr); Lauf B — echter Tastendruck `E` per QMP ⇒ Akte exportiert (`seq 5`, Rücklesung ok); Verifizierer bestätigt die echte Akte (Kette, seq-Gleichheit Boot↔Prüfer, Anlagen-Anker) und **verwirft ein gekippeltes Byte benannt** („Verkettung gebrochen bei seq 5 — Fort gefälscht"). Host: fremder Anker ⇒ abgelehnt; Platte **mit** Ross-Layout wird trotz Akten-SN nie zum Exportziel. Kein Netzwerk-Pfad, kein Dienst | ✅ |

**Reihenfolge:** M14-1 (Kette ist Fundament) → M14-2 (Einspeiser brauchen den Kern)
→ M14-3 (Akte braucht volle Kette). Jedes Paket einzeln abnehmbar.

## Abnahme-Notiz M14-2 (2026-12-27, echter KVM-Boot)

- **Persistenz bewiesen** mit `scripts/journal-qemu.sh` (Zwei-Boot-Harness auf einer
  Ross-Platte mit State-Partition + bewusst **falsch signiertem** Depot
  `mkupdate.py --falsch`): Boot 1 speist V1 (echte Signaturentwarnung) + V7 (EPT) und
  sichert den Ring auf NVMe (Rücklesung bestätigt `seq`); Boot 2 auf demselben Bild
  lädt den Vorläufer, bestätigt den persistierten Kopf (`pruefen_gegen` ⇒
  „Kopf bestätigt") und setzt die Folge fort (`seq` steigt). Der Endreport prüft die
  **innere Kette** der ganzen Folge; die Anker-Gleichheit gilt am **Ladezeitpunkt**,
  bevor neue Sätze den Kopf weiterdrehen. Das Journal bleibt **lokal** — Export und
  Kopf-Signatur (Ed25519) sind M14-3, hier nicht behauptet.
- **Nebenbefund NVMe-Schreibbahn (behoben):** Der **UEFI-eigene** NVMe-Treiber kann
  den Controller mitten im Boot zurücksetzen (CC.EN) — damit sind **alle** Queues
  fort, auch unser eigenes Paar auf Queue-ID 32, und Schreib-/Lesekommandos laufen in
  Timeout (die CQ zeigt dann strukturierte Fremd-Antworten des UEFI-Paares). Fix:
  `NvmePlatte::erneuaufbau` baut den Treiber bei einem `Io`-Fehl genau einmal komplett
  neu auf und wiederholt das Kommando — am echten Boot als „Bahn wieder offen" belegt.
  Zusätzlich legt der Kernel sein IO-Paar bewusst auf Queue-ID 32 (nicht Paar 1, das
  der UEFI-Treiber im BDS belegt). Die Treiberantwort überspringt fremde CIDs
  ohnehin (Test `fremde_spaetlingsantwort_verstopft_den_ring_nicht`).
- **Voll-Regression `scripts/boot-qemu.sh`:** eine Zeile schlägt fehl — **E39
  „Desktop-Taste"** (`taste_gesehen` bleibt aus, Phase-2-ConIn-Fenster verpasst die
  per QMP gesandte Taste). Dieser Fehlschlag ist **vorbestehend**: er tritt auf dem
  M14-2-A-Commit (`299fe1c`) **identisch** auf und hat **keinen Bezug** zu Journal
  oder NVMe. Er wird hier **nicht** als M14-Abnahme verbucht und nicht in dieser
  Baustelle angefasst (M5-3/ConIn-Timing, eigene Baustelle). Die übrigen
  Abnahmezeilen, `cargo test --workspace`, `clippy --workspace -D warnings`,
  `fmt --check` und der UEFI-Build/Clippy sind grün.

## Abnahme-Notiz M14-3 (2026-12-27, echter QEMU-Doppelboot unter KVM)

- **Beweislauf** (`scripts/akte-qemu.sh`, zwei NVMe-Platten + QMP, echtes KVM):
  **Lauf A** — Ross erkennt das Wechselmedium (`ROSSJOURNL2`, nackter Roh-Ring),
  fragt an der Konsole, niemand antwortet ⇒ „keine Taste — Export unterbleibt",
  und das Medium ist danach **weiter lauter Nullbytes** (Host-Prüfung über alle
  16 MiB): der Export ist **kein Dienst** (S-5/V5 bestanden). **Lauf B** — ein
  echter Tastendruck `E` (QMP `sendkey`, PS/2 → ConIn) legt die ROJA-Akte ab
  LBA 0, Rücklesung bestätigt; der Host-Verifizierer
  (`rossjournal/examples/pruefakte`, **dieselbe** `akte::pruefe`-Bahn wie im
  Crate) prüft das echte Mediumbild: Akte echt, Kette heil, `seq 5` identisch
  mit dem Boot-Bericht, Signierer = der aus dem Anlagen-Saamen **geleitete**
  Anker. Ein gekippeltes Fort-Byte des letzten Satzes wird **benannt**
  verworfen („Verkettung gebrochen bei seq 5 — Fort gefälscht").
- **Zwei Wehren, beide belegt:** eine Platte **mit** Ross-Layout wird trotz
  passender Seriennummer nie zum Exportziel (`rollenkarte`-Prüfung,
  fail-closed); ohne Medium bleibt der Boot-Ende-Schritt stumm (keine neuen
  Marker, Boot bleibt Byte für Byte wie vorher). Der Anlagen-Anker ist ein
  **eigenes** Schlüsselpaar — der Verlags-Anker aus M13/Update (seit M21-2
  der `update`-Anker der eingebrannten `STARTTAFEL`)
  wird bewusst **nicht** zweckentfremdet (§17: Zweck ≠ Recht).
- **Offener Punkt — Schlüsselverwahrung (nicht als erledigt ausgebucht):** der
  Anlagen-Saame (`akte::BEWEIS_GEHEIM_ANLAGE`) ist eine **Platzhalter-Konstante
  im Quelltext** und beweist damit nur den **Mechanismus** (Export, Signatur,
  Anker-Bindung, Befehls-Wehr). Wo echte Geräte-Saamen leben, wer Anker
  ausgibt und widerruft, ist mit M14-3 **nicht** entschieden; eine Behörde muss
  vor echten Übernahmen eigene Anker setzen (`pruefakte --anker <hex>`).
  **M21 übernimmt das** (Anker-Tafel + Prüfer-Urkunden,
  [`docs/39`](39-m21-anker-tafel-und-pruefer-nachweis.md)).
- **Umfang klar gestellt:** der in der Tafel ursprünglich genannte „Cloud-Ordner"
  ist bewusst **nicht** gebaut — Ross hat keinen Netzwerk-Pfad, und ein
  Auto-Upload-Dienst wäre genau das, was S-5/V5 verbieten. Übergabe ist
  Datei-Export auf Wechselmedium.
- **Nebenbefund Harness:** QEMU sperrt seine Bilder; ein Altlauf blockierte
  einen Testboot still. Der Harness hält jetzt dagegen (Bildsperre-Wacht,
  QMP-Socket-Erwartung, benannter QEMU-Frühtod, Tasten-Wiederholung) —
  Werkzeug-Härtung, kein Kernel-Befund.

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
