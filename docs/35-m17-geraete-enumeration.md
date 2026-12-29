# 35 — M17: Geräte-Grundlage — PCI-/ACPI-Enumeration + Treiber-Bindung (M10-1/2 in QEMU)

**Geöffnet 2026-12-26 — geplant (Spur „echtes Gerät", startet nach der
Sicherheitskette M14–M16).** Diese Tafel **entkoppelt die QEMU-abnehmbare Hälfte
der V2-Hardware-Spur** von der echten Maschine. docs/25 sagt es ausdrücklich:
*„QEMU stellt genau diese echten PCI-Geräte bereit, also sind M10 und M11-1 im
QEMU gültig abnehmbar; nur Vulkan-Vollbild und Blank-Metal-Boot brauchen den
echten AMD-Rechner."* Der aktuelle QEMU-Boot (`-machine q35`) hängt aber noch
**durchgehend an virtio** — die echten PCI-Treiber sind nie angebunden worden.

## Warum jetzt (die eine Lücke)

Ross erkennt Geräte heute **zur Compile-Time / per virtio-Konvention**, nicht per
**Enumeration**: kein ACPI-Tabellen-Parser, kein PCI-Bus-Walk, keine Bindung nach
Vendor/Device/Class. Damit bleibt die ganze V2-Spur (echte Anzeige, AHCI, USB-HID,
IOMMU) ohne Fundament. M17 legt dieses Fundament — **vollständig in QEMU (q35)**
abnehmbar, ohne dass ein echtes Blech nötig wäre. Die geparkten Hardware-Punkte
(Vulkan-Vollbild, Blank-Metal, AMD-V) bleiben unberührt.

## Grundlegende Entscheidung (festgelegt)

- **Reines Parsing + Bindung, kein unsafe über necessary hinaus:** ACPI-Tabellen
  werden **grenz- und prüfsummengeprüft** gelesen (fail-closed bei fehlerhafter
  Checksumme/Länge), PCI-Konfiguration über 0xCF8/0xCFC (bereits im Gast-Käfig bekannt).
- **Inventar zuerst, Verhalten später:** M17 **meldet** nur ein Inventar (Serien-
  log + Konsole) und **bindet** Treiber nach IDs; echter Geräte-I/O ist M18/M19.
- **virtio wird *eine* Bindung unter vielen**, nicht der Sonderweg — der
  Gerätetausch-Beweis verlangt, dass derselbe Treiber-Code ein anderes q35-Gerät
  bindet, ohne Compile-Time-Wechsel.

## Die Arbeitspakete

| Paket | Inhalt | Abnahme | Stand |
|---|---|---|---|
| **M17-0** · **Fundament-Crate `rossinventar`** | Reine no_std-Logik ohne I/O: `akpi` (RSDP-/Tafelkopf-Prüfung: Grenze → Kennung → Länge → Prüfsumme, benannter `Grund` bei jedem Fehlweg), `pci` (Konfigraum-Scheibe: Kopf, BAR-Plan inkl. 64-Bit-Partner, BAR-Deutung, Capability-Kette mit Kappe), `bindung` (Treiber-Tafel nach Vendor/Device/Class, erste Zeile gewinnt; `Karte`/`Inventar` mit Reportzeilen) | Host: 37 Prüfungen — kaputte Prüfsumme/abgeschnittene Tafel/falsche Kennung ⇒ benannte Absage, kein Panic; Selbstbezug und Riesenketten in Capability-Ketten verkürzt die Kappe; kein `unsafe`, keine Fremd-Crate | ✅ 2026-12-29 |
| **M17-1** · **ACPI- + PCI-Enumeration (M10-1)** | ACPI-Tabellen parsen (Grenzen/Prüfsummen geprüft), PCI-Bus-Walk, Geräte nach Class/ID; Inventar-Report auf Seriellog + Konsole | QEMU (q35): Inventar listet nachweislich die q35-Geräte (host bridge, `ich9-ahci`, `ich9 usb`, `intel-hda`, `e1000`, secondary-vga); fehlerhafte Checksumme/abgeschnittene Tabelle ⇒ fail-closed, kein Panic | ✅ 2026-12-29 |
| **M17-2** · **Treiber-Bindung nach IDs (M10-2)** | Treiber registrieren (Vendor/Device/Class), binden zur Bootzeit; **Gerätetausch-Beweis**: identischer Code bindet anderes Gerät | QEMU: ein als `if=virtio` und einmal als echtes PCI-Gerät angebotenes Gerät wird von **derselben** Bindung erkannt; Test vertauscht Geräte und erwartet dieselbe Zuordnung | ✅ 2026-12-30 |

## M17-0 — das Fundament-Crate `rossinventar` (geliefert 2026-12-29)

Das Crate ist **bewusst IO-frei**: es sieht ACPI-Tafeln und Konfigräume nur als
Byte-Scheiben, die die Kernel-Naht (M17-1) vorliest. Damit liegen alle
§13-Entscheidungen, die das Inventar betreffen, hinter Host-Prüfungen:

* **Tor 1 (Prüfsummen fail-closed):** `akpi::tafelkopf` und `akpi::rsdp`
  prüfen Grenze → Kennung → Länge → Quersumme, in genau dieser Reihenfolge;
  jede Verletzung ergibt einen benannten `akpi::Grund`
  (`ScheibeZuKurz`, `KennungFremd`, `LaengeUnstimmig`, `PruefsummeFehlt`,
  `EintragsRiss`, `EintragNull`, `EintragSuechtig`) und ein leeres Ergebnis.
  Die XSDT-Einträge werden **nur nach bestander Kopf-Prüfung** gedeutet.
* **Tor 2 (grenzgeprüft):** jede Adressarithmetik in `pci` ist `checked_*`
  oder Scheiben-grenzengeprüft; die Capability-Kette hat äußere Kappe (40)
  und bricht bei Selbstbezug, Ausreißer und Kennung 0; 64-Bit-BARs verbrauchen
  ihren Partner-Slot im Plan nie einzeln.
* **Tor 3:** kein `unsafe` im ganzen Crate, keine Fremd-Abhängigkeit.
* **Tor 4 (Daten, kein Code):** `Inventar` zählt, benennt und formatiert nur;
  kein Fund löst hier Ausführung aus.
* **Grundlage für Tor 5 (Tauschbeweis):** `bindung::treiber_tafel()` bindet
  **nach Klassen, nicht nach Vendor-Sonderwegen**; die Prüfung
  `tauschbeweis_dieselbe_zeile_fuer_beide_netze` hält fest, dass e1000
  (8086:100E) und virtio-net (1AF4:1041) von derselben Zeile `netz` getroffen
  werden. VGA (03h/00h) bleibt Absicht **ohne** Bindung — der GOP-Kopf gehört
  der Firmware (M5-1-Lehre); Ross' Bildwerk ist 03h/80h.

Benennung der Bindungen (Report, ASCII): `nvme`, `ahci`, `masse`, `netz`,
`bildwerk`, `ton`, `usb`, `bruecke`. Reportzeile je Gerät:
`  bb:gg.f hhhh:pppp <Klassenname> — Treiber 'x' [mem32 0x…+…, io 0x…+…]`,
darunter die Zusammenfassung `Inventar: n Geraete, m gebunden — …`.

## M17-1 — die Kernel-Naht + QEMU-Beweis (geliefert 2026-12-29)

Die Naht in `kernel/src/main.rs` (`mod inventar`) liefert nur Rohe Bytes —
gedeutet wird ausschließlich im Crate (seit ihr: **42** Host-Prüfungen):

* **ACPI über die UEFI-Config-Tafeln:** der RSDP kommt aus dem `ACPI_20`-Eintrag
  (Rückfall: `ACPI_GUID`), Scheibe mit Kappe 256. `Rsdp::wurzel()` wählt: Fassung ≥ 2
  und Zeiger ≠ 0 ⇒ XSDT (64-Bit-Sätze), sonst **RSDT** (32-Bit-Sätze, dafür ergänzt:
  `rsdt_eintraege`). Tafel-Scheiben bis Kappe 64 KiB; jede Absage nennt ihren Grund
  in der `akpi:`-Zeile. QEMU-Lehre: OVMF meldet Fassung 0/RSDT — wer den RSDT nur
  *benennen*, aber nicht *lesen* wollte, fiele auf der ersten echten Maschine um.
* **PCI über EFI-PciIo:** `nvme::PciIo` ist um `cfg_wort`, `cfg_schreiben` und `sitz()`
  verallgemeinert; jeder BAR wird mit den bekannten Ist/Maske-Paaren vermessen
  (io `0xFFFF_FFFD`, mem32 `0xFFFF_FFF0`, mem64 `0xFFFF_FFF4`/`0xFFFF_FFFF`) und der
  Ist-Wert **sofort zurückgeschrieben** — die Naht deutet, sie erfasst nichts (§17).
* **Klassen-Lehre des ersten Boots:** PCI Spec 4.1.5 — Offset 09h ist Prog IF,
  0Ah Sub-Class, 0Bh Base-Class. Das Crate hatte 09↔0B vertauscht; damit waren
  Klassen-Tripel und Bindungen falsch (`masse` hing an der LPC-Brücke). Kein Host-Test
  hat das erwischt — **die echte Firmware ist die bessere Prüferin.**
* **Harness `scripts/gervat-qemu.sh`:** q35 mit festgenageltem Gerätebestand (nvme,
  e1000, ich9-ehci/uhci, intel-hda, secondary-vga neben std-VGA) und harten Asserts:
  ACPI-Zeile mit `geprueft == genannt` und **0 Absagen** (FACP in der Liste), PciIo-Walk
  mit **0 Verwurf**, Klassenbindungen `nvme/ahci/netz/ton/usb/bruecke/bildwerk`, und
  beide Köpfe von Vendor:Device 1234:1111 binden **verschieden** — 03/80 bindet,
  03/00 nicht (GOP bleibt bei der Firmware; die Klasse entscheidet, nie die Kennung
  allein) — plus „11 Geraete, 9 gebunden" und durchlaufender Boot bis zum
  Journal-Report ohne `[PANIC]`.

**Weiter mit M17-2:** Bootzeit-Bindung im Treiber-Registry + **Gerätetausch-Beweis**
in QEMU (derselbe Bindungscode auf e1000 ↔ virtio-net, Geräte vertauscht).

## M17-2 — Fähigkeits-Registry + Gerätetausch-Beweis (geliefert 2026-12-30)

M17-2 trennt zwei Fragen, die vorher an neun Stellen als eine galten: **Bindung**
(wem gehört ein Gerät nach Klasse — `treiber_tafel`) und **Fähigkeit** (kann der
*gebaute* Treiber-Code das konkrete Blech antreiben — neu `faehigkeits_tafel` mit
`kann_treiben(treiber, kopf)`). Die Bindung bleibt wohlwollend (sie meldet das
Gerät), die Fähigkeit entscheidet hart (sie lässt nur gebauten Code an
Register-Griffe):

* **Fähigkeits-Zeilen (nur was erwiesen ist):** `nvme` = Klasse 01h/08h/Progif 02h
  und `ton` = 04h/03h/00h — beide herstellerspezifikationsgetrieben, vendor-blind;
  `netz` = **allein** `8086:100E` (Ross' Netz-Code ist e1000-Erkenntnis) und
  `bildwerk` = `1234:1111`. Wer keine eigene Zeile hat (`bruecke`, `ahci`, `usb`,
  `masse`), kann auch nichts antreiben: `kann_treiben` ist nie ein Blindgriff.
* **Die Bootsentscheidung liegt ab:** der Walk leakt das Inventar wie das Journal
  (`BESTAND`), `inventar::angesprochen(treiber, schacht)` antwortet mit `Bescheid`
  (`Anmelden`/`AndererTreiber`/`KeinTreiber`/`OhneHand`/`NichtImInventar`/
  `KeinInventar`), `schleusse()` destilliert daraus den `Durchlass`
  (`Los`/`Still`/`Absage(Text)`) für jede Treiber-Schleife. Fail-closed: ohne
  aufgenommenes Inventar fährt **kein** Treiber — die `KeinInventar`-Absage nennt
  ihren Namen. Die neun `ist_*`-Filterstellen sind alle umgestellt;
  `ist_nvme`/`ist_hda`/`ist_netz`/`ist_bildwerk` und die `KLASSE_*`-Konstanten sind
  **entfernt** — kein Treiber deutet mehr selbst am Konfigraum (§17).
* **Gerätetausch-Beweis `scripts/tausch-qemu.sh`:** zwei q35-Boots mit vertauschten
  Slots — e1000 und `virtio-net-pci` wandern von `03↔08`. Behauptet und asserts:
  beide Netze binden in **beiden** Lagen als `'netz'` (dieselbe Bindung, Klasse
  entscheidet), der e1000 fährt in beiden Läufen seinen eigenen Treiber, für
  virtio-net steht die Fähigkeits-Absage **benannt** im Log, und kein Treiber-Griff
  gilt ihr (eine `Netz (1af4`-Zeile wäre der Blindgriff — sie darf nicht
  erscheinen); die Zuordnungs-Menge Kennung→Treiber ist über beide Läufe
  **identisch**, Boot jeweils durch bis zum Journal-Report ohne `[PANIC]`. QEMU-
  Lehre aus dem ersten Lauf: virtio-net zeigt zur Bootzeit `1AF4:1000`
  (transitional), nicht `1041` — gemessen statt gedeutet, das Harness nennt die
  Ist-Kennung. Jeder Boot darf einmal anlaufen (ein vereinzeltes Verhungern der
  Umwelt ist kein Gegenbeweis; ein echter Rückschlag scheitert zweimal).
* **Regression:** `gervat-qemu.sh` bleibt GRÜN (11 Geräte, 9 gebunden — ohne
  virtio-Anteil unverändert), Inventar-Report und Bindungstafel sind unangetastet.

**Host und Werk:** Crate `rossinventar` jetzt **46** Prüfungen (neu: Tauschbeweis
„Bindung trifft beide, Fähigkeit scheidet", klassengetriebene nvme/ton-Fähigkeit,
fremder Treibername ohne Fähigkeit, `karte_am` als Bootzeit-Entscheidung);
Workspace **809** Tests grün; UEFI-Build + `clippy -D warnings` + `fmt` sauber.

**Weiter mit M18:** AHCI/USB-HID auf dem Inventar — erste Geräte, deren I/O über
die bloße Bindung hinausgeht.

## Bezug zu Bestand und Toren

- Baut auf bestehendem PCI-Zugriffs-Wissen (`rossnet::treiber`, `rosshda`,
  `rossgpu::edid`, `rossdisplay::koepfe`, IO-Bitmap-Muster aus M6) auf; verall-
  meinert es zu einer **Enumeration**. **Keine** neue Vertrauensgrenze.
- Ist das **Fundament für M18 (AHCI/USB-HID) und M19 (Anzeige/IOMMU/Echtklang)**;
  ohne M17 bleibt die Geräte-Spur bei Compile-time-virtio stehen.

## §13-Tor (Audit vor Abnahme von M17)

1. **ACPI/PRÜFSUMMEN fail-closed:** jede Tabelle auf Länge + Checksum geprüft;
   Verletzung ⇒ Gerät nicht gebunden, Grund gemeldet, kein Panic.
2. **Grenzgeprüfter PCI-Konfig-Zugriff:** nur bekannte BARs/Caps, `checked_*`
   an Adressarithmetik (Muster M6-Tor F5).
3. **kein unsafe außer an der Geräte-Naht,** und dort nur handgeprüft; keine
   Fremd-Crates; `Cargo.lock` unverändert.
4. **Inventar ist Daten, kein Code:** gefundene IDs treiben keine unkontrollierte
   Ausführung (V1/V3-Pforte bleibt vorgeschaltet).
5. **Gerätetausch-Beweis echt:** kein Compile-time-Fallback versteckt sich als
   Laufzeitbindung.

## Ein-Satz-Fassung

*M17 gibt Ross eine echte Geräte-Grundlage — prüfsummengeprüfte ACPI- und
PCI-Enumeration plus Treiber-Bindung nach Vendor/Device/Class mit
Gerätetausch-Beweis — vollständig in QEMU (q35) abnehmbar, und öffnet damit
die V2-Hardware-Spur für die folgenden Echttreiber-Meilensteine, ohne ein
einziges reales Blech vorauszusetzen.*
