# 40 — Ferne Ziele: Andock-Schicht & Tausch-Modus (fremde Software *in* Ross, fremde Betriebssysteme *neben* Ross)

**Status: Visionsschrift (2026-12-29), nicht eingeplant.** Dieses Dokument hält die
Ergebnisse der Entwicklungs-Diskussion fest; es verspricht nichts und verpflichtet
nichts. Jede Umsetzung braucht den ausdrücklichen Befehl (S-5), und keines der beiden
Ziele beginnt vor M19 und einem **eingefrorenen Dienst-AB** — die Schnittstellen, in die
beide Wege übersetzen bzw. an die beide andocken, dürfen nicht mehr wandern, sonst
veraltet jede je gebaute Partner-Seite.

## 0. Grundidee — ein Tisch, mehrere Arbeiter

Ross muss fremde Software nicht *entbehrlich* machen — er kann sie **benutzbar**
machen. Dafür liegen zwei Wege auf dem Tisch, technisch sauber getrennt:

| | **Andock-Schicht** | **Tausch-Modus** |
|---|---|---|
| Was läuft | fremde *Programme* **in** Ross | fremde *Betriebssysteme* **neben** Ross |
| Mechanik | Betriebssystem-Fläche übersetzen (Systemaufrufe → Ross-Dienste) | Hardware partitionieren (eigene Kerne, eigene Geräte) + Übergabe-API |
| Hardware | schonend (kein zweiter Kernel, kein reserviertes Blech) | hungrig (reservierter RAM, ggf. GPU) |
| Erstes Ziel | Linux-x86-64-Software | schlanker Linux-Nachbar, dann schlanker Windows-Arbeitsplatz |
| Existenzbeweise | FreeBSD Linuxulator, WSL1, Rosetta/FEX | Hyper-V/VBS, ACRN, QNX Hypervisor, L4 (Tessellation/Pinto) |

Beide teilen eine Regel, das höchste Gesetz dieses Projekts: **nichts deuten, nichts
erfinden, nichts behelfen (§17; docs/23 S-3)**. Was unsere Dienste nicht haben, wird
**namentlich abgesagt** — nie raten, nie simulieren.

## 1. Andock-Schicht — fremde Software *in* Ross (die hardware-schonende Straße)

**Muster:** Ein fremdes Programmbild (z. B. ELF) läuft auf unserer eigenen CPU; nur
seine **Systemaufrufe** werden in Ross-Dienste übersetzt — Dateien über die Mappe,
Bild über die Bild-Köpfe, Ton über den Mischer-Slot, Eingabe über das Ereignisjournal
(M14). Kein Gast, keine VM, kein VM-Exit. Das Rechtsschild (§22) gilt unverändert **pro
angedocktem Programm**: was es nicht in der Hand hat, bekommt es nicht.

**„Nativ" hat drei Stufen — der Einstieg ist Stufe 1:**

1. **Gleiche CPU, fremde Syscall-Fläche** (Linux-ELF auf x86-64): Das Linux-ABI ist
   **dokumentiert und seit Jahrzehnten eingefroren**. Übersetzbar heißt also: die
   bekannten Aufrufe abbilden, **den Rest sauber absagen**. Endlich, prüfbar (LTP als
   Prüfstein). **Das ist der geplante Weg.**
2. **Fremde CPU-Architektur** (ARM-Code auf x86-64): Binärübersetzung (Rosetta/FEX-
   Klasse) — ein eigenes, großes Projekt; hier nur benannt.
3. **Fremde Schnittstelle in die Tiefe** (Windows unterhalb der Win32-Landmarke:
   ntdll-Aufrufe, TEB/PEB, Registry-Eingeweide, undokumentierte Verhaltensweisen):
   nirgends spezifiziert — genau das, was §17 verbietet. Stufe 3 wird **nicht** gebaut.

**Die elegante Naht:** Wine (und Proton darüber) umgehen die undokumentierte
Kernel-Grenze, indem sie **eine Etage höher** übersetzen: Sie spiegeln die
DLL-Landmarke (kernel32, user32, gdi32 …) und legen ein normales, dokumentiertes
Unix-ABI darunter. Für uns heißt das: Wir bauen die Linux-Fläche (Stufe 1) — und
**Wine läuft dann *auf* unserer Andock-Schicht**, exakt wie auf Linux. Zwei Schichten,
je einmal gebaut, x-fach benutzt; Windows-*Software* ist erreichbar, ohne dass Ross je
eine eigene Win32-Zeile schreibt.

**Ehrliche Grenzen:**

- **Grafik ist der Flaschenhals:** DirectX-hungrige Programme brauchen einen echten
  3D-Stack *unter* der Übersetzung — den hat Ross heute nicht (`rossgpu` ist ein Kopf
  zum Anzeigen, kein Beschleunigungs-Treiber). Ton trifft sich fast von allein
  (WASAPI → Mischer-Slot ist eine gerade Linie).
- **Die Übersetzungsfläche wird nie fertig.** Erfolg bemisst sich nicht als
  „alles läuft", sondern daran, dass **jeder Fehlweg eine benannte Absage** ist
  (S-3) — nie ein Panic, nie ein Missdeuten.
- **Vorbedingungen:** echtes Geräte-I/O (M18/M19), Threads/Scheduler, eingefrorenes
  Dienst-AB. Realistisch **ab M20/21+** als eigene Reihe.

## 2. Tausch-Modus — fremdes Betriebssystem *neben* Ross (die hardware-hungrige Straße)

**Muster:** Zwei Systeme verhalten sich „wie normal gebootet" — gleichzeitig auf einer
Maschine. Kein Kern kann zweimal *der eine* sein, also vermittelt ein **ganz dünnes
Verteilorgan**, dünn genug, dass sich beide Nachbarn von innen wie nacktes Blech
fühlen: **eigene CPU-Kerne je Partition** (echtes Parallel, kein Wechselbetrug),
**eigene Geräte direkt per IOMMU** (DMA-Passthrough — Ross liegt nicht im Pfad),
kein Emulator, kein VM-Exit im Alltag. Microsofts Hyper-V tut genau das; seit VBS ist
Windows 11 selbst nur noch eine Partition darunter. Akademischer Beleg: L4/Fiasco +
Tessellation/Pinto — mehrere Systeme malen eigene Bilder, **ein** Compositor fügt sie
zu einer Oberfläche zusammen (unser Tisch-Bild, schon gefahren).

**Die API-Seite (einmal gebaut, x-fach benutzt):** Die Übergabe-Schnittstelle muss auf
**beiden Seiten** stehen — einmal Ross-Modul, einmal Treiber/Bibliothek im Nachbarn.
Der elegante Abkürzer: Für die Common-Geräte bauen wir gar keine neue API, sondern
bieten die **Geräte-Rückseite**, für die der Nachbar die Vorderseite-Treiber **schon
mitbringt** (virtio-Block, virtio-Netz, Basic-Display, Eingabe) — die Schnittstelle
steht beidseitig, bevor wir eine Zeile schreiben. Für Ross-Eigenes (Dateien aus der
Mappe, Journal, Rechte, Mischer-Slots) kommt eine schlanke, versionierte **`ross.api`**
dazu. Fail-closed wie überall: unbekannte Anfrage = Absage mit Grund.

**Ehrliche Grenzen:**

1. **GPU:** Ein Grafikkern gehört **einem** Master. Der andere malt in geteilten
   Speicher und Ross composite (oder vGPU/SR-IOV). Das ist der härteste Einzelpunkt
   des ganzen Plans.
2. **Windows will bedient sein:** vTPM, Secure-Boot-Kette, gelieferte ACPI-Tabellen —
   M17 *liest* ACPI, hier müsste Ross es **liefern**.
3. **Ressourcen:** der Nachbar allein ≥ 4 GiB (Windows 11), plus Ross, plus Puffer.
4. **Lizenz pro Instanz:** Schlankheit spart RAM, keine Lizenzen — die Buchhaltung
   fragt das zuerst.

## 3. Der schlanke Windows-Nachbar (tiny11-Art) als Erst-Szenario

**Warum schlank:** Office-Klassiker, Delphi/VB6-Erbschaft, ERP-/POS-/
Warenwirtschafts-Klienten, Mess- und Labor-Tools mit serieller Anbindung —
firma-überlebenswichtige Programme, die **kein 3D brauchen**. Ein entschlacktes Bild
fährt schneller hoch, ist ruhiger (weniger Dienste, die „alles" wollen) und mit ~2 GiB
brauchbar. Das ist der erste Nachbar, den man wirklich bauen würde.

**Was Ross dafür liefern muss:**

1. **vTPM + Secure Boot** für den Nachbarn — die höchste Hürde (Windows 11 verlangt
   beides, auch schlank; Win10 ist seit Okt 2025 unsupported). Schönste Kette: Bauen
   wir das vTPM selbst, dürfen wir unseren eigenen Schlüssel eintragen → unsere
   Nachbar-Treiber lassen sich damit signieren → die Kette bleibt sauber, ohne
   Testmodus-Tricks.
2. **Basic-Display als Ross-Gerät** — Windows bringt den „Microsoft Basic Display
   Adapter" als Inbox-Treiber; der Nachbar malt in ein Ross-Framebuffer-Fenster, wir
   composite ihn auf unseren Tisch. Kein 3D nötig, weil die Ziel-Apps keines wollen.
3. **Geräte nur aus dem Inbox-Bestand** (virtio-Block/-Netz, Eingabe) — der Nachbar
   darf nie etwas installieren müssen; sonst ist die Idee beim ersten Windows-Update tot.
4. **Shared-Ordner über `ross.api`** — das eigentliche „Unterlagen reichen".

**Die zwei sauberen Regeln gegen Lizenz- und Lieferketten-Falle:**

- **Keine fertigen Fremd-ISOs.** Tiny11-artige Fertig-Bauten sind ungeprüfte
  Fremd-Builds (abgeschaltete Secure-Boot-Technik verbreitet) undMicrosofts Eigentum —
  verteilen dürfen wir sie nicht. Sauberer Weg: **Bau-Rezept aus der offiziellen ISO
  des Nutzers** (eigene Antwort-Datei, eigene Paket-Entfernung); jede Entfernung wird
  **namentlich protokolliert** (S-3, hier auf den Nachbarn angewandt). Gleiches
  Einspar-Ergebnis, ohne Fremd-Vertrauen.
- **Verteilbar ist das Modul ohne fremde Bytes:** `tauschemodus.rossmod` (Ross-Seite:
  Partitionier-Schicht, Geräte-Gegenstücke, vTPM, `ross.api`, Manifest-Kapsel — unser
  Code), `tinywin-bau` (Skriptkette: *eigene* ISO rein, Ross-Modul raus),
  `vorlage-win.nachbar` (Manifest-Schablone: RAM-/Kern-Budgets, Geräte, Rechte,
  Startreihenfolge). Der Nutzer bringt seine Lizenz mit (ein Key, ein Download); wir
  liefern Mechanik und Rezept.
- **Freeze-Regel:** Das Nachbar-Modul ist **eingefroren**. Aktualisieren heißt **neu
  bauen** — mit Namen, Prüfsumme und Journal-Eintrag, niemals leise
  daneben-aktualisiert (S-5). Und: Defender bleibt drin — der Nachbar ist ein Windows
  mit Netzwerk; der Schutz wird mit Kernen bezahlt, nicht mit Sicherheit.

**Was echte Co-Planung bringt (warum das Selbstbau-Modul mehr ist als Lizenzhygiene):**
Weil wir beide Enden jeder Leitung bauen — eigene Client-Treiber *im* Nachbarn
(nullkopierte geteilte Ringe statt Kopier-Schichten, Türgeklingel-Bündelung,
Polling-Modi statt Interrupt-Sturm), ein **statisches Zuteilungsbild** (Kerne fest,
Interrupts gepinnt, Geräte direkt — Boot-Zeit und Latenz-Ausreißer werden planbar),
eine Übergabe, die mehr kann als Bytes schieben (Rechte-Abgleich im Transport,
Journal-Pflicht pro Beleg), und **Reproduzierbarkeit**: gleiche ISO + gleiches Rezept =
bitgenaues Modul. Was die Anpassung ehrlich gewinnt, sind **Latenz, Fußabdruck und
Startzeit** — nicht Spitze (die rechnet der Nachbar unter Partitionierung längst
direkt).

## 4. CCD-Zuteilung — AMDs natürlicher Schnitt

Für den Tausch-Modus ist die **CCD-Grenze** der Schnitt, den die Hardware selbst
baut (CCX-Ensembles, jeder CCX mit eigenem L3):

- **Ross auf CCD0, Nachbar auf CCD1** → kein L3-Krieg (der Nachbar kann Ross'
  Arbeitsdaten nicht aus dem Cache kegeln — per Hardware ausgeschlossen, nicht per
  Vereinbarung), echtes Parallel, und Zen-seitige Seitenkanäle, die *innerhalb* eines
  CCX wirken, halten an der Grenze: Die Isolations-These wird damit **messbar** statt
  behauptet. Beispielrechnung 8+6-Modell: Ross 8C/16T, Nachbar 6C/12T — für
  Office-Erbsoftware reichlich, Ross' L3 bleibt ungeteilt.
- **Topologie wird vermessen, nicht geraten (§17):** CPUID-Blätter `8000_001D`
  (wer teilt welchen Cache-Level) und `8000_001E` (APIC-ID-Zerlegung) sagen, welche
  Kerne welchen L3 teilen; zugeteilt wird **nach** der Messung, nie nach Bauchgefühl
  „CCD0 = erste Hälfte".
- **SMT-Geschwister werden nie getrennt** — beide Threads eines Kerns gehören in
  dieselbe Partition (geteilte Ausführungseinheiten und L1; sonst schenkt einer dem
  anderen Latenz und Seitenkanäle).
- **Der Nachbar sieht ehrliche Topologie:** Windows' Scheduler ist CCX-bewusst; wer
  ihm „6 Kerne, irgendwo" vorgaukelt, optimiert gegen die Zuteilung statt mit ihr.

**Was Zuteilung nicht trennt (die ehrliche Physik):** MTRR-/`SYSCFG`-Bits (AMD: teils
kern-übergreifend gültig — die Verteil-Ebene muss sie zentral führen, klassische
Xen-Akrobatik, aber machbar), den **Infinity-Fabric-/IOD-Weg** (ein saturierendes
NVMe-Passthrough des Nachbarn drückt dieselbe Strecke, über die Ross trafficelt),
RAM-Bandbreite und das **Paket-Leistungsbudget** (Power-Limits und Kühlung gelten fürs
ganze Paket — Auslastung bei einem drückt den Boost des anderen).

**Beweisstufe:** devki (QEMU, Intel) kann die **Mechanik** zeigen (VMX, Ringe,
Übergaben — das ist M6-Ausbaustufe), nie die Zuteilungs-Physik. Dafür ist der
AMD-Testrechner (2 CCDs) das einzige Objekt — und Ross läuft heute einkernig; SMP
kommt vor CCD-Zuteilung.

## 5. Blech-Korpus — Stufe 1: echte Bytes statt QEMU-Erfindungen (heute baubar)

Solange Ross nur auf QEMU/OVMF bootet, prüfen seine Tests eine gestriegelte
Musterwelt. Der **Blech-Korpus** wechselt die Sichtseite, **ohne dass Ross echtes Blech
anfassen muss**: Ein **nur-lesender Sammler** liefert einen Ordner voller echter
Firmware-Bytes, und die **Host-Tests von `rossinventar` fressen genau diese Dateien** —
dieselben Prüfer, die im Kernel laufen, laufen dann gegen *reale Maschinen*. Jeder Fund
(z. B. „BIOS X legt krumme Längefelder in Tabelle Y") wird zu einem dauerhaften
Regressionstest.

**Werkzeug:** `.share/ross/blech-sammler/sammle-blech.sh` — läuft auf jedem
Linux-Live-System (gewählter Weg: **Kubuntu-Live-Stick**), installiert nichts, führt
keinen Netzverkehr, schreibt nichts außerhalb seines Ausgabeordners. Gesammelt:

- `/sys/firmware/acpi/tables/**` — RSDP, RSDT/XSDT, FACP, DSDT, APIC, MCFG …
  byte-identisch zur Firmware
- `/sys/bus/pci/devices/*` — rohe Konfigräume plus Kennung, Class, Ressourcen,
  IOMMU-Gruppe
- `/sys/firmware/dmi/**` (Hersteller, Board, BIOS) und `/sys/firmware/memmap`
  (echtes E820-Speicherplan)
- `/proc/iomem`, `/proc/cpuinfo`, Versionsdaten und `dmesg` (dessen ACPI-/IOMMU-Funde
  sind Gold)
- `fehlwege.txt` + `SHA256SUMS` — jeder Posten, der verschlossen blieb, steht mit
  **Grund** da (S-3); alles andere ist prüfsummen-sicherbar

Ablage der Sammlungen: `.share/ross/blech-sammler/blech-<rechner>-<stempel>/`. Der
Windows-only-Umweg (`GetSystemFirmwareTable` — ACPI ja, rohe Konfigräume nein) wurde
erwogen und **nicht** gewählt: der Linux-Weg liefert in einem Lauf alles, und die
Platte wird nicht angefasst.

> **Status 2026-12-30 — Flotte komplett: fünf Korpora eingetroffen und ausgewertet**
> (`wz`, `4970k`, `5900`/pve1, `5950x`, `Athlon64`). Die Messung übertrifft den Plan:
> statt der zwei erwarteten Maschinen liegen fünf echte Profile vor — zwei Intel, drei
> AMD, davon einer ohne UEFI.
>
> | Maschine | CPU / Board | Boot | IOMMU | Gemessener Gerätebestand — Kernbefunde |
> |---|---|---|---|---|
> | **wz** (`…0529`) | i3-N305, Alder-Lake-N-All-in-One | UEFI — Firmware **EDK2-basiert** (DMAR-OEM-Stempel `INTEL EDK2`) | **DMAR**, aber **kein** PCI-Gerät dazu (nur Tafel!) | 82599ES `8086:10FB`×2 (M22, `docs/41`), I226-V `125C`×2, MAXIO MAP1202 NVMe, xHCI `54ED`/`464E`; **kein SATA/AHCI** |
> | **4970k** (`…1358`) | i7-4770K, C220 (Haswell) | UEFI | keiner (VT-d im BIOS aus) | AHCI `8086:8C02` **6 Ports** belegt (2 Festplatten, 1 ORICO, 2 DVD), xHCI `8C31` + EHCI `8C26`/`8C2D`, Killer E220x `1969:E091` |
> | **pve1** (`…1613`) | Ryzen 9 5900X, AMD-500-Chipsatz | UEFI (Proxmox) | **IVRS**, AMD-Vi-Gerät `00:00.2` (Klasse 0806) | MAXIO MAP1602 NVMe, AHCI `1022:43EB` (Seagate 4 TiB), ASMedia `43EE` + Matisse `149C` xHCI, RTL8125 `10EC:8125` |
> | **Artak** (`…1441`) | Ryzen 9 5950X | UEFI | **IVRS**, `00:00.2` | NVMe Samsung `144D:A80C` + Kingston `2646:5013`, AHCI ASM1061 `1B21:0612` (BAR5 nur **512 B**!) + FCH `1022:7901`×2, I211 `8086:1539`, Matisse xHCI |
> | **Athlon64** (`…1412`) | Athlon X2 BE-2400, SB700 | **Legacy/BIOS — kein UEFI** | keiner (kein IVRS) | SB700 AHCI `1002:4391` + IDE `439C`; USB **nur OHCI** (prog-if 10); RTL8168 `10EC:8168`; ACPI-Landschaft exotisch (`OEMB`, `SRAT`) |
>
> **Folgen für Tafel und Meilensteine (alles gemessen, nichts gedeutet):**
>
> - **`ahci`-Zeile `nach_progif(0x01,0x06,0x01)`:** über die Flotte belegt — fünf
>   Controller, vier Hersteller (Intel/AMD/ASMedia/ATI), immer Klasse 0106/prog-if 01,
>   Registerblock in **allen** Fällen in **BAR5**, dessen Größe aber von 512 B bis
>   128 KiB reicht ⇒ der Treiber muss die Größe aus dem BAR nehmen, nie annehmen.
>   `wz` (unsere QEMU-Plattform) hat **keinen** AHCI-Controller — der
>   Blech-Gegenbeweis zu M18-1 gehört an die **4970k**.
> - **xHCI-Zeile `nach_progif(0x0c,0x03,0x30)`:** deckt alle sechs modernen Controller
>   der Flotte (Intel `8C31`/`54ED`/`464E`, AMD `43EE`/`149C`). Alt-Geräte bleiben
>   bewusst ungebunden: OHCI (prog-if 10) und EHCI (20) erreichen die **benannte
>   Absage**, keinen Rückfall-Treiber. Die echten Tastaturen hängen als
>   **Sammel-Empfänger** am Bus (MOSART `062A:4101`: Tastatur-Interface `:1.0`,
>   Maus `:1.1`; ebenso Logitech `046D:C548`, Nordic `25A7:FA10`) — das
>   Boot-Protokoll-Tastatur-Interface ist Interface 0; genau da muss M18-2 ansetzen.
> - **`netz`:** gemessen außer `8086:10FB` (M22-1-Zeile geplant) noch `8086:125C`,
>   `8086:1539`, `10EC:8125`, `10EC:8168`, `1969:E091` — dafür gibt es keinen Treiber,
>   also gibt es **bewusst keine Zeile**; die Tafel bleibt so ehrlich wie vorher.
> - **`nvme`:** die Klassen-Zeile (prog-if 02) deckt vier neue Controller
>   (MAP1602, Samsung, Kingston) zusätzlich zum bekannten MAP1202 ohne jede Änderung.
> - **M19 (IOMMU):** drei echte Kandidaten — `wz` mit **DMAR**, wo das Gerät auf dem
>   PCI-Bus **unsichtbar** ist (M19 muss die Tafel lesen, nicht die Klasse suchen),
>   `pve1` und `Artak` mit **IVRS** und sichtbarem 0806-Gerät. QEMUs `intel-iommu`
>   deckt nur den Intel-Weg; der AMD-Weg ist nur auf dem Blech beweisbar.
>
> **Sammel-Lücken (berichtet; Änderung nur auf Befehl):**
>
> 1. `usb/` wird angelegt, bleibt aber **leer** — `lsusb -v` und HID-Deskriptoren
>    fehlen; über echte Report-Deskriptoren (Kernbytes von M18-2) sagt der Korpus
>    nichts.
> 2. `/proc/bus/input/devices` wird nicht gesammelt — PS2-/i8042-Bestand unbekannt.
> 3. `dmesg` verliert auf Dauerläufern den Boot-Teil (pve1: nur Zeitstempel ab ~38
>    Tagen Laufzeit) — künftig `journalctl -k -b`.
> 4. Der NAS-Transport wandelt `:` zu `_` in den `pci/…`-Ordnern; die vorher
>    erzeugten `SHA256SUMS` decken jene Einträge nicht — vier Korpora sind damit
>    **vollständig, aber unbescheinigt** (582/764 bis 815/1107 Zeilen prüfbar), nur
>    `5950x` ist in sich konsistent (1129/1129 OK). Inhaltlich fehlen keine Dateien,
>    nur der Unversehrtheits-Beweis. Künftig: Prüfliste **nach** dem Kopieren ins
>    Ziel erzeugen.
>
> **Status 2026-12-30 (Abend) — Sammler gepatcht, Lücken 1–4 behoben:**
> `pci/`-Ordner heißen jetzt kolonfrei (Probelauf: 420/420 `SHA256SUMS` deckungs-
> gleich); `usb/` füllt sich mit `lsusb -v`, Interface-Klassen und -protokollen
> aus dem Sysfs, HID-Geräten und Report-Deskriptoren aus dem debugfs (wo
> erreichbar); `input-devices.txt`/`input-class.txt` erfassen den i8042-/evdev-
> Bestand; Kernel-Log kommt primär aus `journalctl -k -b`, `dmesg` bleibt
> Ringpuffer-Rückfall und meldet verlorenen Boot-Teil jetzt als Fehlweg. Die vier
> alten Korpora bleiben, wie sie sind — vollständig, aber für `pci/` unbescheinigt;
> erst ein Neu-Lauf (root, Live-Stick) bescheinigt sie neu.
>
> Die Korpus-Prüfungen von `rossinventar` gegen diese echten Bytes stehen weiter aus —
> erster Auftrag dieser Stufe (insbesondere: RSDP-Suche und Tabellen-Prüfsummen gegen
> die EDK2-Tafeln von `wz` und das `OEMB`-/`SRAT`-Ödland des `Athlon64`).

**Maschinen-Rollen (Arbeitsteilung, gemessen statt geplant):**

| Maschine | Rolle |
|---|---|
| **wz** | QEMU-Entwicklungsplattform (diese Maschine), M22-Silizium-Beweis per VFIO, M18-2-Echt-Beweis (xHCI) |
| **4970k** | **M18-Vollzugriff am Blech**: AHCI-Festplatten + xHCI-Tastatur, UEFI |
| **pve1 / Artak** | M19 AMD-Vi (IVRS); Artak zusätzlich künftiges I211-Netzziel |
| **Athlon64** | **Negativ-Test**: kein UEFI ⇒ Ross bootet dort redlicherweise nicht; OHCI-only ⇒ benannte Absage; ACPI-Ödland (`OEMB`/`SRAT`) als Korpus-Dauertest |

## 6. Ross-Diagnose-Stick — Stufe 2: Ross' eigener Blick auf echtes Blech

Dasselbe Inventar, aber mit Ross' eigenen Augen: Ein **bootfähiger USB-Stick**
(derselbe ESP-Inhalt wie im QEMU-Beweis) bootet Ross auf der echten Maschine, die
**M17-Inventar-Schau** läuft dort, und der Report wird als Datei **auf den Stick
zurückgeschrieben**. Der Stick ist dann nicht „das neue Betriebssystem", sondern ein
**Diagnose-Objekt**: Er zeigt, was Ross über die Maschine weiß — echte ACPI-Landschaft,
echte BAR-Vermessung, echte Treffer der Treiber-Tafel.

**Reihenfolge und Sicherheit:** erst **nur schauen** (M17-Geist: nichts anfassen!),
dann die Bindungen einzeln freigeben. Für Testläufe Secure Boot aus (unser Kernel
erfüllt keine Fremd-Signaturkette), und wo die Serienkonsole am Consumer-Brett tot
ist, läuft der Report über den Bildschirm. Eingereiht gehört der Stick in die
V2-/Blank-Metal-Spur (docs/25), nicht in M17-2.

## 7. Fernes Ziel — Mobile-Linie und das Universal-Programm (ein Programm, zwei, drei Formfaktoren)

**Kern des Ökosystems (Betreuer, 2026-12-30):** Programme werden nicht *pro Gerät*
gebaut, sondern *pro Dienst*. Welchen Formfaktor ein Programm bedient, wählt der
Entwickler und erklärt es im Manifest: **Desktop-Programm, Handheld-Programm oder
adaptiv für beide** (das Tablett zählt als dritter). Ein Code, ein Programm — kein
Portierungsaufwand, kein zweites Team. Hält dieser Satz nicht, lohnt kein
Mobil-Ross: Ein kleines Ökosystem, dessen Programme je Gerät neu geschrieben werden
müssen, ist genau das, was dritte Plattformen tötet.

**Vier Bedingungen** (alles Wachstum von Bestehendem, keine Kernel-Arbeit):

1. **Ein Dienst-ABI überall.** Ross-Programme sprechen Dienste an (Mappe, Journal,
   Tisch, Mischer), nie Hardware. Ist das ABI auf PC und Handy identisch, ist ein
   natives Ross-Programm **automatisch** universell — die Geräteunterschiede enden
   unterhalb der Dienstebene. Darum darf die Mobile-Linie das ABI **kein einziges
   Mal spalten**.
2. **Formfaktor-Dienst statt Hardware-Schnüffelei** (§17, auch als Entwickler-Sitte).
   Das Programm erkennt die Lage über **abstrahierte Fähigkeiten**, nie über
   Hersteller-Kennungen: „Touch: 5-Punkt vorhanden · Zeiger: genau vorhanden ·
   Schirm: 1236×1668 bei 87 mm · Tastatur hart: fehlt (virtuell: da) · Funk: ja".
   Aus Fähigkeiten wählt es seinen Modus; bei Änderungen (Dock anlegen, Tastatur
   anstecken) kommen Ereignisse über das Journal. Eigene Hardware-Schnüffelei ist
   verboten — sie ist exakt der Weg, auf dem „write once, run anywhere" zu „write
   once, debug everywhere" verkommt ( Javas Lehrstück).
3. **Ein anpassungsfähiger Werkzeugkasten.** Die Plattform *ist* ihr UI-Werkzeug:
   Apples Universal-Programme tragen genau **ein** UIKit unter sich (Catalyst); das
   Web beweist seit 25 Jahren, dass Brechpunkte der universelle Anpass-Mechanismus
   sind. Ross' Mergelebene muss Klein/Schirm, groß/Schirm, Touch-/Zeiger-Ziele als
   *Regeln* liefern, damit Programme nur Inhalt und Struktur beitragen — nie
   Anpassungs-Logik selbst. (UWP ist an genau diesem Punkt programmseitig gescheitert.)
4. **Formfaktor-Bekenntnis im Manifest.** `rosspaket` erklärt `formfaktor:
   desktop | handheld | adaptiv`; die Mappe zeigt pro Gerät die Passung und weist
   unpassende Programme mit **namentlicher Absage** ab (fail-closed, S-3). Die freie
   Wahl des Entwicklers wird so zu einem sichtbaren, prüfbaren Vertrag.

**Warum Entwickler verzweifeln — und die Gegenmaße je Zeile.** Verzweiflung entsteht
nicht aus Schwierigkeit, sondern aus **Unsicherheit, multipliziert mit Fragmentierung**:

| Verzweiflung heute | Ross-Gegenmaß |
|---|---|
| gleicher Code, anderes Verhalten (API-Level, OEM-Eigenheiten, Distro-Hölle) | identisches Dienst-ABI auf jedem Gerät; Verhaltens-Unterschiede **nur** über benannte Fähigkeiten |
| „läuft nur auf meiner Maschine" | reproduzierbare, hermetische Bauten (`rosspaket`-Disziplin: gleiche Eingabe → bitgleiches Ergebnis; Entwicklermaschine = CI = Gerät) |
| stille Brüche bei Hardware- oder Versionswechsel | fail-closed: was fehlt, ist **benannt**; was benannt ist, ist debugbar (S-3) |
| Bug blind ohne Beobachtbarkeit | Journal: jede Absage, jedes Recht, jedes Ereignis ist Beleg — Protokoll ist Architektur, nicht Nachrüstung |
| API-Tretmühlen, erzwungene Umbauten | eingefrorenes Dienst-ABI; Abkündigung nur mit Name, Version, Datum (S-5) |
| Gerätefarmen und Test-Hölle | **Fähigkeits-Profil in QEMU:** ein Harness-Lauf spielt dem Inventar das Profil von Handy/Tablet/PC ein — alle drei Formfaktoren sind vollständig prüfbar, ohne ein einziges gekauftes Gerät |

**Fremde Programme** werden nicht automatisch adaptiv: Android-Apps bekommen auf dem
Schreibtisch einen Fenster-Modus (Tastatur/Maus-Übersetzung), Schreibtisch-Programme
auf dem Handy einen Touch-Modus — für alte Werkzeugkästen ein Kompromiss, nie eine
Nachrüstung. Adaptivität ist die Qualität *nativer* Ross-Programme; die Dock-Schicht
(§1) liefert Würde für den Rest.

**Geschichts-Spiegel:** Microsoft baute genau dies („One Core" + Continuum: andocken
→ Schreibtisch-Modus) — technisch geliebt, am apparmen Ökosystem gestorben. Apple
erreicht es, weil **ein** Werkzeugkasten und ein ABI unter allem stehen. Die Lehre:
Der Mechanismus ist gelöst; der Kampf ist das Ökosystem, und das Ökosystem beginnt
mit Entwickler-Sitte, nicht mit Handy-Treibern.

**Reihenfolge im fernen Ziel:** Erster Schritt der Mobile-Linie ist nicht der erste
Treiber, sondern der fertige Vertrag — **Formfaktor-Dienst, Werkzeugkasten-Regeln,
Manifest-Feld**, auf dem Desktop, zu einer Zeit ohne mobiles Gerät. Dann das
Fähigkeits-Profil in QEMU. Dann ein Entwickler-Brett mit öffentlichem Handbuch
(i.MX-/A64-Klasse — das mobile Gegenstück zu unserem QEMU-Weg). Dann das Telefon.

## 8. Reihenfolge (Roadmap-Fit)

1. **Jetzt, als M17-Begleiter:** Blech-Korpus — Sammler läuft (this folder), erste
   Korpus-Tests gegen Intel- und AMD-Bytes.
2. **M17-2 → M19:** Bindung, echtes Geräte-I/O, IOMMU — die Mechanik für alles Folgende.
3. **Ab M20/21, mit eingefrorenem Dienst-AB und SMP:** **Andock-Schicht** (erst
   Linux-Fläche, darüber wine) und **Tausch-Modus** (erster Nachbar: Linux; zweiter:
   schlanker Windows-Arbeitsplatz; CCD-Zuteilung als Zuteilungs-Schicht) als je eigene
   Reihen.
4. **Dazwischen, sobald ein bootbarer Stick existiert:** der Ross-Diagnose-Stick als
   erster Echt-Blech-Beweis.
5. **Nach der V2-Desktop-Linie:** die **Mobile-Linie** (§7) — zuerst der
   Universal-Vertrag (Formfaktor-Dienst, Werkzeugkasten-Regeln, Manifest-Feld) auf
   dem Desktop, dann QEMU-Fähigkeits-Profile, dann ein dokumentiertes
   Entwickler-Brett, dann das Telefon. Die Mobile-Linie spaltet das Dienst-ABI nie.

## Ein-Satz-Fassung

*Zwei ferne Nachbarn haben jetzt ihren Platz: Die **Andock-Schicht** lässt fremde
Software *in* Ross laufen, indem sie eine dokumentierte Linux-Fläche in unsere Dienste
übersetzt und den Rest namentlich absagt (wine läuft darüber), der **Tausch-Modus**
lässt ganze Betriebssysteme *neben* Ross in CCD-sauber zugeteilten Hardware-Partitionen
mit `ross.api`-Übergabe laufen (Erst-Szenario: ein selbst gebauter schlanker
Windows-Arbeitsplatz aus der ISO des Nutzers) — und der **Blech-Korpus** ist die kleine,
schon heute baubare Vorarbeit, die Ross gegen echte Firmware-Bytes prüfen lässt, statt
gegen QEMU-Erfindungen.*

*Und das dritte ferne Land, das **Telefon**, hat seine Anfahrtsstraße: das
**Universal-Programm** — ein Dienst-ABI auf allen Geräten, Formfaktor-Fähigkeiten
statt Hardware-Schnüffelei, ein anpassungsfähiger Werkzeugkasten, das
Formfaktor-Bekenntnis im Manifest; gebaut und gepflegt so einfach, dass der
Entwickler bleibt statt zu verzweifeln — denn der Mechanismus ist gelöst, der Kampf
ist das Ökosystem.*
