# M3-2: Compositor — `rossdisplay` mit eigenem 5×7-Font

§13 verlangt für M3 den Desktop; bevor der Kernel ein einziges Pixel an
den Framebuffer liefert, muss die **Mallogik** host-bewiesen sein:
Zeichnet Ross wirklich das, was er meint? `rossdisplay` ist die reine
`no_std`-Kompositionsschicht — Font, Fläche, Fensterstapel — und die
Goldproben verlangen **benannte Pixel an benannten Stellen**, nicht
„irgendwas wurde gemalt“.

## Die drei Stücke

- **`font`** — ein handgezeichneter 5×7-Bitmap-Font, kein geliehener:
  druckbares ASCII (0x20..0x7E) plus Ä Ö Ü ä ö ü ß. Zelle = 6×8 Pixel
  (1 Spalte/Zeile Luft). Das **oberste Bit einer Zeile ist das linke
  Pixel** — diese Regel macht jeden Glyphen testbar. Nicht im Vorrat →
  [`ERSETZUNG`], ein gefülltes Rechteck: ein unbekanntes Zeichen ist
  **sichtbar**, nie ein verschwindendes Nichts (§21).
- **`flaeche`** — linearer RGBA-Puffer (`Vec<u8>`). Griffe: `setze`,
  `pixel`, `rechteck`, `rand` (1px), `text` (mit `\n`). **Alles schneidet
  am Rand ab**: der Index läuft in `usize` mit `checked_mul`, ein
  Fenster über dem Rand verliert Pixel, nicht das System.
- **`stapel`** — Fenster von hinten nach vorn gemalt; Ids eindeutig;
  **Fokus ist immer eine echte Fenster-Id** und wandert beim Schließen
  zum Vordersten. `klicke(p)` trifft das vorderste Fenster, das den Punkt
  enthält — *was man sieht, trifft man*. `fokus_weiter` pflegt den
  Tastatur-Ring (§21: Bedienweg ohne Maus).

## Warum ein eigener Font?

Lizenzreinheit (GPL, keine Fremd-Assets — dieselbe Regel, die Ross gegen
fremde Crates schützt) und Determinismus: gleicher Buchstabe, gleiche
Pixel, auf jedem Rechner, ohne Cache. Ein echter Outline-Font kommt mit
M3-3 (GOP-Zeit); die 5×7-Menge ist die **Beweisgrundlage**, auf der die
Pixel-Tests stehen.

## Die Goldproben (`tests/pixelprobe.rs`, 10)

- `glyph_zeichnen_erwartete_pixel` — `!` malt Strich, Lücke, Punkt an
  exakt bekannten Stellen.
- `text_rueckt_pro_zelle_und_kennt_umlaut_und_ersatz` — `ö` setzt die
  Punkte (1,1)/(3,1), `Ω` (nicht im Font) füllt die Ersatzzelle lückenlos.
- `glyphen_sind_vollstaendig_fuer_druckbares_ascii` — jeder Codepunkt
  0x20..0x7E existiert **und** belegt keine Bits rechts der 5er-Zelle.
- `rand_malt_nur_die_kanten`, `setze_ausserhalb_schneidet_ab_ohne_panic`.
- `stapel_malt_von_hinten_nach_vorn` — Überlappung zeigt das Vordere;
  roter Körper hinten bleibt wo vorn nichts ist.
- `fokus_ist_immer_das_vorderste_und_ring_strahlt` — Goldring folgt dem
  Fokus über Klick/Schließen; `nach_vorne` ist Anheften **ohne**
  Fokuswechsel.
- `tab_pflegt_den_fokus_ring` — `fokus_weiter` rotiert und schließt den
  Ring.
- `fenster_sind_eindeutig…`, `titel_text_erscheint_im_band` — der Titel
  wird in TEXT-Weiß aufs Schieferband gemalt, Querbalken-Pixel zählen.

## Grenzen (bewusst)

- Kein alpha-blendendes Compositing, keine abgerundeten Ecken — Ross
  malt kantige Rechtecke; alles andere braucht M3-3 mit echtem GOP.
- Kein Font-Kerning: starre 6-Pixel-Zelle (Determinismus vor Schönheit).
- Der Inhalt (Bäume aus `rossgui`) wird erst in M3-3 in die
  `körper_rect`-Fläche gemalt; hier lebt nur die Hülle.
