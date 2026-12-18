# M3-1: Desktop-Domäne `rossshell`

§13 macht M3 zum Meilenstein „Shell + Apps + Ersteinrichtung + Rescue“.
Dieses erste Arbeitspaket legt das **Domänenmodell** — die Regeln, nach
denen ein Desktop *bedeutet*, was er zeigt, bevor ein einziges Pixel
gemalt wird (M3-2/M3-3 übernehmen das Zeichnen). Reine `no_std`-Logik,
host-geprüft gegen 13 Goldproben.

## Die Hülle `Huelle`

Eine einzige Tür für alle Griffe — GUI und CLI rufen **denselben** Pfad
auf (§18 Konfig-Parität: es gibt kein „nur grafisch erreichbare“
Einstellung und keinen Konsolenbefehl mit eigener Logik).

```
Huelle
├─ sitzung.rs       Nutzer, Ziel (Desktop/Headless), Sperre   (§18)
├─ programme.rs     App-Raster, Startmenue, Deinstall-Regeln   (§10)
│                   + fallback_farbe (Namens-Hash -> Flaeche)  (§19)
├─ verknuepfungen.rs Desktop/Taskleiste/Startmenue, je Nutzer  (§19)
├─ einstellungen.rs Schema = API (zeitzone/land/sprache/...)  (§18)
└─ entdecker.rs     Sichtbarkeit nach Rolle (Admin/Standard)   (§6)
```

## Die Grundregeln (jede mit Goldprobe)

- **§10-Rechtegaben:** `standard`/`optional` entfernt ein Nutzer selbst;
  `system`/`core` nie (`KlasseGeschuetzt`). Systemweiter Scope
  (Install/Entfernen) braucht Admin (`NurAdmin`).
- **§19-Verknüpfungen:** wohnen im **Nutzerordner**, nie Systemeinträge.
  Ein Nutzer geht — seine Links gehen mit (`nutzer_entfernen`). Eine App
  geht — alle Anheftungen auf sie folgen nach.
- **§18-Target:** Desktop-Griffe im Kopflosen werden benannt verweigert
  (`ZielIstKopflos`), nicht still ignoriert. Umschalten ist ein Wort in
  zwei Häusern: Schema **und** Sitzung folgen.
- **§6-Explorer:** Admin sieht alle Nutzerordner, Standard nur den
  eigenen; fremde sind `ZugriffVerweigert`, unbekannte `KnotenFehlt`.
- **§19-Farbfolge:** ohne eigenes Icon zeigt Ross den Namensanfang auf
  einer **deterministischen** Farbe (FNV-1a → HSV, Tonwert 0–359,
  S≈55 %, V≈80 % → jeder Kanal in [92, 204], damit weisser Buchstabe
  lesbar bleibt). Gleicher Name ⇒ gleiche Fläche; fünf Beispielnamen
  verziehen sich nicht auf dieselbe.

## Grenzen

- **Kein Passwort, keine Prüfung.** `entsperren(pruefung_ok)` nimmt nur
  das Ergebnis an — Passwörter wohnen beim Login (M3-7).
- **Kein Consent-Verlauf.** `App::bereit` ist das Echo des Lifecycle;
  die Maschine führt `rossmod`.
- **Keine Toplevel-Fenster.** Der Fensterstapel kommt mit M3-2/3; hier
  lebt nur der Stapel-Inhalt (Raster + Ablagen).
