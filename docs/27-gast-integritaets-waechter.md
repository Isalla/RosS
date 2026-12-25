# 27 — Integritäts-Wächter für Gast-Spiele (V2-Antrag)

**Antrag, beschlossen als Idee 2026-12-25 — nicht gebaut.** Dies ist ein
V2-Antrag wie die andern in diesem Baum: er legt eine Richtung fest, öffnet
aber **keine Baustelle**. Nach dem Arbeitsprinzip des Autors („eine Baustelle
fertig und stabil, bevor die zweite beginnt") wird hier erst Kode geschrieben,
wenn der Autor diesen Antrag ausdrücklich auf einer Meilensteintafel als
Baustelle ansetzt — und erst recht, wenn **kein** Gast-Spiel ihn braucht, bleibt
er liegen. Alles hier ist **Abwehr** auf Ross' eigenem System.

## Warum Ross diese Idee überhaupt haben darf

Die verbreitete Form — ein **Kernel-Anti-Cheat, das Spiele-Firmen nutzen** —
widerspricht Ross' eigenem Modell (docs/23) an mehreren Punkten:

- **Kleinste Rechte / minimale Angriffsfläche.** Ein Anti-Cheat, das den ganzen
  Nutzer-Speicher und Prozessbaum liest, ist der größtmögliche privilegierte
  Dauer-Leser — genau die Angriffsfläche, die Ross vermeidet („wo keine Pforte
  lauscht, ist keine anzugreifen", V5).
- **Nutzer-Souveränität.** Ross' Immunsystem verteidigt den **Nutzer gegen
  Angreifer**. Ein Firmen-Anti-Cheat behandelt den **eigenen Nutzer als
  Verdächtigen im Auftrag eines Dritten**. Das ist eine andere Richtung.
- **Offene Quelle vs. Geheimhaltung.** Ross ist GPL. Klassisches Anti-Cheat
  braucht geheime Erkennungslogik; offene Quelle heißt für einen Windows-
  User-Mode-Detektor, dass der Cheater sie im Klartext liest.

Der hier vorgeschlagene Wächter vermeidet **alle drei** Punkte, weil er etwas
grundlegend anderes ist: Er ist nicht *im* System des Nutzers, sondern **im Wirt
außerhalb eines einzelnen eingemauerten Gasts** (V7, `rosshyp`), er ist **standard-
mäßig schlafend**, und er ist **consentiert**. Damit ist er Abwehr, nicht
Fernwartung.

## Was Prozess-/Gast-Isolation schon leistet — und was nicht

Ross kann es stärker als ein übliches OS: Das Spiel läuft als **eingemauerter
Gast** unter `rosshyp`; die EPT zeigt ihm nur seine Fenster (Postkasten,
Gast-Bild, Code/Stack). Das tötet realistische Cheat-Klassen:

- der **externe „lese einen anderen Prozess"-Trick** (getrennte Adressräume),
- der **Kernel-Treiber-Cheat** (der Gast hat keine Kernel-Rechte, keine Geräte,
  schreibt nur in seine Fenster).

Was Isolation **nicht** stoppt — und worum sich dieser Antrag dreht:

- **Code-Injection *in* das laufende Spiel** (fremder Code im selben Adressraum;
  bei Ross: Code, der *in den Gast* geschrieben wird). Innerhalb derselben Mauer
  hilft die Mauer nicht.
- **legale Kanäle zweckentfremdet** (geteilter Speicher, vom Spiel selbst
  geöffnete Türen).
- **außerhalb der CPU**: DMA-Cheats über PCIe, eine zweite Maschine,
  Netzzeit-Manipulation. Diese bleiben außerhalb **jeder** Software-Grenze.

## Der Kernsatz: Ein Programm kann sich nicht selbst von innen prüfen

Das ist die Lehre, die diesen Antrag trägt: **Wer im selben Adressraum läuft wie
der Betrüger, kann den Betrüger nicht zuverlässig bändigen.** Deshalb scheitern
Selbst-Prüfversuche *innerhalb* des Programms:

- Ein **Datei-Manifest** oder eine **Prüfsumme im Programm**, die beim Laden jede
  Datei gegen eine erwartete Summe prüft und bei Abweichung abbricht, erkennt
  **Manipulation von Dateien auf der Platte** (veränderte Assets, ersetzte
  Bibliothek, gepatchte Datei). Das ist nützlich und fail-closed (Grundregel 1).
  Es erkennt aber **keine Laufzeit-Injection**: injizierter Code liegt oft in gar
  **keiner** Datei (Shellcode direkt in den Speicher geschrieben), also gibt es
  keine Datei-Summe, die nicht passt.
- Eine Prüfsumme, die **erst beim Laden erzeugt** wird, ist wertlos als Schutz —
  sie hasht dann einfach, was gerade da ist, inklusive injiziertem Code. Schutz
  entsteht nur, wenn der **erwartete** Wert aus einer **beglaubigten, vorher
  festen Quelle** kommt (das signierte Manifest), nie aus dem flüchtigen Moment.
- Und selbst ein *wiederholtes* Prüfen des eigenen Bildes im RAM verliert gegen
  den Cheater, der **neben** der Prüffunktion im selben Prozess läuft: er hookt
  die Hash-Funktion, überspringt den Check oder bringt das Programm einfach dazu,
  sich **nicht** selbst zu beenden. Dazu kommt die Zeitlücke (geprüft → injiziert
  einen Takt später).

**Daraus folgt die Bauform:** Was zählt, muss **von außen** geprüft werden. Bei
Ross ist „außen" der **Wirt in der VMX-Root**, der den Gast sieht, ohne dass
injizierter Gast-Code ihn erreichen kann.

## Der Wächter — Design in vier Eigenschaften

1. **Standard = schlafend.** Kein Scannen, kein Dauer-Leser, **kein**
   Leistungs-Kosten im Ruhezustand. Damit ist der Hauptvorwurf („schlägt auf die
   Performance") und der Angriffsflächen-Einwand weitgehend ausgeräumt.
2. **Wecken = sichtbar + consentiert (§17).** Ein Gast-Spiel verlangt den
   Wächter über sein Manifest-Recht (Muster wie das Rechtsschild `audio` für den
   Mischer, M7); der **Nutzer sieht und bestätigt** es, bevor der Gast startet.
   „Firmen können es nutzen" heißt hier: ein Verlag kann **bitten** — der Nutzer
   **entscheidet**.
3. **Nur auf diesen einen Gast begrenzt.** Der Wächter überwacht ausschließlich
   die EPT-/Exit-Ereignisse **eines** Gasts, nie den übrigen Nutzer-Speicher.
   Kleinste Rechte bleiben erhalten.
4. **Zurück = ganz aus.** Spiel endet oder entzieht das Recht → der Wächter
   schläft wieder, keine Reste. Analog zum Käfig-Teardown aus M8-2 (`VMXOFF` +
   `Ruestzeug::gebe_frei`): alles Zurückgeben, damit der nächste Lauf frisch ist.

### Die zwei Säulen, die der Wirt (nicht der Gast) durchführt

- **Säule A — Datei-Manifest / Messung, wirt-seitig erzwungen.** Das vom Verlag
  signierte Manifest (*welche* Dateien das Spiel mit welcher Prüfsumme erwartet)
  liegt im Gast, **geprüft und durchgesetzt wird es vom Wirt**: Der Wirt misst das
  Gast-Abbild gegen das Manifest, noch ehe der Gast startet, und hält die
  Erwartung fest. Ein geänderter Dateistand ⇒ Start verweigert (fail-closed). Der
  Unterschied zur naiven Variante: Die *Entscheidung* fällt außerhalb des Gasts,
  wo injizierter Gast-Code sie nicht abschalten kann.
- **Säule B — Schreibwacht auf Code-Seiten (EPT) + Gast-Messung.** Der Wirt
  markiert die Code-Seiten des Gasts als schreibgeschützt in der EPT. Jeder
  Schreibversuch auf eine Code-Seite (Selbstmodifikation, Injektion, ein
  Fremdmodul, das sich einhängt) löst einen **VM-Exit** aus, den der Wirt sieht —
  **von außen**, für den Gast nicht hookbar. Das ist der eigentliche Hebel gegen
  Injection ins laufende Gedächtnis: Der Wirt sieht genau die Manipulation, die
  ein Datei-Manifest nie sehen kann.

Beide Säulen nutzen, dass der Wirt ohnehin in der VMX-Root steht und Gast-
Schreibzugriffe über die EPT sieht; die Zusatzarbeit pro Ereignis ist klein.

## Ehrliche Grenzen (auch dieses Entwurfs)

- **Kein Schutz gegen DMA-/Hardware-Cheats, eine zweite Maschine oder
  Netzzeit-Tricks.** Was außerhalb der CPU passiert, liegt außerhalb jeder
  Software-Grenze. Ehrlich bleiben.
- **Wake-Timing.** Wacht der Wächter erst, *nachdem* das Spiel ihn ruft, könnte
  ein Cheat kurz vorher aktiv werden. Regel: Der Wächter muss ab **Gaststart**
  über dessen ganze Lebensdauer wachen; die Schlaf-Phase darf nicht das
  Einfallstor sein.
- **Erkennung bleibt Wahrscheinlichkeit, kein Beweis.** Es ist ein Wettrüsten;
  der Wächter hebt die Kosten, er verspricht keine Sicherheit.
- **Nur Gast-Spiele.** Native Spiele (außerhalb von `rosshyp`) hat der Wächter
  nicht im Blick.
- **GPL-Offenheit.** Die **Policy** (was als Manipulation gilt, wie gemeldet
  wird) bleibt offen und auditierbar. Das macht nichts: die **laufende**
  Logik sitzt im Wirt (VMX-Root), und ein Cheater *im* Gast kann Wirt-Speicher
  nicht lesen — das klassische „Quelle offen ⇒ Cheater liest mit"-Dilemma ist
  hier viel milder als bei einem User-Mode-Detektor. Die Quelle ist offen; der
  Cheater sieht die Ausführung trotzdem nicht.

## Abgrenzung: bewusst NICHT das, was Spiele-Firmen meinen

Dieser Antrag ist **kein** Ross-eigenes Kernel-Anti-Cheat, das Verlage gegen den
Rechner des Nutzers fahren. Die Leitplanken, hart wie in docs/23:

- **Nie immer-an.** Nur auf ausdrücklichen, sichtbaren Weckruf eines Gasts.
- **Nie fremder RAM.** Der Blick endet an der Gast-Mauer; der übrige Rechner des
  Nutzers ist tabu.
- **Kein automatischer Versand.** Ein Befund geht **zuerst nur lokal** ins
  Ereignisjournal (S-3). Erst eine **bewusste Nutzeraktion** schickt eine
  signierte Beglaubigung an den Verlag (Muster S-5 — „nie automatisch, nie im
  Hintergrund"). Der Verlag *bittet*; der Mensch *entscheidet*, was hinausgeht.

Das hält die drei Einstiegs-Konflikte (Angriffsfläche, Souveränität,
Geheimhaltung) gelöst, ohne das Ziel des Verlags — ein manipulationssicheres
Spiel — unbrauchbar zu machen.

## Bezug zu Bestand und Toren

- Baut auf **V7** (Gast eingemauert) und `rosshyp` (VMX-Root, EPT) — vorhanden
  seit M6; und auf dem **Teardown-Muster** aus M8-2 (sauberes Zurückgeben).
- Manifest/Signatur-Prüfung folgt **V1** und der **§17**-Konsent-Regel.
- Vorfall-Behandlung folgt **S-3** (Journal) und **S-5** (Melde-Pforte, bewusst).
- Als Baustelle würde sie über ein eigenes **§13-Tor** (Audit: Wirt/Gast-Grenze
  sauber, keine neue Pforte im Gast-Blick, Teardown ohne Leck) abgenommen.

## Taktung

Kein Meilenstein gesetzt. Auslöser zum Aufgreifen: das erste **Gast-Spiel**, das
Integrität wirklich braucht. Bis dahin bleibt dies ein dokumentierter Antrag —
die Richtung steht, der Kode nicht geschrieben.

**Weiterführend:** [`docs/28`](28-anticheat-handoff.md) ist das **Handoff** zu diesem
Antrag — es beschreibt den Wächter *und* die **optionale server-seitige
Erkennung in der RustEngine** als zwei getrennt einschaltbare Teile samt
Attestations-Naht, Kombinations-Matrix und offenen Abhängigkeiten (u. a. Krypto-
Wurzel S-1). Dieses Dokument (27) erklärt das *Warum* und die Abgrenzung; 28 ist
die Umsetzungs-Übergabe für eine KI/einen Entwickler.
