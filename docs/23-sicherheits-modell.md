# 23 — Sicherheitsmodell: die Impfung (Entscheidung, 2026-12-23)

Leitbild: **Ein Angreifer, der einen Fehler in Ross findet, soll damit
wenig können.** RosS verteidigt sich nicht durch Virenscanner gegen
bekanntes Schlechtes, sondern durch Struktur gegen beliebtes Neues:
nichts Unbeglaubigtes läuft, nichts Unnötiges lauscht, nichts schreibt
ohne Erlaubnis, und jeder Fehlweg bleibt benannt. Das ist dieselbe
Haltung wie der Rest des Ziels: erst die Naht, dann der Beweis.

Alle Mechanismen unten sind **Abwehr**. Das Modell beschreibt Angriffe
nur so weit, wie die Abwehr sie kennen muss — keine Bauanleitung, kein
Test gegen fremde Systeme, nur gegen Ross' eigene.

## Die Grundregeln (gelten jedem Paket vor)

1. **Fail-closed.** Prüfkette nicht erfüllbar ⇒ ablehnen, nie
   stillschweigend durchlassen. (Muster: `Modul-Sperrliste` — „was auf
   ihr steht, startet nicht“; `SteuerZiel::setze` mit `Widerspruch`.)
2. **Erlaubnis statt Verdacht.** Ausgeführt wird nur, was an einen
   beglaubigten Verleger bindet (Allowlist). Eine Blockliste ist nur
   die Nachrüstung für Funde (Sperren), nie die Primary-Pforte.
3. **Kleinste Rechte.** Jedes Modul, jeder Gast, jeder Mount bekommt
   nur den Fenster-Ausschnitt, den sein Vertrag nennt. Was nicht
   gezeigt wird, kann nicht angegriffen werden (Muster: EPT-Fenster,
   `Postkasten` als einzige Gast-Wirt-Naht).
4. **Daten sind nie Code.** Bilder, Töne, Pakete, HTTP-Antworten
   werden als Daten geprüft (Länge, Struktur, Hash), bevor ein
   Zeiger auf sie wandert. (Muster: Gast-Bild-Plausibilität vor
   Gast-RIP.)
5. **Jeder Fehlweg wird benannt und bleibt spürbar.** Kein
   verschluckter Exit, keine verworfene Signatur ohne Eintrag ins
   Ereignisjournal (S-3).

## Angriffsklasse → Gegenmittel → Bestand

| Klasse | Prinzip des Angriffs | Ross' Gegenmittel | Status |
|---|---|---|---|
| Viren/Würmer | ausführbarer Code verbreitet sich | V1 Signaturpflicht + V3 Allowliste: ohne Verleger-Bindung startet nichts | V1 ✅-Kette (Trait), Backend Antrag S-1; V3 ⏳ |
| Trojaner | täuscht Legitimität vor | V1/V3 — Beglaubigung ist der Schlüssel, nicht der Name; V2 `protected` verbietet Austausch von Kernstücken | V2 ✅ (§5, lifecycle), V1/S-1 ⏳ |
| Ransomware | verschlüsselt Nutzerdaten massenhaft | V4: änderungsraten-Wächter am FS (S-2), A/B-Zustand + Nonce-Boden, State-Partition + Rescue als letztes Mittel | Anteil ✅ (A/B, Rescue), S-2 ⏳ |
| Exploit (Speicher) | Überlauf/Use-after-free im Ziel | Rust `no_std`-Kern, `forbid(unsafe_code)` wo möglich, Handprüfpfade nur an Treibern; §13-Tore prüfen unsichere Pfade, Ganzzahl-/Index-Überläufe, Fehlerpfade | ✅ (Haltung), Tore ✅ je Meilenstein |
| Privilege Escalation | kleiner Fehler → ganze Maschine | V2 kleinste Rechte; V7 Hypervisor: selbst ein voll kompromittierter Gast sieht nur seine Fenster | V7 ✅-Muster seit M6-1b |
| DDoS | Überlastung von außen | V5: im V1 lauscht nichts (client-only Stapel); wer je lauscht, bekommt Rate-Limit und SYN-Cookies, bevor die Pforte öffnet | V5 ✅ (nichts lauscht), Regel für später ⏳ |
| Supply-Chain | Build/Abhängigkeit vergiftet | Zweitbau-Politik: kein Fremd-Binärblock, Werkzeuge im Repo (mkguest, mkbtrfs, mkupdate); Signaturen binden Verlage | ✅ (Haltung), S-1 verschließt sie kryptografisch |
| Update-/Rollback-Angriff | böses Update oder Downgrade auf löchrige Version | V6: A/B-Slots, Signatur vor Flash, **Nonce-Boden** gegen Rückspiel (seit NVMe-A/B bewiesen) | ✅ (Beweislauf M2) |
| Gast-Ausbruch (Hypervisor) | Gast schreibt Wirts-RAM | V7: EPT-Fenster (Postkasten, Gast-Bild) als einzige gemeinsame Seiten; Einlass-Vorprüfung `pruefe_eingang`; Exit-Gründe nie verschluckt | ✅-Entwurf, Audit im M6-Tor |

## Die sieben Impfungen (Mechanismen beim Namen)

**V1 — Signaturpflicht für ausführbaren Code.** Die Kette
Signatur → Struktur → Verlag → Sperrliste läuft in `rosspaket` und
`rossrecovery` bereits; der Krypto-Backend ist ein Trait mit
Ersatz-Implementierung. **S-1** ist der eigene Zweitbau: SHA-256 und
Ed25519-**Prüfung** (nicht Signierung) in `rosslib`, no_std, Goldtests
gegen die Testvektoren aus RFC 8032 — Vektoren sind Daten, kein
Fremdwerkzeug. Grund, warum zuerst: jede andere Impfstation hängt an
echter Krypto.

**V2 — Mindestrechte und Schutzklassen.** `core`/`system`-Module sind
`protected` (Deinstallation abgelehnt, Austausch atomar); die
Modulsperrliste liegt auf der State-Partition und wird **vor** jedem
Treiberstart gelesen. Bestand ✅.

**V3 — Allowliste als Ausführungspforte.** Treiber und Pakete starten
nur aus beglaubigten Quellen; Nutzerprogramme erben dieselbe Pforte.
Ein Fund „Startversuch aus fremder Quelle“ geht ins Journal (S-3) und
ist damit unauslöschlich gemeldet.

**V4 — Ransomware-Bremse.** Zwei Teile: (a) Bestand — A/B-Update mit
Nonce-Boden, State-Partition, Rescue-Werkzeug; (b) **S-2**, der
Änderungsraten-Wächter in der FS-Schicht: schreibt ein Akteur
innerhalb einer Zeitspanne mehr als N Dateien *neu* (Verschlüsselungs-
Muster: viele Umbennungen/Schreibvorgänge, neue Endung, kleiner
Quotient Löschung), setzt er automatisch eine Sperre auf den
Verursacher, meldet auf Konsole und Karte und läßt den Rescue-Weg
offen. Beweis: ein Ross-Skript feuert 1000 Schreibvorgänge und der
Wächter nennt es beim Namen — gegen **Ross' eigenes** Dateisystem,
nicht gegen fremde Maschinen.

**V5 — Nichts lauscht.** Der Netzstapel ist Client (ARP, HTTP-Leser);
DDoS braucht eine offene Pforte, und Ross öffnet im V1 keine. Kommt je
ein Dienst (§16), öffnet er erst nach Rate-Limit und SYN-Cookies —
Regel, keine Zukunftsmusik-Schuld.

**V6 — Update-Pforte.** Was über M6-4s HTTP-Mount eintrifft, durchläuft
**dieselbe** Aufnahme wie ein Paket vom Depot: Signatur → Struktur →
Nonce-Boden. Der Mount ändert nichts an der Pforte, nur am Weg der
Bytes. (Festlegung M6-4, §22.)

**V7 — Der Gast ist eingemauert.** Ein Gast ist per Design
unbeglaubigt: er sieht nur, was die EPT ihm zeigt — Codeblatt,
Stack, Postkasten, Gast-Bild-Fenster. Kein Gerät, kein Wirt-RAM, kein
Port, kein MSR (Bitmaps zu). Selbst ein total kompromittierter Gast
kann dem Wirt höchstens einen Brief in den Postkasten legen. Der
Rechner bleibt oben, der Desktop läuft weiter — das ist die Impfung
gegen die Ransomware *im Gast*.

**S-3 — Ereignisjournal (das Gedächtnis des Immunsystems).** Ein
append-only-Ring auf der State-Partition: Signaturen verworfen,
Startversuch fremder Quelle, Sperre gesetzt, Update verworfen, Gast-
Ausbruch-Versuch (EPT-Verletzung). Eintrag: Zeit, Quelle, Grund —
kein Löschen von innen, nur Überschreiben im Ring. Ohne Journal sind
alle anderen Impfungen stumm.

## Ehrliche Grenzen (Muster §22)

* **Kein Secure Boot / TPM** auf diesem Werkzeug — QEMU führt kein
  durchgereichtes Gerät. Die Messkette (Boot → Kernel → Module) ist
  als Design vorbereitet (V1+V3+Journal), die Hardware-Wurzel ist ein
  Antrag für M7/V2.
* **Eigene Krypto ist ein Risiko.** Gegenmittel: nur *Prüfung* im
  Kern, RFC-8032-Vektoren als Gold, Fuzzing der Parser, §13-Audit.
  Das Standard-Crypto-Crate bleibt Antrag; bis S-1 ist der Trait die
  Naht, nie eine vorgespielte Sicherheit.
* **Kein Antivirus-Scanner.** Ross erkennt kein „bekanntes Schlecht“;
  es gilt ausschließlich „nur Beglaubigtes läuft“. Das ist bewußt
  weniger, aber ehrlich durchsetzbar.

## Arbeitspakete und Taktung

| # | Paket | Fälligkeit |
|---|---|---|
| S-1 ⏳ | SHA-256 + Ed25519-**Prüfung** in `rosslib` (no_std), Gold gegen RFC-8032-Vektoren | vor M6-4 (die Mount-Aufnahme braucht echte Krypto) |
| S-2 ⏳ | Änderungsraten-Wächter in der FS-Schicht + Auto-Sperre + Report | vor M6-Tor |
| S-3 ⏳ | Ereignisjournal auf der State-Partition, erste Einspeiser: V1-Absagen, V3-Funde, V7-EPT-Verletzungen | mit S-1 zusammen sinnvoll |
| S-4 ⏳ | HTTP-Mount: Client-only-Regel festgenagelt, Receive-/Listen-Quoten | Teil von M6-4 |

Die Tafel in §13/docs-00 bleibt in der Reihenfolge M2→…→V2; die
S-Pakete sind keine neuen Meilensteine, sondern eingetaktete Arbeit
*in* den bestehenden (S-1 vor M6-4, S-2 vor dem M6-Tor, S-3 mit S-1,
S-4 in M6-4). Das Meilenstein-Gate (§13) prüft von nun an zusätzlich
gegen dieses Modell: jeder neue Pfad nennt, welche Impfungen ihn
decken — oder benennt die Lücke ehrlich.
