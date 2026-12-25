# Ross — ein modulares, gaming-optimiertes Betriebssystem in Rust

*[English](README.md)*

**RosS** = **R**ust **o**pen **s**ource **S**ystem — der Name ist das Programm,
und die Schreibweise `RosS` im Repo hält die zwei großen Buchstaben fest.

**Ross** ist ein freies, unter GPL lizenziertes Betriebssystem, das von Grund
auf in Rust geschrieben ist — keine Linux-Distribution, kein Fork. Ein kleiner
**Mikrokernel** stellt Scheduling, Speicher und IPC bereit; alles, was Nutzer
tatsächlich anfassen (Dateimanager, Browser, Gaming, KI-Assistent), ist ein
**signiertes, installierbares Modul** (`.rpp`). Gebaut für **x86_64 + UEFI**,
sicher per Design (Secure Boot, ed25519-Signaturen, A/B-Updates mit
Rückrollen) und barrierefrei per Design (Tastatur, Sprache, Screenreader,
Controller).

> ⚠️ **Status: M0–M8 abgeschlossen (Virtualisierung stabil — Suite `scripts/m8-virtualisierung.sh` als stehendes Gate) · M12 Datei-/Paket-Zweck abgeschlossen · aktuelle Software-Baustelle: M13 Echte Krypto-Wurzel / S-1 (geöffnet, handimplementiertes SHA-2 + Ed25519 in `rosslib`, rein in QEMU/Host abnehmbar) · Hardware-Track M9 AMD-V / M10 echte Hardware / M11 natives Gaming weiterhin geparkt bis Karte da ist** — das
> `ross-kernel.efi`
> (PE32+ EFI-App) **bootet in QEMU/UEFI**; Modul-Mechanismus (`.rpp`,
> Signatur-Kette, Lifecycle, Broker/IPC, Identitäten), die A/B-Update-Maschine
> mit Anti-Rollback, der Audio-Mischerkern sowie Blockebene + strenger
> GPT-Parser mit Ross-Partitionierungsplan (Root A/B, Scratch) sind in
> [`rossmod`](rossmod)/[`rossaudio`](rossaudio)/[`rossblk`](rossblk) umgesetzt
> und host-getestet; der Speicher-Selbsttest läuft beim Boot sichtbar mit
> (Banner `STORAGE OK`), und die Plattensuche findet die Ross-Testplatte auf
> echtem Firmware-BlockIO (QEMU-Abnahme: `Ross-Layout …`) und benennt fremde
> Partitionen (Windows/NTFS, Linux/ext, ESP/FAT) allein nach Typ-GUID und
> Superblock-Magic — gelesen wird davon nichts. Dazu kommt die
> Speicherschonung nach §7: LZ77 + zRAM-Pool mit Budget und LRU +
> Scratch-Slots, die sich bei jedem Boot geleert wiederöffnen
> ([`rosszram`](rosszram), Banner `…+zram+scratch`). Seit M2-7 liest
> [`rossbtrfs`](rossbtrfs) Btrfs-Bilder sicher aus — nur SINGLE, nur CRC32C,
> Prüfsumme vor jedem Feldwort, geprüft an einem goldenen Bild aus
> unabhängiger Zweit-Implementierung. In M2 wachsen darauf
> Gerätetreiber (Platte, Ton, Netz), Btrfs-Root und GUI-Toolkit. Seit M2-8
> steht das GUI-Grundfundament: a11y-Baum nach AccessKit-Vokabular mit
> erzwungenen Grundgesetzen (ein Aktionsraum für alle vier Bedienwege,
> geprüfter Baum statt Halbwahrheit) und String-Schlüsseln statt hartem Text
> ([`rossgui`](rossgui), §21). Und seit M2-9 spricht
> [`rossnvme`](rossnvme) NVMe in reiner, no_std-Prüflogik — NVM-Profil-Tore,
> PRP-Deckel, MDTS-Grenzen, TRIM per Dataset Management, geprüfte
> Poll-Budgets; seit M2-10 dockt es im Kernel an echte Controller an
> (handgezeichnete PciIo-Rohbindung, eigener Ring bis zur Partitionstafel,
> abgenommen an QEMU `-device nvme`) — nach sieben Specspiegel-
> Korrekturen, die erst das echte Blech zeigte
> ([docs/07](docs/07-nvme-logic.md)). Und seit M2-11 ist der
> Btrfs-Read-only-Root auf echtem Medium bewiesen: beide Slot-Partitionen
> einer jeden Ross-Platte mounten über Firmware-BlockIO wie über Ross'
> eigenen NVMe-Ring — der leere Slot wird an der Prüfsumme abgewiesen,
> nicht durch Vertrauen übersehen
> ([docs/05](docs/05-btrfs-lesen.md)). Seit M2-12 schreibt Ross auch
> übers eigene Blech: der NVMe-Ring beweist seinen Schreibweg bei jedem
> Boot an der Scratch-Partition — das Schreibziel der Update-Bahn (§8)
> wird nur der inaktive Slot sein. Seit M2-13 läuft die A/B-Bahn auf
> diesem Ring: Bild signiert ins Depot gelegt, Vorgemerkt vorgeschaltet,
> beim nächsten Boot bestätigt oder rückgefallen
> ([docs/07](docs/07-nvme-logic.md)). Und seit M2-14 spricht
> [`rosshda`](rosshda) Intel-HDA-Controller über eine einzige
> `Geraet`-Naht — CORB/RIRB-Verb-Weg, Widget-Tastung, DAC- und Pin-Kur,
> Wiedergabe-DMA mit LPIB-Nachweis — host-geprüft gegen einen QEMU-treuen
> Mock (mit drei Lektionen: BDL-Einträge sind 16 Byte, nicht 8; Verb-Erfolg
> beweist nur die RIRB-Klingel; Pin-Eigenschaften beweist nur die
> Rücklese-Grenze der Firmware) und abgenommen an `-device intel-hda`
> nebst `hda-duplex` ([docs/08](docs/08-audio-hda.md)). Und seit M2-15
> spricht [`rossnet`](rossnet) Intel-e1000-Controller über eine einzige
> `Geraet`-Naht — EEPROM-MAC per EERD, RX/TX-Ringe mit Re-Arm,
> ARP-Austausch mit dem Gateway — host-geprüft gegen einen QEMU-getreuen
> Mock (mit drei Lektionen: EERD.DONE ist Bit 4, nicht Bit 1; QEMU hält
> die RX-Tür nach jedem RCTL-Griff eine Sekunde zu; der Filter läuft
> gegen das RA-Feld bei 0x5400) und abgenommen an `-device e1000` im
> User-Mode-Netz ([docs/09](docs/09-netz-e1000.md)). Und seit M3-1 steht
> die Desktop-Domäne [`rossshell`](rossshell): Targets, App-Raster,
> Verknüpfungen im Nutzerordner, Explorer-Sicht nach Rolle und das
> Einstellungs-Schema als einzige API (§18 Konfig-Parität) — 13
> Goldproben, je eine pro §5/§6/§10/§18/§19-Regel
> ([docs/11](docs/11-shell-domane.md)); und seit M3-2 malt der eigene
> Compositor [`rossdisplay`](rossdisplay) mit handgezeichnetem 5×7-Font
> (kein geliehenes Asset) Pixel, die die Goldproben **mit Namen und
> Stelle** verlangen — Fokus ist immer das vorderste Fenster,
> Überlappung entscheidet die Ordnung, unbekannte Zeichen werden
> sichtbar ([docs/12](docs/12-compositor.md)); und seit M3-3 steht der
> Desktop auf echtem GOP: Rücklese-Guard statt Wunschpuffer, das
> Startmenü öffnet auf **echten Tastendruck** (QEMU-HMP-Injektion), und
> die Pixelprobe im Screenshot verlangt Gold und Randgrau an benannten
> Stellen ([docs/13](docs/13-desktop-andock.md)); und seit M3-4 spricht
> Ross selbst IPv4/UDP/TCP: Köpfe und Prüfsummen nach RFC, Datagramme
> durch den echten e1000-Ring (DD quittiert), Fremdverkehr wie ICMP ist
> dem UDP-Leser Ballast statt Fehler — vier Beweisstufen von Goldprobe
> bis Live-Paket ([docs/14](docs/14-udp-ring.md)); und seit M3-5 spielt
> Ross selbst Musik: `ton.wav` von der Btrfs-Root durch WAV-Decoder,
> Mischer-Spur (§22) und HDA-DMA — der Verzehrszähler (Umläufe × Ring +
> LPIB) verbucht das Stück ganz, und die Spielerkarte ist mit
> Pixelprobe im Screenshot bewiesen
> ([docs/15](docs/15-media-pfad.md)); und seit M3-6 zeigt Ross
> bewegte Bilder: drei JPEG-Blenden von der Btrfs-Root durch eigenen
> Intra-Decoder, Blendengrenzen am Audio-Verzehrszähler — ein Zähler
> für Ton und Bild — und die Filmkarte als letzter Blt mit Blauprobe
> im Screenshot ([docs/16](docs/16-video-pfad.md)); seit M3-7c hat Ross
> eine eigene Anschlagtafel: dieselbe Login-Maschine bedient Konsole und
> Karte, prüft gegen das Kontentop der State-Partition und verriegelt nach
> fünf Fehlschlägen bis zum Neustart — nach gelungener Anmeldung spielt
> `login.wav` von der Btrfs-Root (erstes mehrsektriges EXTENT im Goldbild,
> 451 Prüfsummen-Steine); seit M3-7d baut der Installierer selbst die
> Zielplatte des Boot-Beweises — Anmeldung an Karte und Konsole,
> `login.wav` durch den HDA-DMA und die Schlusskarte im Screenshot-Pixel
> bewiesen, fünf Fehlschläge verriegeln ([docs/17](docs/17-anmeldung-und-login.md),
> [docs/18](docs/18-desktop-anwendung.md)); seit M3-8 steht Ross ein
> eigener Rettungsbau zur Seite: `rossrecovery` als host-geprüftes Werkzeug
> (Bestand, Inventur read-only, Rollback ohne Boden-Senkung,
> Modulsperrliste, Paketprüfung) und `ross-rescue.efi` als zweites
> Mini-Build-EFI — Bestand einer hängenden Lage, Sperrliste und Rollback
> B→A mit Rücklesung am echten Medium bewiesen
> ([docs/19](docs/19-rescue.md)); seit M3-9 nimmt Ross Modulpakete von
> Scheibe und Depot durch die Prüfkette auf — §10-Regeln, §17-Konsent an
> Karte und Konsole, Erststart-Wächter — und seit dem M3-Gate liest der
> Kernel die §9-Sperrliste selbst: gesperrte Module bleiben zu, von der
> Treibersuche über das Depot bis zur Ablage. Der Paketplan für M3
> steht in [docs/10](docs/10-m3-arbeitspakete.md). **Seitdem folgen M4–M7**
> (KI-Modul `rossai`, GPU-Compute + Multihead, Gast-Vollbild via `rosshyp`,
> Gaming-Modul + Launcher mit Ton über den Mischer) — der Stand je Meilenstein
> steht in der **Roadmap-Tafel unten**; M0–M8 ✅. **M8 — Betriebssicherheit
> unter Virtualisierung** ist fertig und stabil: RosS wiederholbar stabil als
> Gast + robuster eingebauter Hypervisor; alles in QEMU/nested-KVM abnehmbar,
> Regressionssuite als stehendes Gate (`scripts/m8-virtualisierung.sh`,
> docs/26). Der **Hardware-Track**
> (Spur B: M10 PCI-/ACPI-Geräte-Modell, M11 echte AC-HDA-Karte + natives
> Gaming/Vulkan) ist ausgearbeitet in [docs/25](docs/25-v2-echte-hardware.md),
> aber **geparkt**: M11-2 braucht eine belastbare AMD-GCN+-Karte. Nach dem
> Arbeitsprinzip („eine Baustelle fertig und stabil, bevor die zweite
> beginnt") ist M8 nun abgeschlossen — die **nächste Baustelle wird erst auf
> ausdrückliche Entscheidung des Autors geöffnet** (M9 AMD-V, M10 Hardware
> oder anderes).
> Architektur-Spezifikation: [`docs/00-zielbild-de.md`](docs/00-zielbild-de.md)
> (auch [auf Englisch](docs/00-zielbild-en.md)); Details:
> [`docs/01-module-mechanism.md`](docs/01-module-mechanism.md),
> [`docs/02-updates-and-audio.md`](docs/02-updates-and-audio.md),
> [`docs/03-block-and-gpt.md`](docs/03-block-and-gpt.md),
> [`docs/04-zram-and-scratch.md`](docs/04-zram-and-scratch.md),
> [`docs/05-btrfs-lesen.md`](docs/05-btrfs-lesen.md),
> [`docs/06-gui-grundfundament.md`](docs/06-gui-grundfundament.md),
> [`docs/07-nvme-logic.md`](docs/07-nvme-logic.md),
> [`docs/08-audio-hda.md`](docs/08-audio-hda.md),
> [`docs/09-netz-e1000.md`](docs/09-netz-e1000.md),
> [`docs/10-m3-arbeitspakete.md`](docs/10-m3-arbeitspakete.md),
> [`docs/11-shell-domane.md`](docs/11-shell-domane.md),
> [`docs/12-compositor.md`](docs/12-compositor.md),
> [`docs/13-desktop-andock.md`](docs/13-desktop-andock.md),
> [`docs/14-udp-ring.md`](docs/14-udp-ring.md),
> [`docs/15-media-pfad.md`](docs/15-media-pfad.md),
> [`docs/16-video-pfad.md`](docs/16-video-pfad.md),
> [`docs/17-anmeldung-und-login.md`](docs/17-anmeldung-und-login.md),
> [`docs/18-desktop-anwendung.md`](docs/18-desktop-anwendung.md),
> [`docs/19-rescue.md`](docs/19-rescue.md),
> [`docs/20-m4-ki-modul.md`](docs/20-m4-ki-modul.md),
> [`docs/21-m5-gpu-compute.md`](docs/21-m5-gpu-compute.md),
> [`docs/22-m6-gast-vollbild.md`](docs/22-m6-gast-vollbild.md),
> [`docs/23-sicherheits-modell.md`](docs/23-sicherheits-modell.md),
> [`docs/24-m7-gaming-modul.md`](docs/24-m7-gaming-modul.md),
> [`docs/25-v2-echte-hardware.md`](docs/25-v2-echte-hardware.md),
> [`docs/26-m8-virtualisierung-stabil.md`](docs/26-m8-virtualisierung-stabil.md).

## Was Ross anders macht

- **Module, keine Distro-Pakete.** Jede Funktion kommt als signiertes
  `.rpp`-Paket mit deklarierten Capabilities; das Deinstallieren eines Moduls
  kann den Boot nie beschädigen (geschützte Klassen: `core`/`system` sind
  nicht entfernbar).
- **Installation pro Nutzer, Teilbarkeit auf Wunsch.** Nutzer installieren
  Spiele ohne Admin-Rechte in ihren eigenen Ordner; Spiele können read-only
  mit anderen Nutzern geteilt werden — Binaries einmal gespeichert,
  Spielstände und Einstellungen strikt pro Nutzer.
- **Sicherheit als Kette, nicht als Patch.** UEFI Secure Boot → Bootloader
  prüft Kernel → Kernel prüft Module (ed25519 + BLAKE3), Anti-Rollback,
  A/B-Slots mit automatischer Rückkehr auf den letzten funktionierenden Stand.
- **Gaming gleichberechtigt.** Dediziertes Gaming-Modul (Vulkan, Launcher);
  Vollbild-Windows/Linux-Gäste per GPU-Passthrough in V1, native
  Spiele-Laufzeit für V2 geplant; in V2 bringt Ross den Ton auch auf
  echte Onboard-Soundkarten (Codec-Enumeration, PCI-Backend — durch
  denselben Mischer wie der Gast, §22). Nur 64-Bit (x64+) — kein Alt-32-Bit-Kernel.
- **Integrierter KI-Assistent.** Lokale Inferenz (llama.cpp) als Standard,
  Cloud optional; Fensterzugriff nur per ausdrücklichem Consent pro Fenster,
  jede Systemänderung ist eine Vorschau-Transaktion mit Rückrollrecht.
- **Barrierefreiheit ab Tag 1.** Vier gleichwertige Bedienwege:
  Tastatur+Maus, Sprachsteuerung, Screenreader und Controller — alle laufen
  auf denselben Aktionsraum. UI-Texte sind von Anfang an Übersetzungs-Schlüssel
  (Deutsch + Englisch zu V1).
- **Schonend zur Hardware.** Read-only-Systembild, Btrfs mit Snapshots,
  zRAM-zuerst-Speicherstrategie, SSD-/NVMe-freundliche Minimal-Schreiblast.

## Roadmap (Kurzfassung)

| Meilenstein | Ergebnis |
|---|---|
| **M0** ✅ | Bootloader (UEFI+CSM, A/B-Slots, OS-Erkennung) + Minimal-UEFI-Kernel, bootbar in QEMU |
| **M1** ✅ | Modul-Mechanismus (`.rpp`, Signaturen, Lifecycle, IPC, Rollback) + Identitäten |
| **M2** ✅ | Btrfs + Read-only-Root + zRAM + Audio/Netzwerk + signierte A/B-Updates — bewiesen an NVMe, intel-hda und e1000 unter QEMU |
| **M3** ✅ | Desktop-Shell, Explorer, Einstellungen, Installer, Rescue-System + Paketverwaltung mit §17-Konsent und §9-Sperrliste — bewiesen an GOP-Karte, Konsole und echten Medien unter QEMU; Arbeitspakete: [`docs/10`](docs/10-m3-arbeitspakete.md) |
| **M4** ✅ | Eigener Inferenz-Kern (`rossai`: GGUF-Leser, Quantisierung, BPE, Sammler, Sprecher) + KI-Dienst durch den eigenen Stapel — bewiesen an echtem GGUF-Bild, echtem POST und Wirtantwort unter QEMU; Sprachsteuerung/Screenreader (§21) sind Folge und folgen als Anträge; Arbeitspakete: [`docs/20`](docs/20-m4-ki-modul.md) |
| **M5** ✅ | GPU-Compute: eigener Bochs-VBE-Treiber (`rossgpu`, zweiter Kopf mit echtem EDID), Compute-Schiene (`rossai::geraet` — Backend-Vertrag + CPU-Referenz, bitgleich zum direkten Pfad), Multihead im Compositor (Kopf-Register, Hotplug-Bergung, Rückgabe an die Konsole) und KI am Gerät (chat.completion über die Schiene, Antwort-Gold bytegenau) — bewiesen im Volltrieb unter QEMU; eine gerättragende Rechen-Maschine braucht ein echtes Rechen-Gerät (Grenze, in [`docs/22`](docs/22-m6-gast-vollbild.md) festgehalten — die Schiene bleibt die Naht); Arbeitspaket: [`docs/21`](docs/21-m5-gpu-compute.md) |
| **M6** ✅ | Gast-Vollbild (V1-Spielweg): eigener VMX-Hypervisor (`rosshyp`) ✅, Gast-display per Framebuffer-Fenster ✅ (72/72 Pixel), Gast-Audio über virtio-sound-Nachbau im MMIO-Fenster ✅ (LPIB-Verzehr + 440-Hz-Sonde bewiesen), Cloud-Modul (HTTP-Mount im Explorer) ✅ (TCP-Kläger, 1281 Bildbytes + Pixel-Wiederkunft 25/25 bewiesen); Tor M6 ✅ (Audit: 9 Funde, 4 gast-reichbare behoben, docs/23) — Arbeitspaket: [`docs/22`](docs/22-m6-gast-vollbild.md) |
| **M7** ✅ | Gaming-Modul + Launcher: Spiel-Vertrag/Katalog/`game.raider` (`rossspiele`, `forbid(unsafe)`), ein persistenter `rossaudio::Mixer` im Kernel mit Andockung nur übers Manifest-Rechtsschild (Cap `audio`, §22), Launcher-Takt (Bild + Ton + Taste + GOP-Rücklese), Startmenü — **Spiele mit Ton hart bewiesen** (Beweislauf: `game.raider` 389 Rahmen, `Underruns 0`, Bild zurückgelesen, Sonde 478,9 Hz 3,2 s; Grundton trägt den Ton extern messbar); Tor M7 ✅ (Audit: 3 Funde — Reentranz-Ausleihe, Mischer-Kappe/Sättigung, `klange`-Deckel — alle behoben, docs/23); Nachforderung Onboard-Soundkarte außerhalb des Gasts als V2-Aufgabe in [`docs/24`](docs/24-m7-gaming-modul.md) |
| **M8** ✅ | **Betriebssicherheit unter Virtualisierung** — RosS wiederholbar stabil **als Gast** (QEMU-Matrix: 4 Zeilen × N Boots, feste END-Marke, kein Flake/Panik, deterministisch) **und** eingebauter Hypervisor `rosshyp` robust: wiederholter Gastbetrieb ohne Zustands-Leck, **Gast-Absturz isoliert** (kaputter Gast = #PF jenseits Gast-Tafel + EPT → Wirt überlebt, VMXOFF sauber, nächster Gast startet: `Gast-Kaefig: 3/3`), VMX-Sonde unter realem KVM flag-treu (mit `+vmx` Root, ohne `-vmx` kein MSR-Griff). Alles in QEMU/nested-KVM abnehmbar; Suite `scripts/m8-virtualisierung.sh` als stehendes Gate (21 Boote grün); Tor M8 ✅ (docs/23) — Arbeitspaket: [`docs/26`](docs/26-m8-virtualisierung-stabil.md) |
| **M9** ⏸ *(geparkt)* | **AMD-V/SVM-Backend für `rosshyp`** (VMCB statt VMCS) — `rosshyp` ist heute Intel-VMX-only; der AMD-Pfad ist ein eigener großer Brocken. Trigger: nach M8, wenn die AMD-Baustelle ansteht. [`docs/26`](docs/26-m8-virtualisierung-stabil.md) |
| **M10** ⏸ *(geparkt)* | **Spur B / echte Hardware** — lauffähiges Geräte-Modell: PCI- + ACPI-Enumeration zur Bootzeit, Treiber-Bindung nach IDs (virtio wird *eine* Bindung), echte Treiber pollend: AHCI/SATA, USB-HID, Anzeige per PCI-BAR; IOMMU-Härtung optional. QEMU stellt genau diese echten PCI-Geräte bereit → im QEMU gültig abnehmbar. Arbeitspaket + Abnahme: [`docs/25`](docs/25-v2-echte-hardware.md) |
| **M11** ⏸ *(geparkt)* | **V2-Ton + natives Gaming** — echte AC-HDA-Onboard-Soundkarte (Intel-HDA gegen `intel-hda`: CORB/RIRB, Codec-Verbs, Format-Handschlag, speist denselben `rossaudio`-Mixer wie M7; 440-Hz-Sonde durch den HDA-Pfad) — im QEMU beweisbar; natives Gaming/Vulkan am echten Gerät (Geräte-Enum + Pipeline beweisbar, Vollbild/FPS nur auf echtem AMD-Rechner). Arbeitspaket + Grenzen: [`docs/25`](docs/25-v2-echte-hardware.md) |
| **M12** ✅ *(Software)* | **Datei- und Paket-Zweck** — `.rpp`/`.rex` deklarieren je Datei ihren **Zweck** (`enum Dateizweck`) und benennen ihren **Starteinstieg** im signierten Manifest (neues ABI `ross/2`); **fail-closed** geprüft (kein Einstieg ⇒ kein Start, keine Ausführung nach Endung §17); als **Datei-Katalog** zur Laufzeit bereitgestellt (`was_ist(pfad)`) — nur deklarierte Dateien sichtbar. **Abnahme bewiesen:** ein aufnehmendes Programm (Sinnbild: die RustEngine) nimmt seinen Dateibaum über die echte Prüfkette nach Zweck auf und verweigert Nicht-Einstieg-Dateien (`rosspaket/tests/engine_aufnahme.rs`); Engine-Anbindung als dokumentierter Downstream-Handoff. Rein in QEMU/Host abgenommen; öffnet keine Hardware-Baustelle. Spezifikation: [`docs/29`](docs/29-datei-paket-konzept.md) · Arbeitspakete + Tor: [`docs/30`](docs/30-m12-datei-paket-zweck.md) |
| **M13** ⏳ *(aktuell, Software)* | **Echte Krypto-Wurzel (S-1)** — ersetzt im ganzen Repo den dokumentierten FNV-1a-Platzhalter durch **handimplementierte** Krypto in `rosslib` (`no_std`, `forbid(unsafe_code)`, **keine Fremd-Crates**): **SHA-256/512** (FIPS 180-4) + **Ed25519** (RFC 8032), gold-getestet gegen Standard-Vektoren. Dockt an die **bestehenden** Traits (`Digester`/`Signer`/`SignatureVerifier`) an — **keine** Grenze verschiebt sich; das Toy-Backend bleibt als Test austauschbar grün. Macht die Vertrauenskette (V1-Signaturpflicht, A/B-Update, M12-Zweck-Unterschrift) erstmals **real**. Rein in QEMU/Host abnehmbar; öffnet keine Hardware-Baustelle. Arbeitspakete + Tor: [`docs/31`](docs/31-m13-krypto-wurzel.md) · Sicherheitspunkt: [`docs/23`](docs/23-sicherheits-modell.md) |

Details und alle Architektur-Entscheidungen: [`docs/00-zielbild-de.md`](docs/00-zielbild-de.md). Das Sicherheitsmodell — was RosS von Haus aus gegen Viren, Ransomware, Trojaner, DDoS und Ausbrüche impft — steht in [`docs/23`](docs/23-sicherheits-modell.md).

## Repository-Aufbau

```
rosslib/   Schutzklassen, Install-Scope, A/B-Slot-Logik (no_std, getestet)
rossmod/   Modul-Mechanismus: Manifest, .rpp, Lifecycle, Broker/IPC, Updates
rossaudio/ Audio-Kern: Mischer mit Latenzpfad, §22-Andockregeln
rossblk/   Blockebene: BlockDevice, strenger GPT, Ross-Partitionierungsplan
rosszram/  Speicherschonung: LZ4-komprimierter Auslagerungsbehälter (zRAM)
rossbtrfs/ Read-only-Btrfs-Leser: Superblock, Freespace-Tree, Slot-Check
rossgui/   GUI-Grundfundament: a11y-Baum (AccessKit-Vokabular), i18n
rossnvme/  NVMe-Hostkern: Admin-/IO-Pfad, PRP, MDTS, TRIM — über Geraet-Naht
rosshda/   Intel-HDA-Treiber: CORB/RIRB, Widget-Kur, Wiedergabe-DMA
rossnet/   e1000-Treiber: EEPROM-MAC, RX/TX-Ringe, ARP — über Geraet-Naht
rossshell/ Desktop-Domäne: Targets, App-Raster, Verknüpfungen, Einstellungen
rossdisplay/ Compositor: eigener 5×7-Font, RGBA-Flaeche, Fensterstapel
kernel/    Kernel-Skelett (host-testbare Logik; UEFI-Einstieg folgt)
boot/      Bootloader-Logik: OS-Erkennung per Signatur, Slot-Wahl
docs/      Zielbild/Spec, Toolchain-Notizen, Referenzen
```

## Bauen & Testen (Host, offline, ohne Abhängigkeiten)

```sh
cargo test --workspace --offline
```

Benötigt Rust 1.98+; kein Netzwerkzugriff nötig. (Auf der Build-Maschine des
Maintainers wird die gepinnte geteilte Toolchain über ein eigenes `env.sh`
aktiviert — dieser Schritt ist umgebungsspezifisch, jede Standard-Rust-
Installation funktioniert identisch.)

Für das echte bootbare UEFI-Image ist die isolierte Toolchain unter `.tools/`
zuständig (getrennt, damit die geteilte System-Toolchain nie angefasst wird) —
siehe [`docs/TOOLCHAIN.md`](docs/TOOLCHAIN.md).

**Stabilität in Virtualisierung (M8-Gate).** Die Meilensteine M8-1..3 sind zu
einer laufenden Suite gebündelt; sie ist das stehende Tor für „stabil in
Virtualisierung":

```sh
scripts/m8-virtualisierung.sh [N]   # N Boots je Teilbeweis (Standard 5)
```

Sie fährt `stabilitaet.sh` (Wiederholbarkeit + saubere Degradation, TCG),
`gastkaefig.sh` (Gast-Absturz isoliert, Neustart) und `gastkvm.sh` (VMX-Sonde
unter realem KVM, beide Flag-Lagen). Die beiden letzten brauchen `/dev/kvm`
und sagen ohne echtes KVM klar ab (dann fährt nur der TCG-Teil). Volles Tor nur
auf einem KVM-Rechner. Details: [`docs/26`](docs/26-m8-virtualisierung-stabil.md).

## Mitwirken

Die Architektur ist entschieden (v16) und in
[`docs/00-zielbild-de.md`](docs/00-zielbild-de.md) dokumentiert; Issues und
Diskussionen sind auf Englisch oder Deutsch willkommen. Bevor Änderungen an
Kern-Entscheidungen (Modulformat, Vertrauenskette, Schutzklassen) vorgeschlagen
werden, bitte die Spezifikation lesen.

## Lizenz

GPL-3.0-only. Siehe [LICENSE](LICENSE).
