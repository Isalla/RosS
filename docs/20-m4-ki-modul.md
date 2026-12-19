# M4 — KI-Modul (CPU-only): Arbeitspakete

Ziel aus docs/00 §13/§22: **`ai.inference` (CPU-only) + Modell-Store +
Auswahl**; ab hier sind Screenreader und Sprachsteuerung (§21) möglich.
Andocken muss in beiden Formen (§22): Ross-nativ über den Broker (Ports,
Capability `ai.inference`, befristete Session, Quota) und OpenAI-kompatibel
(Loopback-Endpunkt) — derselbe Vertrag, zwei Türen.

## Die Ersetzung, ehrlich benannt

docs/00 nennt als Backend „llama.cpp". Das ist C/C++ und widerspricht den
Ross-Gesetzen (keine Fremd-Crates, keine Fremd-Bauten, GPL-3.0-only im
Workspace — § „Werkzeuge"). Ross baut deshalb, wie bei jedem Treiber seit
M0, **den Mechanismus selbst**: ein Inferenz-Kern in Rust, der das
**llama-kompatible GGUF-Format** liest und die llama-Architektur
(RMSNorm, RoPE, GQA, SwiGLU) auf CPU ausführt. Was „llama.cpp" heißt,
bedeutet für Ross: **gleiche Modelle (GGUF), gleicher Vertrag (Port),
eigene Maschine.** Ein echter llama.cpp-Fremdbuild bleibt möglich, sobald
der Nutzer ihn freigibt — er wäre dann ein Modul wie jedes andere; die
Abnahme hängt nicht daran.

## Arbeitspakete (Reihenfolge ist Pflicht)

| # | Paket | Beweis |
|---|---|---|
| M4-1 ✅ | **GGUF-Container-Leser** (`rossai::gguf`): Kopf, KV (alle 13 Werte, verschachtelte Listen), Tensor-Tafel; streng, panikfrei, grenzübprüft | Host-Goldproben (10): Roundtrip, Stutzen auf jeder Bytegrenze, Bit-Fehlwurf, übertriebene Zahlen, Fremdfassung |
| M4-2 ✅ | **Quanttypen** (`rossai::quanten`): Blockgrößen und Entpacken F32/F16/Q4_0/Q4_1/Q5_0/Q5_1/Q8_0, IEEE-Halb inkl. Subnormalen; K-Quanten und IQ-Typen mit benanntem Grund gesperrt — ein erratener Blockabstand wäre schlimmer als eine Absage | Host-Goldproben (14): jeder Block von Hand gesetzt, jeder Wert von Hand gerechnet; Stutzen, Umlaufschutz, Sperrliste. Nebenbefund im Test: Q5_1 las die Nibbles anfangs zwei Stellen zu früh (min überlappend) |
| M4-3 ✅ | **Stueckler + Zaehler** (`rossai::bpe`): Vokabel aus `tokenizer.ggml.*` (Tokens, Scores, Typen, added_tokens); handgeschriebener Zerlege-Automat nach llama-Sitte ohne Regex-Engine (Wortfolgen, Ziffern in Dreiergruppen, Han-/Satzzeichen einzeln, Raum als `▁`-Schiene); Zahlwerk mit laengstem Treffer im Byte-Trie, Vorzug fuer Steuer-/Nutzer-/eingefuegte Stuecke, Byte-Fallback `<0xNN>`; zwei llama-Sitten als Grenze gepinnt (fuehrender Raum, literales U+2581) | Host-Goldproben (15): Roundtrip ueber 14 Muster inkl. Umlaute/Emoji/CJK, jedes der 256 Bytes, Pinntests der Stueckelung, Determinismus, neun benannte Bau-Fehler, Bit-Fehlwurf ohne Panic |
| M4-4 ✅ | **Vorwärts-Pfad** (`rossai::vorwaerts`, `rossai::math`): Embedding, RMSNorm, RoPE (rotate_half), GQA-Attention, SwiGLU-FFN, Output-Kopf; llama-Bauart streng am Metadatum geprüft, geteilte Ausgabe ohne `output.weight`; eigene Fluss-Bibliothek (Wurzel, e-Kraft, Logarithmus, Sinus/Cosinus) aus Kern-Operation und Reihengliedern — feste Summenordnung, damit Logits bitgenau wiederkehren | Host-Goldproben (20): seediertes Mini-GGUF, Logits zweimal bitgenau gepinnt — eine unabhängige f64-Referenz bestätigt dieselbe Rechnung (Abweichung ≤ 1,3e-7); Q4_0-Reihe = entpackte F32-Reihe bitgleich; Nullgewichte-Handrechnung (1/√(1+ε)); elf benannte Fehlerpfade; Flusswerk ≤ 2 ulp gegen die Host-Referenz |
| M4-5 ✅ | **Sammler + Schleife** (`rossai::sammler`): gierige Wahl (Gleichheit: niedrigste Kennung) und temperatur-getopft (Weichmax uber der Spitze, Wurf gegen die Verteilungsfunktion, Stufe 0 = gierig); festgelegtes Würfelwerk (xorshift64, Saat 0 gewandt); Schleife mit fuenf immer erreichbaren Grenzen — Abschieds-Token, Winkeleisen (`AtomicBool`), Schrittbudget (hart gekappt), Zeitbudget (Uhr kommt als Geber vom Aufrufer), voller Schlauch; Vokabel liest `eos_token_id` (falscher Wert/Art benannt) | Host-Goldproben (13): Würfel- und Sammlerfolgen bitgenau gepinnt; Verteilungs-Bote (10 000 Wuerfe treffen die Weichmax-Zahlen auf 2 Prozent); Schleife zweimal identisch; wahnwitziges Budget bei stehender Uhr terminiert am Schlauch; Abbruch sofort und unterwegs; Abschied fertig ohne sich selbst; fremde/leere Anfange benannt |
| M4-6 ✅ | **Modell-Store + Auswahl** (`rossmodell` + Kernel `mod.modelle`): `/Modelle` auf der Btrfs-Root wie `/Pakete`; der Kopf wird gelesen (Größe, Bauart, Wortschatzlänge, Tensorgewichte bleiben auf der Scheibe), unlesbares Bild wird benannte Ablehnung; Auswahl nur für getragene Bauart (llama), Fehlgriff lässt den Stand heil; CLI `modell liste/zeigen/setzen` (§18-Parität) und Auswahl-Karte — dasselbe Wort aus einem String; `scripts/mkbtrfs.py --modelle` bettet das Mini-GGUF ein (Goldbilder ohne Flagge bytegleich) | Host-Goldproben (12): Plattenweg durch dieselbe Kette wie der Kernel (Python-Bild ↔ Rust-Leser), Parität zeigen/setzen/Kartenwort auf Substring-Ebene gepinnt, Müll-/Kappen-/Fremdbauartpfade; Kernel green auf x86_64-unknown-uefi. **Boot-Beweis (Store-Zeile, Karte) beim M4-Gate im Volltrieb** — boot-qemu.sh bekommt dort `--modelle` und die Modellzeilen in der grep-Liste |
| M4-7 ✅ | **Port `ai.inference`** (`rossai::dienst`): befristete Broker-Sitzung, Erststart-Consent (welches Modell, nur lokal — §20) mit Widerruf als Rückweg, Quota Token/Minute je Kennung (feste Minuten, Uhr kommt als Geber vom Aufrufer); Kappe gegen Kennungs-DoS (Sitzungen/Bücher 64, Consents 32, Name 255 = Btrfs-Länge, Bitte 4096); jede Antwort eine Zeile, Ablehnung mit `nein:` und Grund, nie Panik, nie Schweigen | Host-Goldproben (13): Antrag und Rückweg durch den echten rossmod-Broker (Dock ohne `ai` → `Denied` + `last_denials`), Sitzungsfrist hart gepinnt, Consent-Kette frei/abgelehnt/widerrufen mit stilllem Redner, Quota-Stopp mit Neuführung der Minute, Zählung je Kennung, Sättigung statt Überlauf (usize::MAX-Meldung), Rednerwort unverändert und quotafrei bei Fehlanzeige, Kein-Modell-Weg höflich |
| M4-8 ✅ | **OpenAI-kompatibler Endpunkt** (loopback über rossnet-TCP): `POST /v1/chat/completions` → Antworten-JSON; **Host-Teil ✅**: `rossnet::http` (HTTP/1.1-Leser mit Kappen 8 KiB/1 MiB/64 Zeilen, Chunked-Absage, LF-Milde; Antwort-Schreiber mit `Connection: close`) + `rossai::json` (RFC-8259-Leser mit Schachtelkappe 64, Surrogate-Paaren, führender-Null-Absage; Pflichtflucht-Schreiber) + `rossai::endpunkt` (chat.completion → Dienstpforte; jede Dienstwort-Übersetzung gepinnt: 200/400/403/404/405/429/500). Antwort = Daten, nie Befehl (§22-Hauptprobe: eine Bitte im Gewand eines Ross-Griffs bleibt Text — kein Consent fällt, kein Modell wechselt). **Lausch-Mechanik ✅**: `rossnet::lausch` (Minimal-TCP-Server über die Segmente aus `paket`: eine Verbindung, exakte Stand-Quittungen, Doppel-Bestäfigung bei Lücken, Speisefenster 16 KiB mit Null-Meldung und Öffnungs-ACK, Gast-FIN lässt die Bitte lesbar, RST zerreißt alles — ein SYN ins offene Zimmer wird RST; 10 Goldproben). **TCP-Ringwege ✅** (Teil 2b): `Steuerwerk::tcp_abschicken`/`tcp_abholen` mit **eigenem Feld** (kein Leihgabe-Puffer), RX-Puffer 256→2048 B (`RCTL_SZ_2048`) — ganze HTTP-Rahmen durch den Ring; Fremdverkehr still als Ballast. Rundlauf-Beweis am Mock: Gast-Drehbuch (SYN, ACK, POST über die alte 256er-Mauer, FIN) bytegenau durch den echten e1000-Ring, Antwort als PSH-Stücke retour (5 Rahmen, ISN gepinnt). **Echter Redner ✅**: `rossai::sprecher` — GGUF-Bild als `Redner` des Dienstes (`kode` → Schlauch → gierige Schleife, Zählung nur der gesammelten Token; 5 Goldproben mit sprechbarer Vokabel: nackte Silbe am Anfang, Schienenform im Strom — Tensor-Realität unverändert). **Kernel-Andock ✅ (Teil 2b-2)**: `mod.netz::ki_nachweis` — zweiter Netz-Besuch (Sperrliste zuerst), `modell_nachweis` reicht die vollen Bildbytes weiter, Consent offen durch die Dienstpforte, Pumpe bis Gast-FIN oder ehrlos nach 120 s; `mkbtrfs.py --modelle` baut jetzt das VOLLE Mini-GGUF (Port des Rust-Baumeisters, Tensor-Tafel, sprechbare Silben) als regulaeres Extent; `bild_pfad` spricht das Python-Bild durch den echten Redner (Zweitbau trifft Erstbau). **ARP-Antwortgeber ✅**: `Steuerwerk::eingang_abholen` (ARP-Rundfrage und TCP-Segment an einem Cursor — keiner frisst dem anderen Ballast) + `antworte_arp`; Nebenbefund aus dem QEMU-Spiegel: BAM ist dort **Bit 15** (Ross setzt Bit 15|27 — Modell und Datenblatt), und `RCTL_SZ_2048` ist die **Nullstellung** des BSIZE-Feldes (der fruehere Wert 0x0002_0000 haette bei QEMU nur 512 Byte gelassen) — Mock-Mapping auf `e1000x_rxbufsize`-Tabelle gezogen. **Ring-Cursor beim zweiten Gast ✅**: RDH ueberlebt das Abschalten (QEMUs RST-Schreibung ist dafuer blind), und zwei Besucher desselben Controllers (UDP-Beweis, dann KI-Dienst) suchten die neuen Rahmen hinter dem alten Cursor — `anschalten` nullt jetzt RDH (Linux-Sitte), Mock-Probe `zweiter_gast_startet_beim_ersten_descriptor` haelt den Absturz fest. **Boot ✅**: der Wirt-POST geht durch hostfwd durch den echten Stapel (Treiber → Ring → Lausch → http → endpunkt → dienst → sprecher) — „KI-Beweis: 200 OK — 72 Bytes Bitte, 282 Bytes Antwort", chat.completion-JSON mit Modellwort und `choices` beim Wirt. Sonde kausal nach `consent frei` (ein SYN vor dem Anschalten der Pumpe haelt bis zum Client-Timeout — die Antwort ginge an eine Leiche). Draht-Kopie (filter-dump, 95 Rahmen): 0 Pruefsummenfehler, Handshake bis FIN-Rueckbau; SLIRP hat keinen Echo-Dienst auf Port 7 — die ausbleibende M3-4-UDP-Antwort war Gateway-Dienst-Mangel, kein Treiberfehler. | Host: Leser/Parser/Lausch-Goldproben ✅ (http_gold 9, endpunkt_gold 11, lausch_gold 10, Ring-Rundlauf ✅, ARP-Probe ✅, inkl. Draht-zu-JSON-Vollbild); Boot ✅ |

Abnahme M4 = M4-1 bis M4-8 bewiesen (Host-Tore + Volltrieb-Tore) +
Gate (§13). Screenreader/TTS/STT (§21) sind **Folge** von M4, nicht Teil
der Abnahme — „ab hier möglich" steht in docs/00, und die Modelle dafür
(piper-artige Stimmen, Whisper-artiges STT) folgen als M4-Anträge des
Nutzers oder mit M5.

## Gate M4 (§13) — Sicherheits-/Bug-Check des Zuwachses

Prüfstand: M4-1…M4-8 (11 123 Zeilen Zuwachs), Fokus: unvertraute Eingaben
(GGUF-Bild, HTTP-Draht, JSON-Leib, TCP-Segmente) auf Überläufe, Index- und
Allokationslöcher, Fehlerpfade, Skripte. Befunde und Behebungen:

| Fund | Klasse | Behebung |
|------|--------|----------|
| F1 — die KI-Pumpe sammelte `strom` ohne Kappe (der Lausch deckelt nur *ungelesene* Bytes; ein Gast ohne Kopf-Ende hätte bis zum Allocator-Tod gemüllt) und parste nach jedem Misserfolg erneut über den ganzen Strom (quadratische CPU) | Allokation/Fehlerpfad, **fern** | Sammel-Kappe `STROM_MAX = KOPF_KAPPE + KOERPER_KAPPE` in der Pumpe; überschießende Bitte wird vollendet, benannt gemeldet und die Verbindung geschlossen; nach `Misslungen` sammeln und parsen aus |
| F2 — ein einziges missgebildetes TCP-Rahmen (IHL-Trick, Wackel-Prüfsumme, Randlänge) beendete die Pumpe per `break` — Dienst weg für den Rest des Bootes | Verfügbarkeit, **fern** | Schad-Rahmen sind Ballast: Zähler `Schad`, Meldung dreimal, weiterpumpen; Abbruch nur noch am Geräte-/Ringfehler |
| F3 — GGUF-Listentaler: Byte-Deckung allein lässt 1 Eingabebyte → 32-Byte-`Wert` (60-MiB-Bild ≈ 2 GiB) | Allokation | Wertetat `WERT_ETAT = 1<<20` über alle Werte, Paare und Tensoren des Bildes; überzähliges Bild ist benannter Fehler, nie Allocator-Tod; zwei Goldproben |
| F4 — `/Modelle` hatte eine Kappe je Bild, keine für die Summe (40×64 MiB ≈ 2,5 GiB) und klonte das gewählte Bild doppelt | Allokation | `GESAMT_MAX = 128 MiB` Gesamtetat der Ablage (benannte Warnung statt Lesen); das gewählte Bild wird aus der Fundliste **herausgeholt** statt geklont |
| F5 — die Bitekappe griff erst nach `split_whitespace` und `join` (1 MiB-Leib baute erst ~10 MiB Felder + Join-Klumpen) | Allokation | `STOFF_KAPPE = BITTE_KAPPE + 64` an der Diensttür; der Endpunkt prüft `bitte.len()` vor dem Aufbau des Dienstoffes (`400 bitte_zu_lang`); zwei Goldproben |
| F6 — `Content-Length : 5` (Leerlauf um den Doppelpunkt) wurde per `trim()` geglaubt — Schleichpfad hinter einem strengen Frontend | Protokoll | Headername mit Leerlauf um den Doppelpunkt wird hart abgelehnt; die LF-Milde bleibt bewusste Entscheidung (dokumentiert); Goldprobe über drei Leerlauf-Varianten |
| F7 — nach Gast-FIN behielt der Lauscher ungelesene Bytes; der nächste SYN hätte dem neuen Gast das alte Stuben vor den Kopf gesetzt | Protokoll | Neuer SYN räumt `eingang`/`gelesen` (Goldprobe: neue Verbindung sieht altes Stuben nicht) |
| F8 — `1e999` wurde still zu `inf` (Rust parst überreiche Exponenten durch) | Grenzwert | `is_finite`-Prüfung: ausser Reich ist benannt; Goldprobe |
| F9 — der Volltrieb fand es: die Auswahl-Karte wird auch bei leerem Lager geblitt — ihr Vollflächen-Blt übermalte im Boot 1 die Filmkarte, die als letzter Blt den M3-5/M3-6-Bildbeweis trägt | Abnahme/Bild | Karte zeigt das Bild nur, wo eines im Lager liegt; die Absage bleibt bei leerem Lager auf Konsole und Protokoll (wortgleich §18) |

Dazu der Baukasten selbst: **`[profile.release] overflow-checks = true`**
in der Workspace-Wurzel — der Release-Kern (UEFI) wickelte bisher still
zusammen; jetzt meldet die Panik des `uefi`-Crates auf Konsole/Serial.
Alle 451 Tests laufen zusätzlich komplett im Release-Profil (kein
überlaufender Pfad). QEMU-Registerbefunde (BAM Bit 15, `RCTL_SZ_2048` als
Nullstellung, RDH-Null) sind im M4-8-Feld festgehalten. Die Draht-Kopie
des Boot-Beweises (95 Rahmen) trägt 0 Prüfsummenfehler; der M3-4-Nebenbefund
„keine UDP-Antwort" ist als SLIRP-Dienstlücke auf Port 7 aufgeklärt.
Der Volltrieb nach der Härtung: **M0 ERFOLG** — alle Selbsttests, alle
Bildbeweise (Goldring, Karten, Schlusskarte: Pixel ja) und die
KI-Kette (`Schad 0`) in einem Durchlauf, 2026-12-19.

## Ehrliche Grenzen

- **CPU-only heißt langsam**: unter QEMU-TCG läuft ein Mini-Modell
  deterministisch, ein 1-MiB-Fixmodell ebenfalls; ein reales
  Assistant-Modell (≥ 0.5 B Parameter) braucht echten Blechbau oder M5.
  Die Tore beweisen die MECHANIK, nicht die Modellgüte — wie bei der
  Krypto (docs/08): Struktur real, Inhalt austauschbar.
- **Kein Modell-Download in M4**: Modelle kommen wie Pakete über Scheibe
  und Depot ins Bild; Netz-Weg (§9) braucht erst die Freigabe der
  Krypto-Backend. Ein Modell ist ein Datenpaket, seine Pruefung laeuft
  ueber dieselbe Kette wie ein Modul (Ross-Container, GGUF-Rumpf).
- **Quota ist Budget, nicht Sicherheit**: sie schützt die Wandzeit, nicht
  den Speicher gegen jedes Modell; das Seitenkonto (docs/09) bleibt die
  harte Grenze.
