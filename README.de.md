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

> ⚠️ **Status: Entwicklung — M0–M8 ✅ · M12–M17 ✅ (inkl. M21) · aktuelle
> Baustelle: M18.** Das `ross-kernel.efi` (PE32+ EFI-App) **bootet in
> QEMU/UEFI** und spricht echte PCI-Geräte im Poll-Betrieb an: NVMe
> ([`rossnvme`](rossnvme)), Intel-HDA ([`rosshda`](rosshda)) und e1000
> ([`rossnet`](rossnet)) je über eine einzige `Geraet`-Naht, host-geprüft gegen
> QEMU-treue Mocks; die Geräte-Grundlage legt prüfsummengeprüfte
> ACPI-/PCI-Enumeration mit Bindung nach Vendor/Device/Class ([`rossinventar`](rossinventar),
> M17, [docs/35](docs/35-m17-geraete-enumeration.md)). Die Vertrauenskette ist
> seit M13 **echte Krypto**: handimplementiertes SHA-256/512 + Ed25519 in
> `rosslib` (keine Fremd-Crates, Gold gegen FIPS 180-4/RFC 8032), ein
> anhängendes, hash-verkettetes Ereignisjournal auf der State-Partition (M14),
> eine zweckgebundene Anker-Tafel mit Quorum — Wechsel nur auf echten
> Tastendruck — und Prüfer-Urkunden (M21), eine Ausführungspforte im
> Produktionspfad (M15) sowie Änderungswächter und Köderfeld gegen Ransomware
> (M16). **Aktuelle Baustelle M18**
> ([docs/36](docs/36-m18-echte-block-eingabe.md)): USB-Tastatur über Ross'
> eigenen xHCI-Treiber ([`rossusb`](rossusb), HID-Boot-Protokoll, gepollt) ist
> **bewiesen** — der Login läuft vollständig über Ross' Pfad, jeder Anschlag
> mit eigener Logzeile, der Firmware-Treiber wird vor der Übergabe abgemeldet
> und i8042/ConIn bleibt Rückfall. Als nächstes dort: AHCI/SATA pollend mit
> Hash-Identitäts-Beweis gegen den virtio-Pfad. M19 (Anzeige per PCI-BAR zur
> Laufzeit, IOMMU, echter Klang) schließt die QEMU-Gerätespur ab; M22 ([docs/41](docs/41-m22-glasfaser-82599.md)) bringt
> den 82599ES-Glasfaser-Treiber (erst datenblatt-verifizierter Mock, dann
> Silizium per VFIO-Durchreichung). **Geparkt** bis echtes Blech da ist:
> AMD-V (M9), Vulkan-Vollbild, Blank-Metal-Boot.
> Architektur-Spezifikation: [`docs/00-zielbild-de.md`](docs/00-zielbild-de.md)
> (auch [auf Englisch](docs/00-zielbild-en.md)); Sicherheitsmodell (V1–V7,
> S-Pakete): [`docs/23`](docs/23-sicherheits-modell.md); Mechanik-Details:
> docs/01–19; Meilensteintafeln: docs/20–26 (M4–M8) und docs/29–41 (M12–M22);
> Toolchain: [`docs/TOOLCHAIN.md`](docs/TOOLCHAIN.md).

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
  prüft Kernel → Kernel prüft Module (echtes ed25519 + SHA-256), Anti-Rollback,
  A/B-Slots mit automatischer Rückkehr auf den letzten funktionierenden Stand;
  jeder abgewiesene Pfad bleibt im anhängenden Ereignisjournal beweisbar.
- **Nichts deuten, nie.** Fremde Partitionen werden nur nach Typ-GUID und
  Superblock-Magic benannt (nie gelesen), Ausführung braucht deklarierten
  Zweck und bürgenden Anker auf der Tafel, unbekannte Systemaufrufe und
  Geräte werden **namentlich abgesagt** (§17 — das höchste Gesetz des Projekts).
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
| **M4** ✅ | Eigener Inferenz-Kern (`rossai`: GGUF-Leser, Quantisierung, BPE, Sammler, Sprecher) + KI-Dienst durch den eigenen Stapel — bewiesen an echtem GGUF-Bild, echtem POST und Wirtantwort unter QEMU; Arbeitspakete: [`docs/20`](docs/20-m4-ki-modul.md) |
| **M5** ✅ | GPU-Compute: eigener Bochs-VBE-Treiber (`rossgpu`, zweiter Kopf mit echtem EDID), Compute-Schiene (`rossai::geraet`, bitgleich zum CPU-Pfad), Multihead im Compositor, KI am Gerät (Antwort bytegenau) — bewiesen im Volltrieb unter QEMU; Arbeitspaket: [`docs/21`](docs/21-m5-gpu-compute.md) |
| **M6** ✅ | Gast-Vollbild (V1-Spielweg): eigener VMX-Hypervisor (`rosshyp`), Gast-Display per Framebuffer-Fenster, Gast-Audio über virtio-sound-Nachbau, Cloud-Modul; Tor ✅ (Audit: 9 Funde, 4 gast-reichbare behoben, docs/23); Arbeitspaket: [`docs/22`](docs/22-m6-gast-vollbild.md) |
| **M7** ✅ | Gaming-Modul + Launcher: `game.raider` (`rossspiele`, `forbid(unsafe)`), ein persistenter Mischer im Kernel (§22) — **Spiele mit Ton hart bewiesen** (389 Rahmen, `Underruns 0`, Sonde 478,9 Hz extern messbar); Tor ✅ (docs/23); Arbeitspaket: [`docs/24`](docs/24-m7-gaming-modul.md) |
| **M8** ✅ | **Betriebssicherheit unter Virtualisierung** — RosS wiederholbar stabil **als Gast** (QEMU-Matrix, saubere Degradation) **und** Hypervisor robust (Gast-Absturz isoliert, `Gast-Kaefig: 3/3`, VMX-Sonde unter realem KVM flag-treu); Suite `scripts/m8-virtualisierung.sh` als stehendes Gate (21 Boote grün); Tor ✅ — [`docs/26`](docs/26-m8-virtualisierung-stabil.md) |
| **M9** ⏸ *(geparkt)* | **AMD-V/SVM-Backend für `rosshyp`** (VMCB statt VMCS) — eigener großer Brocken nach dem Hardware-Start |
| **M10/M11** ↦ *(umgelegt)* | Die Spur B / echte Hardware ist **entflochten**: der QEMU-abnehmbare Teil läuft als **M17–M19** (Geräte-Grundlage, Block/Eingabe, Anzeige/IOMMU/Klang); was echtes Blech braucht (Vulkan-Vollbild, Blank-Metal), bleibt bei V2 geparkt — [`docs/25`](docs/25-v2-echte-hardware.md) |
| **M12** ✅ *(Software)* | **Datei- und Paket-Zweck** — je Datei **Zweck** + **Starteinstieg** im signierten Manifest (ABI `ross/2`), fail-closed, als Datei-Katalog zur Laufzeit (`was_ist`); Aufnahme nach Zweck bewiesen (`rosspaket/tests/engine_aufnahme.rs`); Spezifikation: [`docs/29`](docs/29-datei-paket-konzept.md), Tor: [`docs/30`](docs/30-m12-datei-paket-zweck.md) |
| **M13** ✅ *(Software)* | **Echte Krypto-Wurzel (S-1)** — handimplementiertes **SHA-256/512** (FIPS 180-4) + **Ed25519** (RFC 8032) in `rosslib` (`no_std`, `forbid(unsafe_code)`, keine Fremd-Crates), gold-getestet, an die bestehenden Traits angedockt — die Vertrauenskette wird real; Arbeitspakete + Tor: [`docs/31`](docs/31-m13-krypto-wurzel.md) |
| **M14** ✅ | **Ereignisjournal & Beweiskette (S-3 + S-8)** — anhängendes, mit SHA-256 verkettetes Journal auf der State-Partition; erste Einspeiser (V1-Absagen, EPT-Verletzungen); Behörden-Übergabe nur auf Nutzerbefehl; Zwei-Boot-Persistenz bewiesen; [`docs/32`](docs/32-m14-ereignisjournal.md) |
| **M21** ✅ | **Anker-Tafel & Prüfer-Nachweis (S-10)** — zweckgebundene Anker mit Quorum N von M, Wechsel nur auf echten Tastendruck, Anti-Rollback-Boden, Prüfer-Urkunden im Paket (Autor zählt nie mit); offener Punkt: Zeitquellen-Frage; [`docs/39`](docs/39-m21-anker-tafel-und-pruefer-nachweis.md) |
| **M15** ✅ | **Ausführungspforte (V3)** — Signatur → Tafel (pflichtgebunden, asymmetrisch) → Zweck als *eine* Pforte im Produktionspfad; 19 benannte Absagegründe, jeder Fund im Journal; Rotation & Widerruf über drei Boote bewiesen (`scripts/wechsel-qemu.sh`); [`docs/33`](docs/33-m15-ausfuehrungspforte.md) |
| **M16** ✅ | **Ransomware-Abwehr (S-2 + S-6; V4/V8)** — Änderungswächter in Ross' eigener Mappe (`rossmappe`, umkehrbare Auto-Sperre, 1000-Schreib-Sturm auf Host + QEMU), Köderfeld (stufig bremsen, nie sperren), Muster-Report (eine Anomalie-Karte); [`docs/34`](docs/34-m16-ransomware-abwehr.md) |
| **M17** ✅ | **Geräte-Grundlage** — prüfsummengeprüfte ACPI-/PCI-Enumeration (`rossinventar`, kein `unsafe`), Bindung nach Vendor/Device/Class, Fähigkeits-Tafel, Gerätetausch-Beweis in q35 (`scripts/gervat-qemu.sh`, `tausch-qemu.sh`); [`docs/35`](docs/35-m17-geraete-enumeration.md) |
| **M18** 🔨 *(aktuell)* | **Echte Block-/Eingabegeräte** — USB-Tastatur über Ross' eigenen xHCI-Treiber (`rossusb`, HID-Boot-Protokoll, gepollt) **am Login bewiesen** (je Anschlag eine benannte Logzeile, Firmware-Treiber vorher abgemeldet, harte Deskriptor-Kappen); pollender `ich9-ahci` mit Hash-Identitäts-Beweis gegen den virtio-Pfad folgt; [`docs/36`](docs/36-m18-echte-block-eingabe.md) |
| **M19** | **Anzeige-Laufzeit + IOMMU + echter Klang** — Anzeige per PCI-BAR zur Bootzeit, DMA-Isolation via `intel-iommu`, echtes `intel-hda`-Backend am selben Mischer; [`docs/37`](docs/37-m19-anzeige-iommu-klang.md) |
| **M22** 🔨 *(in Arbeit)* | **Glasfaser 82599ES (ixgbe)** — zweiter Netztreiber-Kern im `rossnet`-Crate; M22-0 Host-Kern **genommen** (ixgbe-Logik + 15 Goldproben am datenblatt-treuen Mock), M22-1 Naht + Bindung **genommen** (Fähigkeits-Zeile `netz 8086:10FB` zusammen mit dem lebenden Dispatch committet; Standard- und Tauschlauf unter QEMU GRÜN, ARP-/HTTP-Bahnen sagen dem 82599 benannt ab), M22-2 Harness `scripts/glasfaser-qemu.sh` **bereit** (Fail-closed-Pfad geprüft; dem Build-Gast fehlt noch das IOMMU — Durchreichung braucht einen vIOMMU-Neustart); [`docs/41`](docs/41-m22-glasfaser-82599.md) |
| **M20** *(Fernziel)* | **Desktop-Sitzung** — dauerhafter Ereignis-Loop, Maus-/Zeigerpfad, überlappende lebende Fenster, abreißbare App-Prozesse im eigenen Adressraum; keine neue Vertrauensgrenze; [`docs/38`](docs/38-m20-desktop-sitzung.md) |

Details und alle Architektur-Entscheidungen: [`docs/00-zielbild-de.md`](docs/00-zielbild-de.md). Das Sicherheitsmodell — was RosS von Haus aus gegen Viren, Ransomware, Trojaner, DDoS und Ausbrüche impft — steht in [`docs/23`](docs/23-sicherheits-modell.md). Ferne Ziele (Andock-Schicht, Tausch-Modus, Blech-Korpus) sind als Visionsschrift in [`docs/40`](docs/40-ferne-ziele-andock-tausch.md) festgehalten.

## Repository-Aufbau

```
rosslib/      Schutzklassen, Install-Scope, A/B-Slot-Logik + echte Krypto (SHA-2, Ed25519)
rossmod/      Modul-Mechanismus: Manifest, .rpp, Lifecycle, Broker/IPC, Updates
rossaudio/    Audio-Kern: Mischer mit Latenzpfad, §22-Andockregeln
rossblk/      Blockebene: BlockDevice, strenger GPT, Ross-Partitionierungsplan, Zustand
rosszram/     Speicherschonung: LZ77 + zRAM-Pool mit Budget und LRU, Scratch-Slots
rossbtrfs/    Read-only-Btrfs-Leser: Prüfsumme vor jedem Feldwort
rossgui/      GUI-Grundfundament: a11y-Baum (AccessKit-Vokabular), i18n, ein Aktionsraum
rossnvme/ rosshda/ rossnet/ rossusb/   Geräte-Kerne auf einer `Geraet`-Naht:
              NVMe, Intel-HDA, e1000, xHCI+HID — gepollt, Mock-geprüft, no_std
rossgpu/      Anzeigen-Gerät: Bochs-VBE/std-VGA, Modusverhandlung, EDID
rossdisplay/  Compositor: eigener 5×7-Font, RGBA-Fläche, Fensterstapel mit Fokus
rossshell/    Desktop-Domäne: Targets, App-Raster, Verknüpfungen, Einstellungen
rossmedia/ rossvideo/   WAV-Spieler, JPEG-Intra-Decoder — ein Taktzähler für Ton und Bild
rossspiele/   Gaming-Modul: Spiel-Vertrag, Katalog, `game.raider`
rossai/ rossmodell/     Inferenz-Kern (GGUF, BPE, Sprecher), Modell-Ablage
ross-orakel/  maschinenlesbare Gegenprüfung (V1): Decoder, symbolischer Gast-Durchgang
rosshyp/      Hypervisor-Kern (VMX, Gast-Vollbild, M8-Isolationsbeweise)
rosspaket/    Paketverwaltung: Verlagsanker, Angebote, Konsent, §18-CLI-Gegenstück
rossinstall/ rossrecovery/ rossrescue/  Installierer, Rescue-Werkzeug, Rescue-.efi
rossjournal/  anhängendes, hash-verkettetes Ereignisjournal (S-3)
rossanker/    Anker-Tafel + Prüfer-Urkunden (S-10)
rossmappe/    Ross' eigener schreibbarer Dateispeicher mit Änderungswächter (S-2)
rossinventar/ prüfsummengeprüfte ACPI-/PCI-Enumeration + Treiber-Bindung (M17)
kernel/       Kernel (freestanding, UEFI-only; Kernlogik host-testbar)
boot/         Bootloader-Logik: OS-Erkennung per Signatur, Slot-Wahl
docs/         Zielbild/Spec (00), Sicherheitsmodell (23), Meilensteintafeln (29–41)
scripts/      QEMU-Abnahme-Läufe je Meilenstein (z. B. `gervat-qemu.sh`,
              `sturm-qemu.sh`, `wechsel-qemu.sh`, `m8-virtualisierung.sh`)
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
Je Meilenstein liegt ein eigener QEMU-Abnahme-Lauf unter `scripts/`
(`*-qemu.sh`); die Treiber-Einzelnachweise (M2/M17) heißen
`gervat-qemu.sh` und `tausch-qemu.sh`.

## Mitwirken

Die Architektur ist entschieden (v16) und in
[`docs/00-zielbild-de.md`](docs/00-zielbild-de.md) dokumentiert; Issues und
Diskussionen sind auf Englisch oder Deutsch willkommen. Bevor Änderungen an
Kern-Entscheidungen (Modulformat, Vertrauenskette, Schutzklassen) vorgeschlagen
werden, bitte die Spezifikation lesen.

## Lizenz

GPL-3.0-only. Siehe [LICENSE](LICENSE).
