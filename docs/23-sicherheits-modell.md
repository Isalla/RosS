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
| Viren/Würmer | ausführbarer Code verbreitet sich | V1 Signaturpflicht + V3 Allowliste: ohne Verleger-Bindung startet nichts | V1 ✅-Kette (Trait), Backend real (S-1, M13); V3 ⏳ |
| Trojaner | täuscht Legitimität vor | V1/V3 — Beglaubigung ist der Schlüssel, nicht der Name; V2 `protected` verbietet Austausch von Kernstücken | V2 ✅ (§5, lifecycle), V1/S-1 ✅ (echtes Backend seit M13) |
| Ransomware | verschlüsselt Nutzerdaten massenhaft | V4: änderungsraten-Wächter am FS (S-2), A/B-Zustand + Nonce-Boden, State-Partition + Rescue als letztes Mittel | Anteil ✅ (A/B, Rescue), S-2 ✅ (M16-1) |
| Exploit (Speicher) | Überlauf/Use-after-free im Ziel | Rust `no_std`-Kern, `forbid(unsafe_code)` wo möglich, Handprüfpfade nur an Treibern; §13-Tore prüfen unsichere Pfade, Ganzzahl-/Index-Überläufe, Fehlerpfade | ✅ (Haltung), Tore ✅ je Meilenstein |
| Privilege Escalation | kleiner Fehler → ganze Maschine | V2 kleinste Rechte; V7 Hypervisor: selbst ein voll kompromittierter Gast sieht nur seine Fenster | V7 ✅-Muster seit M6-1b |
| DDoS | Überlastung von außen | V5: im V1 lauscht nichts (client-only Stapel); wer je lauscht, bekommt Rate-Limit und SYN-Cookies, bevor die Pforte öffnet | V5 ✅ (nichts lauscht), Regel für später ⏳ |
| Supply-Chain | Build/Abhängigkeit vergiftet | Zweitbau-Politik: kein Fremd-Binärblock, Werkzeuge im Repo (mkguest, mkbtrfs, mkupdate); Signaturen binden Verlage | ✅ (Haltung), S-1 ✅ verschließt sie kryptografisch (M13) |
| Update-/Rollback-Angriff | böses Update oder Downgrade auf löchrige Version | V6: A/B-Slots, Signatur vor Flash, **Nonce-Boden** gegen Rückspiel (seit NVMe-A/B bewiesen) | ✅ (Beweislauf M2) |
| Gast-Ausbruch (Hypervisor) | Gast schreibt Wirts-RAM | V7: EPT-Fenster (Postkasten, Gast-Bild) als einzige gemeinsame Seiten; Einlass-Vorprüfung `pruefe_eingang`; Exit-Gründe nie verschluckt | ✅-Entwurf, Audit im M6-Tor |
| KI-gesteufter Angriff | maschinelles Tempo: Schwachstellen-Suche, Diebeszug, Malware-Tausch in Sekunden | V8 Täuschungsfeld: Lockvögel und Tarpits bremsen und melden; S-2/S-6 Wächter sehen das Muster; V9 Riegel-Modus als letzte Stufe | S-6 ✅ 2026-12-29 (M16-2; Muster-Report und Anomalie-Karte mit M16-3, `docs/34`), S-7 ⏳ |

## Die Impfungen (Mechanismen beim Namen; V1–V7 seit dem Entwurf, V8/V9 nachgerüstet 2026-12-23)

**V1 — Signaturpflicht für ausführbaren Code.** Die Kette
Signatur → Struktur → Verlag → Sperrliste läuft in `rosspaket` und
`rossrecovery` bereits; der Krypto-Backend ist ein Trait. **S-1** hat
ihn mit echtem Zweitbau gefüllt (M13): SHA-256 und
Ed25519-**Prüfung** in `rosslib`, no_std, Goldtests
gegen die Testvektoren aus RFC 8032 — Vektoren sind Daten, kein
Fremdwerkzeug. Die Signierung folgt demselben Kern (`Ed25519Signer`).
Grund, warum zuerst: jede andere Impfstation hängt an
echter Krypto.

**V2 — Mindestrechte und Schutzklassen.** `core`/`system`-Module sind
`protected` (Deinstallation abgelehnt, Austausch atomar); die
Modulsperrliste liegt auf der State-Partition und wird **vor** jedem
Treiberstart gelesen. Bestand ✅.

**V3 — Allowliste als Ausführungspforte.** Treiber und Pakete starten
nur aus beglaubigten Quellen; Nutzerprogramme erben dieselbe Pforte.
Ein Fund „Startversuch aus fremder Quelle“ geht ins Journal (S-3) und
ist damit unauslöschlich gemeldet. **Seit M15 real** (`docs/33`): der
Pforten-Kern (`rosspaket::pforte::erlaube`) entscheidet in fester
Reihenfolge — Signatur → Tafel **pflichtgebunden** (Depot: nur
`update`; Modul: `modul` oder `update` — Unterordnung, sichtbar in
`Freigabe::buerge`) → Zweck, jede Absage benannt. M15-2 hat beide
Produktionspfade angebunden: Der Paketvorrat füllt sich nur noch durch
die Pforte, und der A/B-Slot schreibt ausschließlich nach `update`-
Bürgschaft; Vertrauens-Absagen speist der Kernel erstmals in
`melde_fremde_quelle` (`Art::FremdeQuelle`) — der Journal-Rohcheck in
`tafel-qemu.sh` weist den Fund auf der Scheibe nach. Der Journal-Grund
(S-3) war vorher in **M14** (`docs/32`) gelegt.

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

**V8 — Täuschungsfeld (Lockvögel) gegen maschinelles Tempo** (2026-12-23).
KI-getriebene Angriffe gehen in Sekunden durch Stellen, für die ein
Mensch Minuten braucht — und sie nehmen jeden Köder, den ein System
ihnen hinhält. Ross streut Lockvögel, die wie echte Beute aussehen:
Schlüssel-Dateien, Kennwort-Reste (`konten/`), Verzeichnis-Köder
(`Finanzen/`), erdachte Freigaben. Die Wertung ist die ganze: **kein
legitimer Nutzer fasst diese Dinge je an** — wer den Köder anfasst, ist
unlegitimiert, wer auch immer er ist (fail-closed, Grundregel 2; Daten
sind nie Code, Grundregel 4). Ein Fund setzt: Eintrag ins Journal (S-3),
Sperre der Verursacher-Sitzung (V2-Rechte), Köder bleibt liegen (die
Falle nicht verraten), Meldung auf Karte und Konsole. Dazu Tarpits:
Lockvögel antworten langsam und endlos — ein Angreifer, der ihnen
hinterherläuft, verliert Zeit, und Zeit ist Spielraum für Abwehr.
Ehrliche Grenze: „KI oder Mensch" ist nicht zuverlässig zu
unterscheiden — gemessen wird immer das *Muster* (Tempo, Breite,
Reihenfolge), nie die Natur des Angreifers; gezielte Ausspähung kann
Köder zudem durchschauen. V8 ersetzt V1–V7 nicht, es ist die
Frühwarn- und Zeitkauf-Schicht davor.

**V9 — Riegel-Modus (Notbremse mit Warnung).** Wenn Wächter (S-2) oder
Täuschungsfeld (V8) klaren Alarm geben — Verschlüsselungsmuster über
viele Dateien, mehrere geknackte Lockvögel, Massenlesen aus fremder
Quelle — dann schaltet Ross nicht einfach aus, sondern stuft hoch:
(1) **Sperren und Einfrieren**: Nutzerbereich read-only, der Angreifer
bekommt nichts mehr geschrieben, Arbeit ist jederzeit zurücknehmbar;
(2) **Isolieren**: neue Sitzungen zu, nur die lokale Konsole bleibt;
(3) **Riegeln**: Warnung auf dem Desktop mit Grund und Countdown
(Minuten), dann Herunterfahren. Der Countdown und das Einfrieren zuerst
sind Absicht: Wer sofort abschaltet, dessen Angreifer kann das
Abschalten selbst auslösen (Abwehr-DoS — der Angreifer will Stillstand,
man machte ihn ihm selbst). Die lokale Konsole gewinnt immer gegen den
Weg von außen: wer leibhaftig vor der Maschine steht, hebt den Countdown
auf — physische Anwesenheit schlägt Netzwerk-Anwesenheit.

**S-3 — Ereignisjournal (das Gedächtnis des Immunsystems).** Ein
append-only-Ring auf der State-Partition: Signaturen verworfen,
Startversuch fremder Quelle, Sperre gesetzt, Update verworfen, Gast-
Ausbruch-Versuch (EPT-Verletzung). Eintrag: Zeit, Quelle, Grund —
kein Löschen von innen, nur Überschreiben im Ring. Ohne Journal sind
alle anderen Impfungen stumm.

## Ortung und Gegenangriff — die Grenzlinie

Angegriffene wollen wissen, *wer* es war, und den Angreifer stören.
Ross bleibt in der eigenen Mauer:

* **Erlaubt (passiv):** jede Spur bleibt im Journal (Quelle, Weg, Zeit,
  Fingerabdruck).
* **Erlaubt (aktiv im eigenen Haus):** Tarpits und Lockvögel — der
  Angreifer verliert Zeit *auf Ross' eigenem System*, mehr nicht.
* **Erlaubt (nach außen):** Vorfall an CERT/Missbrauchs-Kontakt und
  Staatsanwaltschaft übergeben; dafür ist S-5 da.
* **Tabu (nicht gebaut, nicht beantragt):** Angriffe auf fremde Systeme
  — „Zurückschlagen", Angreifer-Infrastruktur übernehmen, Flut gegen
  den Absender. Das ist Gegenangriff, in den meisten Rechtsordnungen
  selbst strafbar, und technisch eine neue Angriffsfläche: ein Werkzeug,
  das den Angreifer trifft, kann auch gegen einen selbst gekehrt werden.
* **Realismus:** Ortung ist Wahrscheinlichkeit, nicht Beweis — NAT,
  Proxyketten und gekaperte Maschinen verwischen jede Spur. Man
  zeichnet auf, was man sieht, und baut keinen Gerichtssaal daraus.

## Notfallweg unter Beschuss (die SSH-Frage)

Ein Betreiber will eine Tür, die auch bei Volumen-Angriff offen bleibt.
Reihenfolge für Ross:

1. **Die letzte Tür wohnt nie im Netz: die lokale Konsole.** Ross'
   Desktop und Konsole laufen ohne Beteiligung des Netzstapels — unter
   Flut behält, wer leibhaftig vor der Maschine sitzt, die volle
   Kontrolle (Gastbetrieb: Proxmox-Konsole; Hardware: Bildschirm +
   Tastatur).
2. **Wo keine Pforte lauscht, ist keine anzugreifen** (V5). SSH selbst
   ist Antrag; käme er, gilt in dieser Reihenfolge: Verwaltung über
   **eigenen Pfad** (Management-Netz/VLAN), **Allowliste** für die
   Verwaltungs-Pforte, **Vorzug** des Verwaltungs-Verkehrs gegen
   Massenverkehr, **Rate-Limit** ehe die Pforte überhaupt öffnet
   (dieselbe Regel wie S-4).
3. **Fernhilfe im Notfall ohne eigene Lausch-Pforte:** Ross meldet sich
   *ausgehend* bei einer verabredeten Stelle (Hinauswählen wie eine
   Notklappe). Antrag für V2; bekommt dieselbe Impfung (Signaturen,
   Journal, Zeitfenster).

## Was Krypto noch bringt (Stufen nach S-1)

S-1 (SHA-256 + Ed25519-**Prüfung**) ist die Wurzel — ohne sie bleibt
jede Signatur eine Hülle. Danach, in dieser Reihenfolge (V2-Anträge,
nicht M6): (1) **Verschlüsselung der Nutzerdaten** (Partitionsebene,
Schlüssel aus Nutzer-Passwort, optional TPM-Versiegelung) — sie schützt,
was einem Angreifer sonst leibhaftig in die Hände fällt; (2) **verschlüsselter
Transport** für Updates und Vorfall-Meldung (eigener Mini-Stapel,
Prüfung zuerst — gleiche Ehrlichkeit wie bei S-1); (3) **Messkette**
Boot → Kernel → Module mit TPM, sobald die Hardware-Wurzel da ist
(unten, Proxmox-Pfad).

## Vorfall-Meldung durch den Nutzer (S-5) — bewusst, nie automatisch

Das Journal kennt Funde, aber es kennt nur, was Ross selbst sieht. Ein
Mensch sieht mehr: das seltsame Programm, den Anhang, die Meldung eines
Bekannten. Deshalb bekommt der Nutzer eine **Melde-Pforte**: er wählt
bewusst „Vorfall melden“, Ross packt die relevanten Journal-Einträge in
einen Bericht, **verschleiert Personendaten und Pfade**, zeigt jeden
einzelnen Inhalt zum Ansehen — und sendet erst nach ausdrücklichem
Zusatz-Klick. **Kein automatischer Upload, nie.** Die Gegenleistung:
wer meldet, dem antwortet die Verlagsseite mit dem Vermerk „genommen“ —
und der Fall fließt in Sperren und Köder ein (Sperren-Liste, neue
Lockvögel). So dreht S-5 das Immunsystem um: die Nutzer werden zu
Meldern, und das System lernt ohne jede Ferndiagnose.

## Beweiskette: der Angriff wird zur Akte (S-8)

Während ein Angriff läuft — V8-Falle schnappt, S-2-Wächter meldet, V9
riegelt — zeichnet Ross den **Angreifer auf**, innerhalb der erlaubten
Grenzen und auf dem eigenen System:

* **Was steht drin:** zu jedem Kontakt mit Lockvögeln und jedem
  Anriss geschlossener Pforten: Quelladresse und Port, Zeit (mit
  Zeitspiegel), Protokoll-Fingerabdruck (z. B. SSH-/TLS-Merkenwörter,
  Handschlag-Eigenheiten), Muster der Versuche (was, in welcher Folge,
  in welchem Tempo). Kein Inhalt, keine Nutzdaten — **Verbindungs-daten
  statt Inhalte**: Fernmelde- und Postgeheimnis sind harte Rechts-grenze
  (deutscher Rechtsraum; was im Einzelnen stehen darf, ist vor
  Aktivierung je Rechtsgebiet zu prüfen, Grundhaltung: lieber weniger,
  dafür einwandfrei).
* **Unveränderlich:** jeder Eintrag bekommt den Hash des vorherigen
  (Hash-Kette). Wer nachträglich ein Wort ändert oder löscht, bricht die
  Kette — Manipulation ist damit **beweisbar**, nicht nur vermutet. Die
  Akte wohnt auf der State-Partition, überlebt jeden Neustart, und ein
  noch so erfolgreicher Angreifer kann sie nicht lautlos tilgen.
* **Übergabe:** aus der Melde-Pforte (S-5) wird die Behörden-Stufe:
  ein **read-only Archiv** (Beweiskette, Prüfbericht der Kette,
  maschinenlesbares Zeitprotokoll), vom Nutzer bewusst erzeugt und auf
  USB oder als Upload übergeben. Ross **bereitet vor — der Mensch
  entscheidet**, was hinausgeht. Nie automatisch, nie im Hintergrund.
* **Abschreckung, ehrlich:** Der Angreifer merkt von der Spur nichts,
  während er geht. Dass ein Angriff auf Ross damit rechnet, aktenkundig
  zu werden, ist Teil der Abwehr — aber nie der einzige Teil: Ortung
  bleibt Wahrscheinlichkeit (Grenzlinie oben); die Beweiskette macht
  daraus eine **brauchbare, gerichtsfeste Akte**, keine Gewissheit.

## Vorfalls-Analyse: Wo war der Angreifer, wie groß der Schaden? (S-9)

Für ein Unternehmen gehören zum Vorfall zwei Akten: die **Spur** des
Angreifers (S-8) und der **Zustand, den er hinterlassen hat**. Ross ist
für die zweite Akte strukturell bestens gestellt:

* **Wo war er — die Zeitlinie.** Aus Journal und Beweiskette baut Ross
  eine Zeitleiste: welche Identität wann von wo sich anmeldete, welche
  Dateien sie anfasste, welches Modul sie startete, welcher Gast
  welches Fenster betrat. Jeder Kleckers ist über die Hash-Kette mit
  der Beweiskette verknüpft — die Zeitlinie ist Beweis, nicht Deutung.
* **Was änderte sich — die Schadensinventur.** Das read-only-Systembild
  (System-Partition) ist per Bau **unangreifbar** — Schaden kann nur in
  der Nutzerdomen entstehen. Dort geben Btrfs-Snapshots das saubere
  Vorher/Nachher: Ross vergleicht den heutigen Stand mit dem letzten
  **vor dem ersten Alarm** beglaubigten Snapshot und meldet Datei für
  Datei: geändert (Hash-Differenz), neu, gelöscht, Rechte gewechselt.
  Das ist die Schadensinventur: bezifferbar, aufzählbar, nachprüfbar —
  exakt das, was ein Unternehmen braucht, um zu wissen, wie groß der
  Schaden ist.
* **Was las er — die ehrliche Lücke.** Lesen allein hinterlässt im
  Dateisystem keine Spur. Ross messbar: Köder-Berührungen (V8),
  Streifzugsmuster (der S-2-Wächter notiert Verzeichnis-Läufe),
  Sitzungs-Takten. Eine **Totalprotokollierung** aller Zugriffe wäre
  möglich, ist aber nicht gebaut: sie erzeugt Schreiblast, eigene
  Datenschutz-Fragen und eine neue Angriffsfläche (die Lese-Akte selbst
  wird zum Ziel). Vollständige Lese-Überwachung wäre eine ausdrückliche
  Unternehmens-Entscheidung mit eigener Prüfung — nicht stillschweigend.
* **Vorfalls-Karte.** Eine Ansicht im Desktop: links die Zeitlinie,
  rechts die Schadensinventur, beides exportierbar ins S-8-Archiv —
  Sicherheitsbeauftragter, Geschäftsführung und Ermittler sehen
  **dasselbe Blatt**.

## Ehrliche Grenzen (Muster §22)

* **Secure Boot / TPM auf dem Entwicklungswerkzeug noch nicht** —
  QEMU führt kein echtes Gerät durch. Aber: **Proxmox unterstützt
  virtuelle TPM 2.0 und Secure Boot (OVMF) für KVM** (Autorenhinweis
  2026-12-23) — die Messkette Boot → Kernel → Module und die
  Schlüssel-Versiegelung sind dort prüfbar, sobald Ross produktiv
  läuft. Die Hardware-Wurzel bleibt Antrag (M7/V2), ist aber nicht
  mehr gerätelos.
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
| S-1 ✅ | SHA-256 + Ed25519-**Prüfung** in `rosslib` (no_std), Gold gegen RFC-8032-Vektoren | **erfüllt durch M13** (`docs/31`): `rosslib::sha`/`rosslib::ed25519` handimplementiert, Gold FIPS 180-4/RFC 8032, Erfüller in `rossmod::krypto`; QEMU-Abnahme M13-4 (`M0 ERFOLG`, Manipulation fail-closed) |
| S-2 ✅ | Änderungsraten-Wächter in Ross' eigener Dateiablage (Mappe) + Auto-Sperre + Report | **erfüllt durch M16-1** (`docs/34`): Wächter in `rossmappe`, Sturm-Beweis auf Host (1000 Schreibvorgänge) und unter QEMU (`scripts/sturm-qemu.sh`: Sperre überlebt den Neustart, Beute bleibt lesbar) |
| S-3 ⏳ | Ereignisjournal auf der State-Partition, erste Einspeiser: V1-Absagen, V3-Funde, V7-EPT-Verletzungen | **geöffnet als M14** (`docs/32`, aktive Baustelle) |
| S-4 ⏳ | HTTP-Mount: Client-only-Regel festgenagelt, Receive-/Listen-Quoten | Teil von M6-4 (Quoten ✅; Regel-Festnageln offen) |
| S-5 ⏳ | Vorfall-Meldung durch den Nutzer: bewusst gewählt, verschleiert, **kein Auto-Upload** | Antrag V2; Grenze in M14 verankert (kein Auto-Upload) |
| S-6 ✅ 2026-12-29 | Köderfeld: Lockvögel (Satz-Kennzeichnung `FLAG_KOEDER`) in Ross' eigener Dateiablage, Tarpits als Verzögerung, Einspeiser ins Journal als `Art::KoederTreffer` (V8) | **gebaut als M16-2** (`docs/34`; QEMU-Beweis `scripts/koeder-qemu.sh`); Karten-Anbindung mit **M16-3** geliefert: `rossjournal::muster` + Anomalie-Karte, QEMU-Beweis `scripts/muster-qemu.sh` |
| S-7 ⏳ | Riegel-Modus: einfrieren → isolieren → Riegel-Countdown mit Warnung (V9) | Antrag M7 |
| S-8 ⏳ | Beweiskette: hashverkettete Angriffs-Akte auf der State-Partition + Behörden-Übergabe | **geöffnet als M14-3** (`docs/32`) |
| S-9 ⏳ | Vorfalls-Analyse: Zeitlinie + Schadensinventur (Snapshot-Differenz) + Vorfalls-Karte | mit S-8, Antrag V2; liest M14-Journal |
| S-10 ⏳ | Anker-Tafel (zweckgebunden, Quorum N von M, Widerruf) + Prüfer-Urkunden im Paket + TOFU-Betreiberanker | **getaktet als M21** (`docs/39`, vor M15 vorgezogen) |

Die Tafel in §13/docs-00 bleibt in der Reihenfolge M2→…→V2.
**Fortschreibung 2026-12-26 (nach M13):** Die S-Pakete, die an echter Krypto
oder am Journal hingen, sind nun als **eigene Meilensteine getaktet** — S-3/S-8
als **M14** (Journal + Beweiskette, aktive Baustelle), V3 als **M15**
(Ausführungspforte, `docs/33`), S-2/S-6 als **M16** (Ransomware-Abwehr,
`docs/34`); die QEMU-abnehmbare Hälfte der V2-Hardware-Spur (M10/M11) als
**M17–M19** (`docs/35`–`docs/37`). S-5/S-7/S-9 bleiben Anträge.
**Fortschreibung 2026-12-27 (nach M14):** Die Vertrauensverwaltung selbst —
einziger Verlegerschlüssel → Anker-Tafel mit Quorum und Prüfer-Urkunden — ist
als **S-10/M21** getaktet (`docs/39`) und wird **vor M15** vorgezogen, weil
dessen Allowliste diese Tafel sein muss. Das
Meilenstein-Gate (§13) prüft von nun an zusätzlich gegen dieses Modell: jeder
neue Pfad nennt, welche Impfungen ihn decken — oder benennt die Lücke ehrlich.

## Prüfung Meilensteinarbeit (M6)

### Prüfung M6-2b (2026-12-24) — Poll-Einheitenbug, Hotkey-Fund

- **Einheitenbug behoben:** `POLL` ging von 100-ns-Schritten aus, `stall`
  nimmt Mikrosekunden — drei Warteloops liefen ~10× zu lang. `POLL`
  auf 10 000 gestellt; Beweislauf erneut bestanden. (Reine
  Qualitätsprüfung, kein Angriffspfad: zu langes Warten ist kein Fehler,
  der Sicherheit kostet.)
- **Fund, benannt:** `ReadKeyStroke` liefert Modifikatoren nicht —
  Sonde-Lauf benennt die Zustelltabelle; Hotkey auf F12 festgelegt.
- Tor-Einlass und Blattgrenzen bleiben unverändert geprüft.

### Prüfung M6-3 (2026-12-24) — der Gast spricht zum Gerät

Der Gast erhält einen **neuen Pfad nach draußen**: Port-Ein- und
-aus-Ausstiege (PIO). Abwehr, ehrlich nach §13-Muster:

- **Port-Tor per IO-Bitmap:** der Gast darf nur `0xCF8`/`0xCFC`–`0xCFF`
  und `0x6000`–`0x623F` berühren; jede andere Portzahl ist ein
  Anhalt mit Portzahl im Laufbericht, kein Durchreichen an echte
  Hardware. Ross fängt die PCI-Zugriffe selbst ab — es gibt keinen
  Weg zu einem echten PCI-Gerät aus dem Gast.
- **Fremdes PCI-Ziel liest `0xFF`:** Slot 11 ist das einzige Gerät,
  das antwortet; der Gast kann weder Nachbargeräte sehen noch schreiben.
- **Geräte-Modell no_std, `forbid(unsafe)`:** alle Gastspeicher-Zugriffe
  laufen über das `Speicher`-Merkmal mit Bereichsprüfung; Beschreibungs-
  Ketten haben eine Obergrenze (16 Sprünge), fremde Nummern lassen den
  Brief höflich untergehen, unlesbare Ringe antworten `BAD_MSG`.
  nichts versinkt still.
- **Größen-Merge am Leseweg:** 1/2/4-Byte-Eingaben lassen die höheren
  Bits von RAX stehen (Norm-treu, wie Linux `handle_io`).
- **String-/REP-Zugriffe:** Anhalt, kein Nachbau — der selbstgeschriebene
  Gast benutzt keine, und ein Angreifer-Gast bekommt keinen
  unendlichen Pufferweg.
- **Gast-RAX im Trampolin:** der Handler läuft in VMX-Root bei
  ausgangenen Interrupten — keine Konsolenausgabe im Ausstieg, nur
  Laufprotokoll-Sammeln; RAX wird in einer Arbeitszelle gesichert.
- **Orakel-Deckung:** der Analysierer kennt jetzt `in`/`out`; das
  Goldurteil verlangt die Zähler (8 Eingaben, 26 Ausgaben, 24
  Daten-Wörter, 6 unbekannte Lese) — ein Blob, der stumm am Gerät
  vorbeiläuft, fällt durch.
- **Offene Lücke, benannt:** das Ton-Gerät sammelt PCM ohne Limit pro
  Brief über die Ringgröße hinaus — ein bösartiger Gast kann den
  Wirtsspeicher mit Tonschlangen füllen. M6-3 hat einen einzigen
  ehrlichen Brief; die Begrenzung auf eine feste Sammelkappe gehört
  nachgeholt, bevor mehrere Gast-Töne vorgesehen sind (Verfeinerung,
  kein Blocker für den Beweislauf). → **in M6-5 geschlossen** (F2).

### Prüfung M6-3b (2026-12-24) — Umstieg von E/A auf MMIO

- **Fund, behoben (Käfig-Lücke):** der Tonweg hing zuerst am
  PIO-Ausstieg (Grund 30), dessen Fang die Sekundär-Steuerung
  `TRIEB_IO_BITMAPS` (Bit 24) verlangt. Die erste Fassung forderte alle
  drei Steuerbits als Paket und fiel pauschal zurück, als KVM ablehnte —
  seither war der Fang tot, und **wo die Bitmap verweigert wird, ist der
  E/A-Käfig durchlässig**: Gerätezugriffe reichten bis an echte Ports.
  Die Nachstellung (bitgenaues Nachgeben: jede Runde entfernt nur die
  verweigerten Bits) zeigte, dass Bit 24 auf dieser Plattform erlaubt
  und Pflicht ist; der frühere Befund „KVM verbietet die Bitmap" war
  eine Verwechslung von Pflicht- und Erlaubnisseite der VMX-MSRs.
  Trotz alledem bleibt der Gast-Gerätezugriff auf **MMIO (Grund 48)**
  umgestellt: eine Fenster-Verletzung kann nur über Ross' eigene EPT
  laufen — kein Käfigtor hängt an einer Plattform-Gnade. Der Grund-30-
  Zweig bleibt als Anhalt ohne Portsprechstunde stehen (Fremdgast-
  Ausreißer fangen).
- **Fund, benannt (Keine Sicherheit, Qualität):** der Live-Nachpump der
  HDA-Ringseite schreibt die nächste Periode, während QEMU-TCG den
  Lesetakt nur in Sprüngen fortschreibt — an Periodengrenzen entstehen
  Risse im Strom (Hörklicks, im wav-Beweis als ~10-ms-Abstand messbar).
  Auf echter Hardware mit fortschreitender LPIB-Uhr tritt das nicht auf;
  der Verzehrsnachweis (LPIB/Position) ist davon unberührt. Die
  Tonsonde misst deshalb auf den stoerfreien Stuecken.
- **Fund, behoben (Bildwerkzeug, kein Sicherheitspfad):** `mkbtrfs.py`
  baute Baumwurzeln als *ein* Blatt; der 32-KiB-Gast-Blob ließ den
  Block über die Knotengroesse wachsen und verschob das Bild still —
  der Kernel-Leser konnte nur „unlesbar" melden. Jetzt: Blob als
  csum-geprueftes REG-Extent, und das Bauwerkzeug bricht bei
  Blattueberlauf mit Namen ab statt still zu werden. Ein Bild, das
  Leser-Grenzen ueberschreitet, faellt damit frueh und laut.

### Prüfung M6-4 (2026-12-24) — Ross klagt draussen (Cloud-Ordnermount)

Abgenommen: der TCP-Kläger (`rossnet::verbindung`), der
HTTP-Antwort-Leser (`rossnet::http`), der Wolke-Härter
(`rossshell::wolke`) und die Kernel-Andockung (`netz::cloud_*`).
- **Gesehen, gut (Sperre gegen Blind-Ansprachen):** jede Kläger-Rauschung
  und jede Annahme hängt an der festen Gegenmarke (Quell-/Ziel-IP und
  -Port); Segmente fremder Absender verschluckt er still, ein SYN/ACK
  mit falscher Bestätigung ändert nichts. Ein Fremder am Weg kann die
  Verbindung nicht füllen, ohne sie zu kennen.
- **Benannte Grenze (bekannte Beschränkung, wie seit M4-8):** die
  Kläger-Anfangsfolge (`WOLKE_ISN`) und der Kundenport sind
  Boot-Konstanten. Auf der Beweis-Maschine (SLIRP, nur der Wirt
  spricht Ross an) kann niemand eine Sitzung raten; auf echter
  Hardware wäre eine feste ISN ein Türöffner für Angreifer, die die
  Konstanten kennen. Verfeinerung: ISN aus der Uhr (TSC), wie der
  Kernel sie für die Wanduhr schon kalibriert. Kein Blocker, weil
  kein echter Draht am Boot hängt.
- **Benannte Grenze (bewusster Minimalismus):** kein
  Retransmissions-Takt, kein TIME_WAIT. Verlorene Rahmen löst der
  Zeitbudget-Wächter (20 s je Abholung); die nächste Abholung nimmt
  einen frischen Kundenport. Das steht im Modul und in docs/22 —
  Ehrlichkeit vor Vollständigkeit.
- **Ressourcen, alle hart gekappt:** Kläger-Eingang 16 KiB; der
  Antwort-Strom im Kernel wächst nur bis Kopf-Kappe (8 KiB) plus
  deklarierter Leib (≤ 1 MiB) — Widerspruch oder Übertreten nennt der
  Leser seinen Grund; Wolke-Liste ≤ 64 KiB / 64 Einträge / Name ≤ 64 B
  / Größe ≤ 4 MiB; die Framebuffer-Rücklese ist bildgroß (Decoder-
  Kappen: Kante ≤ 2048, Pixel ≤ 1 Mi).
- **Anfrage-Spaltung verweigert der Härter:** der Pfad der GET-Zeile
  kommt aus der Wolke-Liste, und die lässt nur druckbares ASCII ohne
  `/` und ohne führenden Punkt zu — CR und LF erreichen die
  Request-Zeile nie. `anfrage` selbst baut den Text wie gegeben; die
  Härtung liegt an der Vertrauensgrenze (dem Listenleser), und der
  Wirts-Server (`cloudserver.py`) hält dieselben Regeln ein.
- **Zahlenwege geprüft:** Folgezähler durchweg `wrapping_add`;
  Annahmen `min(laenge, freiraum)`; `nimm` kopiert nur, was im
  Puffer steht; die Decoder-Zeile weist Breite/Höhe 0 ab, damit die
  Karten-Stichprobe (`bw - 1`) nie unterläuft.
- **Offene, benannte Lücke (Erbe, kein Rückfall):** wie in M6-3
  notiert sammelt der Ton-Pfad PCM ohne Sammelkappe; die
  Cloud-Pfade haben ihre Kappen. Die Ton-Verfeinerung bleibt
  ausstehend. → **in M6-5 geschlossen** (F2).

### Prüfung M6-5 (2026-12-24) — Tor M6: Audit des ganzen M6-Zuwachses

Umfang: das Ton-Gerät, `vmcs`/`gasttafel`, die Kernel-M6-Pfade
(`ept.rs`, `post.rs`, `gast_versuch`, `ton_ernte`, Trampolin) und die
Bau-Skripte (`mkguest.py`, `mkbtrfs.py`, `cloudserver.py`). Leitfrage
wie im Drohmodell: **der Gast ist der Angreifer** — jede gastgesetzte
Länge, Adresse und jeder Index braucht Kappe oder nachprüfende
Arithmetik. Die Funde tragen hier die Nummern F1–F9 (nicht die der
Impfungen V1–V9). Der Notify-Pfad läuft in VMX-Root aus der Root
heraus — was dort looppt oder panics, **blockiert den Wirt**, nicht
nur den Gast; darum sind F1/F2/F4/F5 kritisch bzw. ernst.

- **F1, behoben (kritisch):** `verarbeite` folgte blind dem
  gastgesetzten `avail.idx` — `while einlass != avail_idx` ohne
  Iterationskappe. Ein Gast, der `avail.idx` auf 0xFFFF stellt, trieb
  den Wirt 65 535 Runden je Notify. Jetzt: harte Kappe — eine Runde
  pro Platz, den der Ring hat (`groesse` ≤ `SCHLANGEN_KAPPE`); die
  nächste Notify nimmt die folgenden Abgaben ab. Goldprobe:
  `avail_zaehler_auf_max_laeuft_an_der_ringkappe`.
- **F2, behoben (kritisch):** `ton_sammle` scannte bis zur
  gastangesagten Länge (u32, bis 4 GiB) — die `TON_KAPPE` begrenzte
  nur das **Kopieren**, nicht das **Scannen**; jeder Block kostete
  einen Gastspeicher-Lesezugriff durchs VM. Jetzt: der Scan endet am
  Pufferbudget (Restkappe + Kopf), ein voller Puffer nimmt nichts mehr
  auf. Damit ist auch die seit M6-3 als „offen, benannt" mitgeführte
  Sammelkappen-Lücke **geschlossen**. Goldprobe:
  `riesige_descriptorlaenge_brennt_nicht`.
- **F4, behoben (Grenze → Pflicht):** das Gerät zusagte „Schlangen-
  größe ≤ 8" (Kommentar), erzwungen wurde nirgends nichts — ein Gast
  schrieb 60 000 und machte die Kettenkappe (`idx < groesse`) zum
  Schmuck. Jetzt: `SCHLANGEN_KAPPE = 8` wird beim `queue_size`-Schreiben
  durchgesetzt, größere Angaben behalten die alte Größe. Goldprobe:
  `riesige_schlangengroesse_wird_abgewiesen`.
- **F5, behoben (ernst):** rohe `+`/`*` an gastgesetzten Basen
  (`treiber + 2`, `desc + idx·16`, `geraet + 4 + …`, `adr + hier`) —
  in Ross wirft das im **Debug- wie im Release-Bau** ein Panic in der
  VMX-Root (Release prüft Ganzzahl-Operationen seit dem M4-Gate,
  `overflow-checks = true`): der Wirt hält mitten im Gast an, statt
  falsch zu rechnen. Jetzt: `checked_add`/`checked_mul` an allen diesen
  Stellen; Umbruch bedeutet ruhigen Abbruch, nie Fehlzugriff.
  Zähler (`ctrl_anzahl`, `tx_anzahl`) `saturating_add` statt `+=`.
  Goldprobe: `zeiger_am_u64_rahmen_ohne_uberlauf`.
- **F3, benannt (theoretisch, kein Pflichtfix):** die Descriptor-Kette
  folgt dem gastgesetzten `next`-Zeiger; Zyklen sind durch die doppelte
  Kappe (`schritte ≤ 64`, `idx < groesse`) gefangen und kosten nur
  Wiederhol-Lesungen, keine Schreibungen über die Kappen hinaus.
- **F6, benannt (theoretisch, Protokoll-Ebene):** der Gast kann
  `avail.idx` zurückdrehen; der Einlass-Stand des Geräts und die
  Gast-Ansicht laufen dann auseinander. Betroffen ist ausschließlich der eigene Ring des
  Gastes — der Wirt bleibt durch F1-Kappe und Fensterbegrenzung
  beherrschbar.
- **F7, gehärtet (vmcs, theoretisch):** `Plan::schreibe` verwarf bei
  Überlauf (`PLAN_MAX`) still Felder — die Vorprüfung meldete danach
  nur das Fehlen einzelner Pflichtfelder, nicht den Grund. Jetzt setzt
  die Verwerfung einen Merker und die Vorprüfung nennt `PlanZuGross`.
- **F8, gehärtet (vmcs, theoretisch):** `io_bitmapa + 4096` (zweite
  Bitmap-Seite) konnte am Rahmen des Adressraums umbrechen — jetzt
  `checked_add` mit Eigenmeldung `BitmapRahmen`.
- **F9, geprüft gut (gasttafel):** die Randarithmetik von
  `baue`/`stufe_fuer` ist rahmen- und seitenfest (Indexgrenzen gegen
  `rahmen_anzahl`/`pdpt_seiten` nachgerechnet, Rücklesepfad guarded);
  kein Fund.
- **Kernel-Seite, geprüft gut:** `ept.rs` (Grenzchecks vor Indizes,
  `ZuViel`-Deckel), `post.rs` (Kapseln mit `get`/`get_mut`),
  `gast_versuch` (Blob-Plausibilität, Seitenanzahl-Checks vor
  `copy_nonoverlapping`, feste Stichprobenindizes), `datei_lesen`
  mit 16-MiB-Kappe; die Skripte sind reine Dateischreiber ohne
 Traversal- oder Exec-Pfad.
- **Benannt, hingenommen (Qualität, kein Sicherheitspfad):** die
  `ROSS_TON`-Ernte schreibt über `LETZTER_TON.write(...)` ohne das alte
  `Vec` zu droppen — ein Leak je Wiederholung; tritt einmal pro Boot
  auf.
  Würde ein Nachholen mehrerer Töne kommen, gehört dort ein `replace`
  hin.

Tor-Stand nachher: 558 Tests grün (4 neue Audit-Goldproben), `cargo
fmt`/Clippy rein im Workspace und auf der EFI-Seite, EFI-Bau erfolgreich.

### Prüfung M7-klang (2026-12-24) — i16-Überlauf im Dienst-Eigenton

- **Fund, behoben (ernst, Beweislauf M7-4):** `klang::Ton::abtast`
  rechnete `(dreieck - 16) * lautstaerke` in **i16** — bei Dreieck
  bis 15 und Lautstärke 9000 bricht das in `overflow-checks = true`
  (Release wie Debug) und **panic die Boot-Konsole** mitten im
  Audio-Dienst-Nachweis. Der Weg war bis zum ersten echten VM-Boot in
  M7-4 nie beschritten worden: EFI-Bau und Clippy allein fanden ihn
  nicht, die Zahl kam erst aus der Wand. Jetzt rechnet die Multiplikation
  in i32 mit `clamp(-32767, 32767)` vor dem Rückwurf in i16.
- **Lehre für die Tor-Regel (§13):** Kernel-Module, die erst im
  Beweislauf laufen (nachweis-getriebene Pfade), brauchen den
  QEMU-Beweis **vor** dem Abhaken — Build und Clippy beweisen nur
  Typen, nicht Werte. Die Zwillinge im Host-geprüften Terrain
  (`rossspiele::raider::Klang::abtast`, `grund_abtast`) rechneten
  bereits in i32 und bestätigten das Muster; der Host-Test
  `grundton_traegt_ohne_ereignis` deckt die Raider-Seite ab.

- **Fund, behoben (ernst, Beweislauf M7-4):** `durch_mischer` trug eine
  Iterationskappe von 2000 Runden als **Ausstieg** — unter QEMU kostet
  eine Pumprunde ~75 µs, das schnitt jeden Tonstrom nach ~150 ms ab
  (Bericht: 15 Rahmen, Underruns 0, Strom aber abgebrochen). Kappe ist
  jetzt reines Sicherheitsnetz (300 000) gegen eine taube Wanduhr;
  beendet wird der Lauf nur noch durch Verzehr-Budget, Wanduhr oder
  Pumpfehler — und jeder Grund wird benannt statt verschluckt.
  Dasselbe Muster wie M6 (dort 3 Mio. Runden); die Lehre: **eine Zähl-
  kappe darf nie der reguläre Ausweg sein**, wenn eine Wanduhr läuft.
- **Fund, Messmethode (Beweislauf M7-4):** QEMU's `wav`-Backend
  rendert den 48-kHz-Strom auf 44,1 kHz **ohne Phasentreue** — lange
  Goertzel-Fenster über die Aufnahme verlieren die Kohärenz und
  zeigen geisterhafte Spitzen (400/476 Hz statt 440/478,9). Die Sonde
  misst deshalb mit gleitenden 512er-Fenstern (11,6 ms — kürzer als
  jede Phase-Riss-Lücke) und zählt Fensteranteil ≥ 0,5 über ≥ 2,5 s;
  die Dienst-/Gast-Eigtöne (440 Hz real) streuen dabei nur ~0,1 s auf
  478,9 Hz, die Zuschreibung ans Spiel bleibt scharf. Lehre für alle
  künftigen Sonden: **an einer fremden Render-Pipeline misst man
  kurz und zählt Fenster, statt lang zu kohärieren.**

- **Fund, behoben (Mittlerer, Beweislauf M7-4):** der Mischer zählte
  Underruns **pro Sample**, sobald ein Stream leer war — ein endlicher
  Klang (Dienst-Eigenton, Gast-Klang), der fertig gespielt ist, gilt dem
  Mischer aber als „zu langsamer Client" und härtete den Laufbericht mit
  58 112 Underruns aus reiner Nachlauf-Stille. Ein Zähler, der am
  selben Ende für „fehlerhaft" und „fertig" läuft, ist kein Maß mehr:
  die Beobachtung taugt nicht mehr als Grenzlinie (und ein künftiger
  QoS-/Scheduling-Pfad würde darauf bauen). Der Mischer hat jetzt ein
  Strom-Ende-Protokoll (`close`): der Client erklärt sein Ende, die
  letzten Samples laufen aus, danach zählt Stille nicht mehr, und
  Nachschub nach `close` wird mit `Closed` abgewiesen (kein Weg, ein
  geschlossenes Konto wieder zu füllen). Beide Seiten sind host-getestet.
  Derselbe Zähler traf auch das Spiel-Ende: als der Raider starb, meldete
  der Takt keinen Ton mehr, der Mischer pullte aber weiter — eine ganze
  Periode (512 Samples) Abschiedsstille zählte als Underrun. Der Launcher
  erklärt jetzt vor dem Abtritt Strom-Ende; Beweislauf M7-4 meldet durchweg
  `Underruns 0`. Lehre: **ein Endlichkeits- und ein Pacing-Fehler dürfen
  nie denselben Zähler speisen** — sonst verliert die Underrun-Grenzlinie
  ihre Bedeutung genau dann, wenn ein Client sauber geht.

## Tor M7 — Audit des M7-Zuwachses (2026-12-24)

Prüfumfang: `rossspiele` (Vertrag, Katalog, `game.raider`, Befehle),
Kernel-`mod klang` (Mischer-Dienst, Pumpe) und `mod spiel` (Launcher-Takt,
Zeichenpfad), `rossaudio`-Zuwachs. Gegen die §13-Klassen geprüft; die
Impfungen V1–V7 und S-Pakete aus diesem Dokument stehen als Referenz.

- **Fund F1, behoben (Schwer — Speichersicherheit):** `durch_mischer` hob
  die Mischer-Ausleihe (`&'static mut` aus `static mut MISCHER`) über den
  Client-Rückruf `nachfuellen()` hinweg. Der Rückruf leiht sich denselben
  Mischer über `schiebe` erneut — zwei gleichzeitige `&mut` auf einem
  Objekt sind UB nach dem gestapelten-Anleihen-Modell: der Compiler darf
  über den Rückruf hinweg auf alte Felder cachen (z. B. `streams.len()`),
  und ein wachsender/schrumpfender Strom wäre dann unsichtbar. Beide
  Ausleihen sind jetzt kurz und folgen dem Client nach (`mischer()` frisch
  in `fuellen`, `mischer()` frisch am Ende) — nie gehoben über einen
  Fremdaufruf. Deckt V? Nein — dies ist die Einzeldraht-`static`-Naht wie
  `mod vmx`; die Grenze ist die Aufrufreihenfolge, jetzt eingehalten.
- **Fund F2, behoben (Mittel — Ressourcen + Überlauf):** `rossaudio::Mixer`
  hatte (a) keine Obergrenze für gedockte Ströme — `dock` war ein
  unbegrenzter Allokationshebel (je Strom ein `buf_frames`-Ring), und (b)
  summierte die Mischung mit `acc +=`, obwohl das Crate „Sättigung, kein
  stiller Überlauf" verspricht. Neu: `STREAMS_KAPPE` (32, Prüfung NACH der
  Rechte-Prüfung, damit „voll" den Füllstand nicht an Unberechtigte verrät)
  und `saturating_add`/`saturating_mul` in `pull`. Host-Test deckt beides.
- **Fund F3, behoben (Niedrig — Abwehr in der Tiefe):** `game.raider`'s
  `klange`-Liste war die einzige wachsende Liste ohne Kappe (Steine und
  Schüsse haben eine). Das Spiel ist host-geprüfter Kode, aber ein
  Ereignis-Ton-Stau wäre ein Pfad ohne Grenze. Neu: `KLANG_KAPPE` (32) mit
  Einfüllwächter `klinge`, und `ton` räumt verstummte Klänge ab — ein totes
  Spiel läuft so in leeren PCM (Strom-Ende), statt endlose Stille zu
  pumpen. Zwei Host-Tests (Dauerfeuer-Deckel, Auskling-Nachweis).

- **Geprüft, für gut befunden:** `befehle::parse` arbeitet nur mit
  `split_whitespace` (kein Byte-Slicing → keine UTF-8-Grenzwert-Panik);
  `zeichne_rahmen` begrenzt das Blit auf `min(Feldschirm, Auflösung)` mit
  `checked_mul`/`get_mut` und verlässt sich auf die GOP-`blt`-Ränder;
  Katalog-Aufnahme verweigert per Default (Manifest unlesbar ⇒ kein Start),
  `starte` schlägt nur im Katalog nach; `rossspiele` und `rossaudio` tragen
  `#![forbid(unsafe_code)]`; kein neues Fremd-Crate im Lock; keine
  Repo-Skripte im Zuwachs.

## Tor M8 — Audit des M8-Zuwachses (2026-12-25)

Prüfumfang: der Käfig-Treiber in `kernel/src/main.rs` (`gast_versuch`,
`gast_sitz`, `Ruestzeug::gebe_frei`, `GastErgebnis`) und die VMX-Sonde
(`vmx_sonde`, `cpu_vmx`). Die Harness-Skripte (`stabilitaet.sh`,
`gastkaefig.sh`, `gastkvm.sh`, `m8-virtualisierung.sh`) sind Beweis, nicht
Angriffsfläche — sie laufen nur auf dem Build-Rechner und ändern keinen
Kernel-Pfad. Gegen die §13-Klassen geprüft; V7 (Gast eingemauert) steht als
Referenz.

- **Kein Doppel-Freigeben, bestanden (Speichersicherheit):** jeder Sitz
  besitzt sein eigenes `Ruestzeug` (je ein eigener `ruestzeug_holen`-Aufruf).
  `gebe_frei` läuft auf genau einem Terminalpfad pro Sitz — VMXON-Fehl,
  `ausstieg`-Fehl, `kenn != 0` (VMLAUNCH-/VMRESUME-Fehler) oder normales Ende —
  und jeder ist sofort von `return;` gefolgt. Kein Pfad gibt dieselbe Seite
  zweimal frei; Sitz 3 nach Sitz 2 findet frischen Raum (kein Zustands-Leck,
  das der Käfig verlangt).
- **VMXOFF vor Freigabe, bestanden:** der VMXON-/VMCS-Bereich wird erst nach
  `vmxoff()` **und** CR4-Rückgabe (`kr4_schreiben(altes_kr4)`) an die Firmware
  zurückgeführt; auf dem VMXON-Fehlpfad war die Root nie betreten, also ist
  die Freigabe dort ebenfalls sicher. Ein Freigeben *während* des
  Root-Aufenthalts (der CPU gehören die Seiten noch) wäre UB — nicht vorhanden.
- **Seitenzahlen 1:1, bestanden:** alle acht Besorgungen von `ruestzeug_holen`
  werden je genau einmal und mit richtiger Blattpzahl frei (`vmcs` wohnt in
  `vmxon + 4096` und geht mit dem Zwei-Seiten-Block mit). `io_bitmapa` = 2,
  `blaetter` = `BLOB_SEITEN`, `tafel` = `TAFEL_SEITEN`, `ept_basis` =
  `EPT_SEITEN`, `bilder` = 3 — jede Zahl gegen die Besorgung gekreuzt.
- **Kanonischer Absturz-RIP, bestanden (deterministischer Ausstieg, kein
  Dreifachfehler):** der kaputte Gast startet bei `RAUM_BIS + 0x1000`
  (< 2⁴⁷, kanonisch), jenseits von Gast-Seitentafel **und** EPT. Die
  Exception-Bitmap (Bit 14, #PF) löst den VM-Exit **vor** dem Gast-IDT-Dispatch
  aus — der Wirt nimmt den Ausstieg benannt ab (`GastErgebnis::isoliert`), statt
  einen ungehandhabten Fehler im Gast zum Triple-Fault (→ Reset des physischen
  PCs) anschwellen zu lassen. Unter 50+ Boots nie ein Kipp.
- **Sonde rührt VMX nur mit Fahne an, bestanden (die M8-3-Invariante):**
  `vmx_sonde` prüft zuerst `cpu_vmx()` (CPUID.1:ECX[5]) und kehrt bei Fahne
  null zurück, **bevor** sie eine einzige VMX-MSR liest — sonst #GP auf einem
  CPU ohne VMX. `gastkvm.sh` belegt das unter realem KVM in beiden Flag-Lagen
  (mit `+vmx` Root + Käfig, mit `-vmx` Absage ohne MSR-Griff), 20/20 grün.

- **Bekannter Punkt, benannt (nicht behoben):** scheitert innerhalb eines
  `ruestzeug_holen`-Aufrufs eine *spätere* Besorgung, bleiben die vorher
  belegten Seiten stehen — ein Teil-Leck nur auf diesem seltenen
  Erwerbs-Fehlpfad (das Muster stammt aus M6, M8 hat es nicht eingeführt, aber
  auch nicht behoben). Praktisch folgenlos: jeder *erfolgreiche* Sitz gibt voll
  frei, und der Pfad trat über 50 Boots nie ein. Ein Fix (rücknahme-umbauter
  Acquire) bläht die einfache Zeilen-Kette auf — lohnend erst, wenn mehrere
  Käfige parallel laufen. Wie seit M6-4 die Regel: offen, benannt, gemessen.

- **Geprüft, für gut befunden:** `rosshyp` trägt weiterhin
  `#![forbid(unsafe_code)]` (die Assembler-Blocke bleiben im Kernel, der die
  Naht kennt); kein neues Fremd-Crate im Lock; die Käfig-Blätter bleiben die
  einzigen Wirt-seitigen Schreibungen in Gast-Sicht (EPT-Fenster unverändert,
  V7); die Harness-Skripte schreiben nur unter `.tmp/ross/m8/` und fassen kein
  System-Temp an; `gastkaefig.sh`/`gastkvm.sh` sagen ohne `/dev/kvm` sauber ab
  (Exit 2), statt eine Schein-Abnahme zu fahren.

## Tor M12 — Audit des M12-Zuwachses (2026-12-25)

Prüfumfang: der Datei-Zweck im signierten Manifest. Der Zuwachs ist reine
Host-/no_std-Bibliotheksebene ohne neuen Kernel-Asm- oder Treiberpfad:
`rosslib::Dateizweck`, `rossmod::manifest` (ABI `ross/2`, `[[datei]]`,
`einstieg`), `rossmod::zweckpruefung::pruefe`, `rossmod::katalog::DateiKatalog`
und die Andockung in `rosspaket::angebot`/`verwaltung`. Gegen die sechs
§13-Punkte aus docs/30 geprüft; die Krypto bleibt durchgehend Platzhalter (S-1),
was hier nichts ändert — die **Prüfung** ist der Gegenstand, nicht die Stärke.

- **1 · Parser-Strenge `ross/2`, bestanden:** unbekannte Schlüssel (`FeldNichtInAbi`,
  UnbekanntSchluessel) und unbekannte `zweck`-Werte (`BadZweck`) werden abgelehnt;
  ein Pfad, der nach außen flieht, scheitert am `valid_path`-Guard (`BadPath`).
  `ross/1` parst byte-genau wie vor M12 — der Zweck-Zweig ist ABI-gekoppelt und
  für das Grund-ABI leer; die `ross/1`-Goldproben sind unverändert grün.
- **2 · Einstieg eindeutig + fail-closed, bestanden:** `pruefe` verlangt genau
  einen Zweck `Einstieg` und dass das `einstieg`-Feld auf denselben Pfad zeigt
  (sonst `KeinEinstieg`/Zwei-Müender-Zwist); ohne deklarierten Einstieg gibt es
  keinen Start. Ausführung aufgrund einer Endung findet nirgends statt — die
  einzige Entscheidungsstelle ist `ist_ausfuehrbar`, die **allein** den Zweck
  `Einstieg` durchlässt.
- **3 · Zweck-Vollständigkeit, bestanden:** `ist_ausfuehrbar` matcht
  `Some(Dateizweck::Einstieg)`; **jeder** andere Zweck (und `None`) fällt
  per Konstruktion auf `false` zurück. Kein Zweck kann unbemerkt zu Ausführung
  führen, weil es genau einen Durchlass gibt. Die 11 `Dateizweck`-Varianten sind
  in `as_str`/`aus_kennung`/`ist_ausfuehrbar` voll behandelt (exhaustiver Match).
- **4 · Signatur deckt den Zweck, bestanden:** der Zweck sitzt im Manifest, das
  Manifest ist ein `Entry` des signierten Containers. Der M12-4-Test kippt ein
  einziges Byte eines Zweckwerts (längentreu) — die Aufnahme schlägt an der
  **Signatur** fehl, ehe die Verzeichnis-Prüfung beginnt. Zweck-Manipulation ist
  damit beweisbar, nicht nur theoretisch.
- **5 · Keine neue Pforte, bestanden (V5/V7):** `DateiKatalog::aus_manifest`
  baut **nur** aus dem Manifest, nie aus dem Dateisystem; `was_ist` auf einen
  nicht deklarierten Pfad ergibt `None`. Ein seitlicher Blick in Scratch oder
  andere Nutzer ist über den Katalog nicht möglich — er zeigt stets nur das
  eigene, geprüfte Paket (dasjenige, dessen `aufnehmen` ihn lieferte).
- **6 · Zweck ≠ Recht, bestanden:** `ist_ausfuehrbar` ist eine Aussage über die
  **Identität** der Startdatei, nicht über ihre Erlaubnis. Eine Capability
  erteilt ausschließlich `manifest.capabilities` + §17-Konsent; der Katalog
  schreibt und liest keine Rechte. `Dateizweck::Netz` zu tragen öffnet keinen
  Netzwerkzugriff.

- **Geprüft, für gut befunden:** `rossmod` bleibt `no_std` + `forbid(unsafe_code)`
  und kompiliert im Kernel (EFI-Build `x86_64-unknown-uefi` fährt durch — der
  Katalog lebt auf dem no_std-Pfad); kein neues Fremd-Crate im Lock; die Prüfung
  dockt in `angebot::aufnehmen` im `Target::Module`-Zweig an und lässt `ross/1`
  und Kernel-Pakete unberührt; clippy 0/0 über das ganze Workspace, `cargo fmt`
  sauber. Der Beweis ist ein Host-Consumer-Test gegen die echte Prüfkette, **keine**
  laufende QEMU-Gast-Zelle — ehrlich benannt statt Schein-Abnahme, denn bis V2
  (docs/00 §13) gibt es keinen ELF-Lader und keine fremden Prozesse (docs/30
  „Ehrliche Abnahme"); die Engine-Anbindung ist dokumentierter Downstream-Handoff.
