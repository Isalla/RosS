# M2-8: GUI-Grundfundament — a11y-Baum und String-Schlüssel (`rossgui`)

Spec §21 sagt: Barrierefreiheit und Sprachneutralität lassen sich nicht
nachrüsten — sie müssen **ab dem ersten Widget** gelten. `rossgui` legt dafür
das Fundament (16 Tests, reines `no_std`): einen a11y-Baum, der die Oberfläche
IST, nicht eine Zusatzauskunft über ihr, und ein Schlüssel-Zwangssystem, das
fertigen Text aus dem Code bannt, bevor der erste Texttipper erscheint.
Diesen Baum füllen **Ross-eigene Widgets** (RossFont/`rossdisplay`; §12 revidiert
2026-12-26 → [`docs/38`](38-m20-desktop-sitzung.md)) — Rollennamen
folgen dem AccessKit-Vokabular, damit Ross-Programme dafür nie umgeschrieben
werden müssen.

## Grundgesetz 1: ein Aktionsraum, vier Zugänge

Vier gleichwertige Bedienwege (§21: Tastatur/Maus, Sprache, Screenreader,
Controller) landen bei denselben Aktionen. Deshalb hängt im Baum keine Aktion
an einem Mausereignis, sondern an einem **Knoten**, und `Baum::aktion()` ist
die **eine Pforte** für alle vier Wege. Die Quelle wird übergeben, aber nie
bevorzugt — ein Test fährt dieselbe Aktion durch alle vier Quellen und
verlangt Wirkung bis aufs Byte. Die Kehrseite erzwingt `prüfen()` beim Bau:
eine Aktion an einer nicht fokussierbaren Rolle (Text, Überschrift …) gibt es
nicht, denn dorthin führte kein Tastatur-/Sprach-/Controller-Pfad — der Baum
steigt mit `AktionOhnePfad` aus, statt sie still anzubieten.

## Grundgesetz 2: Konsistenz vor Wohlgefallen

Vor jedem Frame-Upload prüft `BaumBau::prüfen()`: eindeutige Ids, höchstens
ein Fokus, Fokus nur auf fokussierbaren und aktiven Knoten, Namen und
Beschreibungen nach i18n-Schema, genau eine Wurzel. Ein verletzter Baum
erreicht den Compositor nie — benannter Fehler (`A11yFehler`) statt
Halbwahrheit. `setze_fokus` ist dabei rückwirkungsfrei im Fehlerfall: ein
Fehlversuch (toter oder stummer Knoten) lässt den alten Fokus unangetastet,
denn ein Bildschirm ohne Fokus ist für Screenreader eine Sackgasse.

## Der Baum im Einzelnen

- **Rollen** (`Rolle`): AccessKit-Kernwortschatz (Knopf, Umschalter,
  Textfeld, Schieberegler, …); `fokussierbar()` und `anhoerbar()` leiten die
  Regeln daraus ab, nicht aus Tabellen an anderer Stelle.
- **Zustände** (`zustand`): Bitmenge (FOKUSIERT, DEAKTIVIERT, GEPRUEFT,
  AUSGEKLAPPT, MODAL, LESBAR, DRUCKEND) — klein, kopierbar, erweiterbar.
- **Werte**: Schieberegler/Fortschritt als **Promille** (`wert_promille`),
  damit kein Gleitkomma in den Kern muss; Stufenaktionen klemmen an 0 und
  1000, nie drumherum.
- **Lesereihenfolge** = Dokument-/Tab-Reihenfolge: iterative
  Präzisionstiefensuche mit Rückwärts-Stapeln (tiefes Menü = kein Stackwuchs),
  daraus speist sich der Ringtakt `naechster_fokus()` — stumme und tote
  Knoten fliegen raus, hinten geht's vorn weiter, wie beim Tab-Knopf.
- **Ansagen**: jeder echte Fokuswechsel liefert Rolle + Namens-Schlüssel an
  den Screenreader-Dienst; der löst sie in Nutzersprache auf.

## §21.1: Schlüssel, nie Text

`i18n` durchsetzt: Kanonische punktierte Schlüssel (`settings.gpu.title`,
nur `a-z0-9_.`, leere Segmente verboten, Längenende), geprüfte Sprachkürzel
(`de`, `en-US`), und eine `Aufloesung`, die erst die Nutzersprache, dann den
Fallback-Katalog fragt und **niemals** den Schlüssel als Blendext verkauft —
ein fehlender Wert antwortet `Text::Fehlend`, der Aufrufer entscheidet.
Pluralformen folgen dem CLDR-Minimum (`one`/`other` für de/en, uniform
`other` für alles andere); ein späterer Sprachzweig mit echten Regeln ändert
genau eine Funktion. Kataloge bauen streng: ein Schema-Müll im Sortiment und
der ganze Katalog entsteht nicht.

## Wo es weiter angebaut wird

- **Eigenbau-Widgets (M20-5):** füllen `BaumBau` mit RossFont-Widgets statt eines
  eigenen Baums; Render- und Dialogschicht wechseln, die Verträge der Programme
  nicht (egui nur noch optional für Nutzer-Apps — nie Kern-Pforte).
- **`a11y`-Systemdienst (§21, Klasse Kern):** sammelt die Bäume der Fenster;
  weil jeder Baum schon geprüft ist, braucht der Dienst zu vertrauen nichts.
- **Sprachsteuerung (M4):** spricht `aktion()` an — kein separater Pfad, also
  auch keine zweite Semantik, die nachziehen könnte.
- **Compositor:** nimmt nur Bäume aus `prüfen()` an; `Wirkung` und `Ansage`
  sind sein Signal zum Neuzeichnen und Ansagen.

## Tests

`cargo test -p rossgui` — 16: Schlüssel- und Sprach-Schema bis in die
Ecken (Großbuchstabe, Umlaut, Doppelpunkt, Längenüberschreitung);
Plural-/Fallback-Auflösung inkl. nacktem Fallback und letztem Eintrag;
beide Grundgesetze als Abweis-Matrix; Lese-/Tab-Reihenfolge; Fokus-Ansage
nur beim echten Wechsel; Regler klemmen an den Grenzen; Aktionsprüfung
benennt Ursache (kein Knoten / deaktiviert / nicht angeboten); und der
Gleichheitstest über alle vier Bedienwege.
