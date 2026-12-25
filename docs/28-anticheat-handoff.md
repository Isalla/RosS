# 28 — Handoff: Anti-Cheat-System (Wächter + Server-Erkennung)

**Status: Antrag / Handoff-Brief — kein Kode geschrieben, keine Baustelle offen.**
Dieses Dokument ist eine **Arbeitsübergabe** an eine andere KI oder einen
Entwickler. Es beschreibt *was* zu bauen ist, *warum* in dieser Form, und an
welche Grenzen es sich halten muss. Es ist bewusst **in sich geschlossen**: ein
Umsetzender braucht nur dieses Dokument plus die markierten Fundstellen in
docs/23 und docs/27.

Die zwei Teile sind **unabhängig** und **getrennt einschaltbar**. Ein Entwickler
kann den Wächter allein nutzen, die Server-Erkennung allein, oder beide. Der
Entwickler entscheidet; Ross zwingt nichts.

---

## 0. Leitentscheidungen (gelten für beide Teile)

1. **Offline ist Privatsache.** Ein Spiel, das nur gegen Computer/KI läuft und
   **keine** geteilte Rangliste, keine Erfolge, keinen Cloud-Speicher und keine
   async-Gegner hat, ist **nicht das Ziel** dieses Systems. Cheaten, das niemanden
   sonst erreicht, wird **nicht** verfolgt — Verfolgung *wäre* genau die
   Überwachung, deren Ross sich enthält (docs/23). Das System existiert, um
   **server-autoritative / online** Spiele und **geteilte Ranglisten** zu schützen.
2. **Beides ist standardmäßig AUS.** Kein Dauer-Scanner, kein Dauer-Leser
   (V5: „wo keine Pforte lauscht, ist keine anzugreifen").
3. **Ebenen, nicht Gegner.** *Server* = Autorität und Verhaltens-Netz (stärkste
   Ebene, außerhalb des Angreifers). *Wirt* = lokale Integritäts-Beglaubigung
   (sieht Injection, die der Server nie sieht). *Client* (im Gast) = höchstens
   Bericht-Erstatter, **nie** der Richter — ein Programm kann sich nicht selbst von
   innen prüfen.
4. **Wahrscheinlichkeit, nicht Beweis.** Jede Erkennung ist ein Kosten-Hebel gegen
   den Cheater, keine Garantie (docs/23: „Erkennung bleibt Wahrscheinlichkeit").
5. **Souveränität.** Der Verlag *bittet*, Ross *beglaubigt*, der Server *entscheidet
   über Aufnahme*, der **Nutzer** *entscheidet über jeden Versand nach außen*
   (S-5: nie automatisch, nie im Hintergrund).

---

## 1. Komponente WÄCHTER (client-/wirt-seitig; Teil von RosS)

### Was er ist
Ein **schlafender, consentierter Wächter im Wirt** (`rosshyp`, VMX-Root), der
**einen einzelnen eingemauerten Gast** (V7) **von außen** überwacht. Kern:
Prüfung passiert *außerhalb* des Gasts, damit injizierter Gast-Code sie nicht
abschalten kann.

### Verhalten (fest)
- **Schlafend per Default** — keine Kosten, bis geweckt.
- **Wecken** durch das Gast-Spiel über sein **Manifest-Recht** (Muster wie
  Rechtsschild `audio`, M7) + **sichtbarer Konsent des Nutzers** (§17), **vor**
  dem Gaststart.
- **Ab Gaststart** wach, über die **ganze Lebensdauer** des Gasts (die Schlaf-Phase
  darf nicht das Einfallstor sein — Regel gegen „Cheat schlägt dem Weckruf zuvor").
- **Begrenzt auf diesen einen Gast** — der Blick endet an der Gast-Mauer;
  übriger Nutzer-Speicher ist tabu.
- **Zurück = ganz aus** — Ende/Rechtentzug ⇒ keinerlei Reste (Teardown-Muster aus
  M8-2: `VMXOFF` + `Ruestzeug::gebe_frei`).

### Die zwei Prüf-Säulen (beide im Wirt)
- **Säule A — Datei-Manifest / Messung, wirt-seitig erzwungen.** Vom Verlag
  signiertes Manifest (welche Dateien mit welcher Prüfsumme) wird **vom Wirt** gegen
  das Gast-Abbild geprüft, ehe der Gast startet; Abweichung ⇒ Start verweigert
  (fail-closed, Grundregel 1). Der erwartete Wert kommt aus der **festen,
  beglaubigten Quelle**, nie aus dem Lade-Moment.
- **Säule B — Schreibwacht auf Code-Seiten (EPT).** Code-Seiten des Gasts in der
  EPT schreibgeschützt; jeder Schreibversuch auf Code (Selbstmodifikation,
  Injektion, Fremdmodul) ⇒ **VM-Exit**, den der Wirt von außen sieht und der für den
  Gast **nicht hookbar** ist. Das fängt Injection ab, die kein Datei-Manifest je
  sehen kann.

### Ausgabe — die Integritäts-Beglaubigung (Attestation)
Der Wächter erzeugt ein **signiertes Protokoll** über den Gast, z. B.:
- welche Gast-Kennung / welches gemessene Abbild (Hash) gestartet wurde,
- Manifest-Prüfung: bestanden/nicht bestanden,
- Anzahl/Art der Code-Seiten-Schreib-Exits seit Start (Säule B),
- Gast-Lebensdauer + Zeitstempel.
Die **Signatur** sitzt im Wirt (VMX-Root) — ein Cheater *im* Gast kann Wirt-Speicher
nicht lesen und die Signatur nicht fälschen. Das ist der Ross-Vorteil: der Server
muss nicht mehr nur raten, er kann *prüfen*.

### Grenzen des Wächters (ehrlich)
- **Kein** Schutz gegen DMA-/Hardware-Cheats, eine zweite Maschine oder
  Netzzeit-Tricks (alles außerhalb der CPU).
- Beglaubigung ist gegen einen **Root-Ebene-Angreifer** (hier: der cheatende Nutzer
  *ist* der Gegner) nur so stark wie ihre Wurzel — Wettrüsten, keine Garantie.

---

## 2. Komponente SERVER-ERKENNUNG (in der RustEngine / `rex`; optional)

### Was es ist
Eine **optionale Bibliothek/API in der RustEngine**, die der Entwickler *serverseitig*
einbindet, während er sein Spiel programmiert. Ob und wie er sie nutzt, steht ihm
frei. Ross liefert die Rohre, der Entwickler verlegt sie.

### Zwei getrennte Fähigkeiten
- **2a — Verhaltens-Erkennung.** Prüft die vom Client kommenden Spiel-Ereignisse auf
  Unmögliches/Unnatürliches (Reaktionszeit unter menschlichem Minimum, Zielwinkel,
  Handeln auf laut Server nicht erkennbare Ziele, Bewegung/Werte, die Regeln
  verletzen). Alles **statistisch**, Auslöser + Schwelle **konfigurierbar** (der
  Verlag stimmt es auf sein Spiel). Läuft komplett **auf dem Server**, sieht also nie
  den Client-Rechner, nur dessen gemeldete Zustände.
- **2b — Beglaubigungs-Prüfung.** Verifiziert die **Attestation aus Komponente 1**
  (Signatur + Messwert) und trifft daraus eine **Vertrauens-Entscheidung**: Partie
  nur mit gültiger Beglaubigung, sonst Ablehnung/Isolations-Lobby. Damit hebt die
  Server-Seite die reine Wahrscheinlichkeit um ein **prüfbares** Signal.

### Was es ist vs. was es NICHT ist
- Es erkennt **Verhalten**, das den Server erreicht. Es kann **keine Injection als
  Ereignis** sehen (die sieht nur der Wächter, Komponente 1).
- Es funktioniert **nur online / server-autoritativ**. Offline-Spiel = kein Server =
  keine dieser Prüfungen (und laut Leitentscheidung 0.1 auch nicht nötig).
- Wo das Protokoll dem Client trotzdem trauen muss (z. B. client-seitige
  Trefferberechnung), ist die Erkennung nur so gut wie die Anomalie-Analyse.

---

## 3. Die Naht zwischen beiden (der Kern der Kombination)

```
Gast-Spiel (im Gast)
      │  will Integrität => Manifest-Recht + Nutzer-Konsent
      ▼
WIRT / rosshyp: Wächter (Säule A + B)
      │  erzeugt signierte Attestation {gemessenes Abbild, Manifest-OK,
      │  Code-Seiten-Exits, Lebensdauer}   (signiert in VMX-Root)
      ▼
Client sendet Attestation + Spiel-Ereignisse an den Server
      │
      ▼
SERVER (RustEngine): 2b verifiziert die Attestation (Trauen/Verweigern)
                      2a prüft Verhalten (statistischer Verdacht)
      ▼
Entscheidung des Verlags (Aufnahme / Warnung / Sperre) — lokal gemeldet;
Versand nach außen nur per bewusster Nutzeraktion (S-5)
```

### Kombinations-Matrix (Entwickler wählt)
| Konfiguration | Was er bekommt | Typischer Fall |
|---|---|---|
| **nur Wächter** | lokale Injection-/Manifest-Prüfung + Attestation, kein Verhaltens-Netz | vertrauenswürdiges Ökosystem, nur Integrität nachweisen |
| **nur Server (2a)** | reine Verhaltens-Erkennung, kein Integritäts-Beweis | Cross-Plattform, RosS-Wirt nicht verfügbar |
| **beides (2a+2b+Wächter)** | Verhaltens-Netz **plus** prüfbare Integritäts-Beglaubigung | kompetitives Online-Spiel mit Rangliste |

---

## 4. Sicherheits-Konformität (Ross-Kurs — darf nicht verletzt werden)

- **V7** (Gast eingemauert) als Grundlage des Wächter-Blicks; EPT-Fenster bleiben die
  einzige gemeinsame Fläche.
- **V5** (keine unnötige Pforte): Wächter und Engine-Detektor sind schlafend bis
  Weckruf.
- **V1 / §17** (nichts Unbeglaubigtes, Konsent): Manifest-Signatur + Nutzer-Konsent
  vor Aktivierung.
- **Kleinste Rechte**: Wächter sieht nur *seinen* Gast; Server sieht nur *gemeldete*
  Zustände; niemand liest den übrigen Rechner des Nutzers.
- **S-3 / S-5** (Journal / Melde-Pforte): Befund zuerst lokal ins Journal; Versand an
  den Verlag nur durch ausdrückliche Nutzeraktion, nie automatisch.
- Abnahme, falls je Baustelle: eigenes **§13-Tor** (Wirt/Gast-Grenze sauber, keine
  neue Pforte im Gast-Blick, Teardown ohne Leck, Attestation nicht fälschbar von
  innen).

---

## 5. Offene Punkte / Abhängigkeiten (vor Implementierung zu klären)

- **Krypto-Wurzel für die Attestation** hängt an **S-1** (SHA-256 + Ed25519-Prüfung in
  `rosslib`) — noch Antrag. Signier-Schlüssel-Verwaltung und Schlüssel-Rotation
  zwischen Wirt und Server sind zu entwerfen.
- **Messkette** (Boot → Kernel → Gast-Abbild) nach docs/23 „Was Krypto noch bringt"
  — vertieft die Beglaubigung, ist aber nicht Voraussetzung für Säule B.
- **Attestations-Format** konkret festlegen (Felder, Kodierung, Gültigkeit) — hier nur
  Skizze.
- **Performance-Budget** der Schreibwacht (Säule B): VM-Exit-Rate auf Code-Seiten
  messen, bevor es zum Regel-Betrieb wird.
- Keine **neue Fremd-Crate** ohne Antrag; keine Pforte, die der Gast erreichen kann.

---

## 6. Ein-Satz-Fassung

*Der Wirt (Wächter) beweist von außen, dass das Spiel unverändert läuft; der Server
(RustEngine) entscheidet daraus und aus dem Verhalten, ob er den Spieler aufnimmt —
beides schlafend, consentiert und getrennt einschaltbar, und Offline-Cheaten bleibt
Privatsache.*
