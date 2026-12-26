# 38 — M20: Desktop-Sitzung (der bedienbare Bildschirm — von hinten erschlossen)

**Geöffnet 2026-12-26 — Fernziel der laufenden Folge (nach M14–M19).** M20 macht
aus Ross' heutiger **Desktop-*Vorführung*** (ein Rahmen, ein Tastendruck, ein
Pixelbeweis) eine **durchgehende, bedienbare Sitzung**: ein Bildschirm, der
bleibt, auf Maus und Tastatur fortlaufend reagiert, mehrere lebende Fenster
trägt und Anwendungen als **beendbare Sitzungen** laufen lässt.

> **Warum „von hinten erschlossen".** Der Desktop braucht **keine** neue
> Vertrauensgrenze und **keine** neue Krypto. Die Grundlagen stehen seit M3/M5:
> `rossdisplay` (Fläche, Fensterstapel, Fokus-Ring, Klick-Treffer),
> `rosscompositor`, Multihead, `rossgui` (der **a11y-Baum IST die Oberfläche**,
> AccessKit-Wortschatz + i18n), Anmeldung, fünf Eigenanwendungen. M20 baut nur
> die **Lebendigkeit** darauf — Schritt für Schritt, jedes Paket einzeln abnehmbar.

## Was schon da ist und was fehlt (ehrliche Liste)

**Da (✅):** Kompositionsschicht + Fensterstapel, Multihead, a11y-Baum + i18n,
Anmeldungsautomat, `rossdeck`/`rossspiele`/`rossfotos`/`rossvideo`/`rossmal`,
RAM-geprüfter Desktop-Start, Pixel-Beweis.

**Fehlt (die Lücken, die M20 schließt):**
- **Kein dauerhafter Ereignis-Loop** — heute Boot-Beweis, keine bleibende Sitzung.
- **Kein Maus-/Zeigerpfad** — Eingabe ist i8042-Tastatur + QMP (Vorarbeit fällt
  in **M18-2** USB-HID).
- **Keine überlappenden Live-Fenster** — Apps laufen als Vollbild-Modus, nicht
  als gleichzeitige, lebende Fenster (docs/12/18: „kein compositing-Feld, keine
  Fenster").
- **Keine App-Prozesse** — die Apps laufen als Kernel-*Modi*, nicht als
  beendbare Sitzungen in eigenen Adressräumen.
- **Kein volles Widget-Toolkit** — der a11y-Baum steht, aber echte fokussierbare
  Widgets (Knopf, Feld, Menü, Regler) in RossFont fehlen; Weg: **Eigenbau** (Entscheidung 1).

## Entscheidungen (gelegt, 2026-12-26)

1. **Eigenbau — kein egui.** Der Desktop wird **Ross-eigen** weitergebaut:
   RossFont + `rossdisplay::stapel` + `rossgui`-Widgets füllen den a11y-Baum.
   **Kein Fremd-Crate, kein std-Zwang** — Kernel *und* Apps bleiben `no_std`-fähig.
   Grund: Lizenzreinheit (GPL, keine Fremd-Assets — dieselbe Regel wie gegen
   Fremd-Crates), Determinismus (gleicher Buchstabe, gleiche Pixel), und dass die
   Foundation schon auf diesem Weg steht (docs/12). **Bewusste Abweichung von
   §12** („GUI = egui" war die *Start*-Empfehlung); egui bleibt höchstens Option
   für Nutzer-Apps, die selbst std wählen — **nie** als Kern-Pforte.
2. **App = Prozess im eigenen Adressraum.** Anwendungen laufen als **beendbare,
   isolierte Sitzungen** via `rossmod`-Lifecycle + eigener Adressraum; Start nur
   über die M15-Ausführungspforte, Funde/Crashs ins M14-Journal. Ein App-Absturz
   darf den Desktop **nie** reißen. Davon hängt M20-4 ab.

## Die Arbeitspakete (langsam, jedes einzeln abnehmbar)

| Paket | Inhalt | Abnahme | Stand |
|---|---|---|---|
| **M20-0** · **Entscheidungen** | Punkte 1–2 **gelegt** (2026-12-26): Eigenbau (kein egui); App als Prozess im eigenen Adressraum | keine — Dokument | ✅ |
| **M20-1** · **Live-Sitzungs-Loop** | `desktop_beweis` (einmalig) → **Dauerschleife**: Eingabe → Compositor → Neuzeichnen; Sitzung bleibt nach der Aktion stehen | QEMU: Desktop bleibt oben; Tastendruck bewegt Fokus-Ring und **malt neu**, ohne Neustart; Rahmenzahl steigt mit Eingaben | ⏳ |
| **M20-2** · **Maus-/Zeigerpfad** | Zeiger-Eingabe (`usb-tablet` via M18-2 oder `virtio-input`), Cursor-Malen, Klick → `stapel::klicke` | QEMU: Zeiger bewegt sich, Klick auf eine Kachel trifft die richtige (nachweisbar am Fokus-Wechsel) | ⏳ |
| **M20-3** · **Überlappende Live-Fenster** | mehrere Apps **gleichzeitig** als Fenster im Stapel; Öffnen/Schließen/Fokus/Vorne; kein Vollbild-Zwang | QEMU: zwei Apps nebeneinander; Klick holt nach vorn („was man sieht, trifft man"); Schließen gibt Fokus ans Vorderste | ⏳ |
| **M20-4** · **App-Sitzung im eigenen Adressraum** | App als **beendbare Sitzung** (`rossmod`-Lifecycle, eigener Raum); Start über M15-Pforte; der Desktop überlebt Crash/Kill | QEMU/Host: eine App absichtlich gekillt/abgestürzt ⇒ Desktop bleibt bedienbar, kein `[PANIC]`, Vorgang steht im Journal (M14) | ⏳ |
| **M20-5** · **Eigenbau-Toolkit am a11y-Baum** | fokussierbare Widgets (Knopf, Feld, Menü, Regler) in RossFont füllen den `rossgui`-Baum; Fokus-Ansage + i18n live | Host/QEMU: dieselbe Aktion über **alle vier Bedienwege** (Tastatur/Maus/Sprache/Screenreader) wirkt bis aufs Byte; ungeprüfter Baum erreicht den Compositor nie | ⏳ |
| **M20-6** · **Sitzungs-Alltag** | Anmeldung → Desktop-Übergabe, Startmenü/Taskleiste als Alltagseinstieg, App-Start per Klick | QEMU: Boot → Anmeldung → Desktop → App aus dem Startmenü per Maus **interaktiv**, ganz ohne QMP-Rateversuch | ⏳ |

**Reihenfolge:** erst Loop (M20-1), dann Zeiger (M20-2), dann mehrere Fenster
(M20-3), dann echte Prozesse (M20-4), dann das Toolkit (M20-5), dann der Alltag
(M20-6). Jeder Schritt ist in QEMU sichtbar, bevor der nächste beginnt — so
„arbeitet man sich langsam hin".

## Bezug zu Bestand und Toren

- Setzt auf M3/M5 (Display/Compositor/Multihead), M5-Login, `rossgui`-Baum,
  `rossmod`-Lifecycle/IPC auf. **Nutzt** M15 (Start nur aus beglaubigter
  Quelle), M14 (Fund/Crash im Journal), M18 (Maus), M19 (Anzeige zur Laufzeit)
  — aber **kein Paket wartet darauf**: in QEMU fährt der Loop schon auf virtio.
- §21 bleibt tragend: die vier Bedienwege sind ab M20-5 keine Behauptung mehr,
  sondern messbar.

## §13-Tor (Audit vor Abnahme von M20)

1. **Keine neue Vertrauensgrenze:** App-Start geht über M15-Pforte; nichts
   Unbeglaubigtes erhält ein Fenster.
2. **Isolation:** ein App-Absturz/kill darf den Desktop **nie** zum Panic
   bringen (Muster M6-Tor F5: `checked_*` an allen Gast-/App-gesetzten Werten).
3. **Kein unsafe außer an Eingabe-/GOP-Naht,** dort handgeprüft; Kernel **und**
   Apps bleiben `no_std` + `forbid(unsafe_code)`; **kein Fremd-Crate** (Eigenbau).
4. **Ressourcen hart gekappt:** Fenster-/App-Anzahl, Zeiger-Puffer,
   Ereignisschlange mit Obergrenze; ein Sturm an Eingaben bläht nichts auf.
5. **Vier Bedienwege gleichwertig (M20-5):** keine Aktion hängt an einem
   Mausereignis allein; `prüfen()` lässt einen ungleichen Baum nie durch.
6. **Pixel-/Screenshot-Beweis echt:** Screenshot wird hostseitig auf Goldpixel
   geprüft — der Desktop ist gemessen, nicht nur behauptet.

## Leitplanken (RosS-Kurs — unverrückbar)

- **Der a11y-Baum ist die Oberfläche** — kein Parallel-System; RossFont-Widgets
  füllen ihn, ersetzen ihn nicht.
- **Lizenzrein — kein Fremd-Crate** — das Toolkit ist **Eigenbau** (Entscheidung 1);
  Kernel und Apps bleiben `no_std`.
- **keine Schein-Abnahme** — jeder Schritt braucht einen echten QEMU-Lauf.
- **M9/M10/M11-Rest** (Vulkan-Vollbild, Blank-Metal, AMD-V) bleibt Hardware-Parker.

## Ein-Satz-Fassung

*M20 macht Ross' Desktop von einer einmaligen Vorführung zu einer durchgehenden,
bedienbaren Sitzung — Ereignis-Loop, Maus, überlappende lebende Fenster,
beendbare App-Prozesse und ein **Eigenbau-Toolkit** am bestehenden a11y-Baum — in
kleinen, in QEMU einzeln bewiesenen Schritten, ohne eine einzige neue
Vertrauensgrenze.*
