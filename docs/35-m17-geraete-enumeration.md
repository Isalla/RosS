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
| **M17-1** · **ACPI- + PCI-Enumeration (M10-1)** | ACPI-Tabellen parsen (Grenzen/Prüfsummen geprüft), PCI-Bus-Walk, Geräte nach Class/ID; Inventar-Report auf Seriellog + Konsole | QEMU (q35): Inventar listet nachweislich die q35-Geräte (host bridge, `ich9-ahci`, `ich9 usb`, `intel-hda`, `e1000`, secondary-vga); fehlerhafte Checksumme/abgeschnittene Tabelle ⇒ fail-closed, kein Panic | ⏳ |
| **M17-2** · **Treiber-Bindung nach IDs (M10-2)** | Treiber registrieren (Vendor/Device/Class), binden zur Bootzeit; **Gerätetausch-Beweis**: identischer Code bindet anderes Gerät | QEMU: ein als `if=virtio` und einmal als echtes PCI-Gerät angebotenes Gerät wird von **derselben** Bindung erkannt; Test vertauscht Geräte und erwartet dieselbe Zuordnung | ⏳ |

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
