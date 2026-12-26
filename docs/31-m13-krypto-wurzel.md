# 31 — M13: Echte Krypto-Wurzel (S-1: die Vertrauenskette wird real)

**Geöffnet 2026-12-26.** Dies ist die **Meilensteintafel** zum Sicherheitspunkt
**S-1** aus [`docs/23`](23-sicherheits-modell.md). S-1 ist die **Krypto-Wurzel**,
auf der die ganze Vertrauenskette steht: Signaturpflicht (V1), Verleger-Bindung
(V3), A/B-Update-Rückfallschutz, Ereignisjournal (S-3) und die
M12-Zweck-Unterschrift.

## Warum jetzt (die eine Lücke)

Bis heute ist **jede** Krypto im Repo ein **dokumentierter Platzhalter**:
FNV-1a als Digest, Signatur == Digest, ein Schlüssel `verlag-1`
(`docs/29` Fundstellen-Index, `container`-Goldproben). Die *Kette* (Trait-Grenzen,
Wer prüft was, fail-closed) ist seit M2–M8 gebaut und auditiert; ihr **Backend**
fehlt. Solange es fehlt, ist „signiert" nur „kann jemand die Bytes nicht zufällig
verwechseln" — kein Angreifer, der das Toy-Backend kennt, wird aufgehalten.

> **M13 ersetzt das Platzhalter-Backend durch echte Krypto, ohne eine Grenze zu
> verschieben.** Die Traits (`Digester`/`Signer`/`SignatureVerifier`) bleiben
> bitgenau, wie sie sind; nur ihre **Erfüllung** wird echt.

## Grundlegende Entscheidung (festgelegt)

- **Handimplementiert in `rosslib`** (no_std, `forbid(unsafe_code)`,
  **keine Fremd-Crates**) — Ross baut seinen Kern offline aus `core`/`std`
  (`rosslib/Cargo.toml`: „absichtlich KEINE dependencies"). Kein neues Crate im
  Lock, keine Paket-Installation.
- **Verfahren:** SHA-2-Familie (FIPS 180-4) + **Ed25519** (RFC 8032) zur
  **Prüfung** und Erzeugung. Ed25519 weil: 32-Byte-Schlüssel, 64-Byte-Signatur,
  deterministisch, keine Seitenkanal-armen Zufallsabhängigkeiten bei der
  Verifikation, und **gold-getestet gegen RFC-8032-Vektoren**.
- **Bindung an die Traits (hash-then-sign):** der Container signiert den
  `Digester`-Digest (`[u8; 32]` = **SHA-256** der signierten Region). Ed25519
  signiert *diese 32 Bytes als Nachricht* (Ed25519 hasht intern selbst über
  SHA-512 — nötig für `rosslib::sha512`, das M13-1 mitliefert). `key_id` wird der
  32-Byte-**Public-Key**; `sig` sind 64 Bytes. Kein Trait-Interface ändert sich.
- **Krypto-Stärke ≠ Zulassung:** M13 macht eine Signatur **unbrechbar ohne den
  Private-Key**; ob ein Schlüssel *beglaubigt* ist, entscheidet weiterhin die
  **Verleger-Allowliste** (V3). Prüfung und Beglaubigung bleiben getrennt.

## Die Arbeitspakete (Reihenfolge ist der Hebel)

| Paket | Inhalt | Abnahme | Stand |
|---|---|---|---|
| **M13-1** · **SHA-2-Familie** | `rosslib::sha` mit `sha256(data) -> [u8; 32]` und `sha512(data) -> [u8; 64]` (FIPS 180-4, reine `core`-Arithmetik, no_std). Fundament für Digest *und* Ed25519-`H` | `rosslib`-Unit-Tests: Gold gegen NIST/FIPS-Muster („", „abc", 56-/64-Byte-Fallgrenzen, Mehrblock, lange Eingabe) für **beide** Breiten | ✅ |
| **M13-2** · **Ed25519-Kern** | `rosslib::ed25519`: Feldarithmetik mod 2²⁵⁵−19 (Limbs `[u64;4]`), Twisted-Edwards-Punkte (extended), Skalarmultiplikation (Double-and-Add, auf **Korrektheit** ausgelegt — Seitenkanal-Härtung bewusst S-2 vorbehalten), `public_key`/`sign`/`verify` nach RFC 8032 | `rosslib`-Unit-Tests: **Gold gegen RFC 8032 §7.1** (Seed→PublicKey→Sig der Vektoren 1–3; Vektor 3 zusätzlich gegen OpenSSL validiert), `[L]·B = Identität`, Negativproben (ein Bit in `R`/`S`/Nachricht/fremder PubKey ⇒ `verify` false), nicht-kanonischer PubKey ⇒ fail-closed | ✅ |
| **M13-3** · **An die Traits andocken** | Erfüller `Sha256Digester`/`Ed25519Signer`/`Ed25519Verifier` in `rossmod::krypto` (dunsten nach `rosslib::sha`/`rosslib::ed25519` — bewusst in `rossmod`, weil die Erfüller *beide* Crates sehen müssen und `rosslib` `rossmod` nicht sieht) auf den `rossmod::container`-Traits; `Verlegerliste` nimmt echte **Public Keys** (rohe Bytes) als `key_id` auf (ASCII-Zwang nur noch für den Anzeigenamen) | `rossmod`/`rosspaket`-Tests: echter `pack`→`verify_signature`-Umlauf; ein Bit-Fehler im signierten Bereich ⇒ `SignatureInvalid`; Signatur + fremder Public-Key ⇒ Abweisung; unvertrauter `key_id` ⇒ `KeinVerlag`; roher 32-Byte-Key aufnehmbar, leer/>32 ⇒ abgelehnt; **bestehende Toy-Goldproben bleiben grün** (Backend austauschbar) | ✅ |
| **M13-4** · **Vertrauenskette real (Abnahme)** | Mount-Aufnahme und A/B-Update-Payload fahren **echte** Krypto; Toy nur noch Test-Fixture; Fälschung fail-closed. Ergebnis `docs/23` (S-1 ✅, V1-Backend real) | **QEMU/Host-Abnahme**: ein Paket/Update nur mit echter Signatur durch die Kette; Manipulation ⇒ abgelehnt; kein `[PANIC]`; §13-Tor M13 bestanden | ✅ |

**Reihenfolge:** M13-1 (Hashes sind Fundament) → M13-2 (Ed25519 braucht SHA-512)
→ M13-3 (Erfüller brauchen die Primitive) → M13-4 (Andocken braucht Erfüller).
Jedes Paket ist **einzeln abnehmbar**, bevor das nächste beginnt.

## Bezug zu Bestand und Toren

- Baut **nur** auf bestehenden Grenzen auf: `rossmod::container` (Traits,
  Signatur über alles), `rosspaket::verlag` (Beglaubigung), `rosspaket::angebot`
  (Zwei-Zeugnisse), `rossmod::update`/`depot` (A/B). **Keine** neue Grenze,
  **kein** Interface-Wechsel.
- Entblockt: S-3 (Journal-Hashkette), S-8 (Beweiskette), V3-Backend; macht
  M2-13-Updates und die M12-Zweck-Unterschrift real.
- M12 bleibt unberührt — dessen Prüfung nutzt nur die Trait-Grenzen, nicht die
  Krypto-Stärke; mit M13 wird „Signatur deckt den Zweck" (M12 §13-Tor, Punkt 4)
  von „Platzhalter-Trägheit" zu **kryptografischer** Trägheit.

## §13-Tor (Audit vor Abnahme von M13)

1. **Kein unsafe, keine Fremd-Crates:** `rosslib` bleibt `no_std` +
   `forbid(unsafe_code)`; der Lock bekommt **kein** neues Crate.
2. **Gold-Korrektheit:** SHA-256/512 gegen FIPS-180-4-Vektoren, Ed25519 gegen
   **RFC 8032** — jeder Testvektor bitgenau; Verifikation lehnt jede Bit-Änderung.
3. **Maulwurf-Sicherheit:** Skalarmultiplikation und Feldarithmetik ohne
   geheime Datenabhängigkeit im **Kontrollfluss** (Verifikation ist öffentlich;
   Signatur folgt RFC 8032 deterministisch, kein Zufall ⇒ keine nonce-Lecks).
4. **Interface bleibt:** die drei Traits sind **unverändert**; die Toy-Backend-
   Goldproben von M2–M12 fahren weiter grün (Backend ist austauschbar, nicht hart
   verdrahtet).
5. **Prüfung ≠ Beglaubigung:** ein kryptografisch gültiges Ed25519-Signatur-Paar
   eines **Unbekannt**-Schlüssels wird von `verlag` trotzdem abgelehnt (V3).
6. **fail-closed:** kürzere/längere Signatur als 64 Byte, abgeschnittener
   Public-Key, Nicht-Kanonizität ⇒ `verify` = false, nie Panic.

> **Abnahme (M13-4, 2026-12-26):** Punkte 1–6 bestanden. **Host:**
> `cargo test --workspace` grün (95 Suiten — u. a. `rosslib`-Gold gegen
> FIPS 180-4/RFC 8032, `rossmod::update::echter_krypto`,
> `rossmod::krypto::beglaubigter_verifizierer`, und die Toy-Goldproben
> unverändert grün); `cargo fmt` sauber, `clippy --workspace --all-targets`
> 0/0; `rosslib` bleibt `#![forbid(unsafe_code)]` + `no_std`, `Cargo.lock`
> unverändert (Punkt 1). **QEMU:** zwei Läufe hintereinander `M0 ERFOLG`
> (`Fehlschläge: 0`) — A/B-Depot und Paketkette laufen über echte
> Ed25519-Signatur gegen den Verleger-Anker, Manipulation fail-closed, kein
> `[PANIC]`; Hauptdisplay-Pixel der Medienkarte im Screenshot bewiesen.

## Leitplanken (RosS-Kurs — unverrückbar)

- **keine Fremd-Crates, kein unsafe** in `rosslib` — Handimplementierung, offline.
- **Interface-Unveränderlichkeit:** M13 tauscht ein **Backend**, nicht eine
  Grenze; alles Bestehende bleibt gültig.
- **Krypto ist nicht Zulassung:** Signatur beweist Herkunft/Unverändertheit;
  Erlaubnis bleibt bei Allowliste + Konsent (V3, §17).
- **keine Hardware** — alles Host-Tests + QEMU; M9/M10/M11 bleiben geparkt.

## Ein-Satz-Fassung

*M13 ersetzt im ganzen Repo den FNV-1a-Platzhalter durch echte, handimplementierte
Krypto in `rosslib` (SHA-256/512 + Ed25519, gold-getestet gegen FIPS 180-4 und
RFC 8032) — an denselben Trait-Grenzen, ohne eine einzige Grenze zu verschieben —
und macht damit die Vertrauenskette (V1-Signaturpflicht) erstmals real.*
