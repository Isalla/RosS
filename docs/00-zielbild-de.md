# Ross — Zielbild & Architektur (Entwurf v16)

*[English](00-zielbild-en.md)*

**Name:** RosS = **R**ust **o**pen **s**ource **S**ystem.

Ziel: Ein **GPL Open-Source**, stabiles, sicheres, modulares OS in Rust, das sich
nach dem Boot wie ein normales Betriebssystem anfühlt, aber aus austauschbaren
Modulen besteht — **stärker aufs Spielen optimiert als Linux, nicht erst Jahre
später**. Unternehmen fahren es als sicheres Arbeits-OS (nur Basis-Module); privat
installiert man Gaming-/KI-/Gast/Cloud-Module dazu.

Ross entwickelt **kein** Windows/Linux/macOS nach und **keinen** Browser/LLM-Kern
neu. Diese Dinge laufen als Module (Gast/KI) oder werden nur gebootet (Bootloader).

Designprinzipien:
- **GPL Open-Source** (von Anfang an; Community kann Module bauen).
- **Nur 64-Bit (x64+)** — kein 32-Bit-Kernel, keine 32-Bit-ABI; 32-Bit nur im Gast (§18).
- **Multithreading-fähiger Kernel** (SMP, Preemption) — Kernfähigkeit, kein Modul.
- **Multihead-fähig** (mehrere Monitore, First-Class im Compositor).
- **Ressourcen sparend** (kleiner Grundverbrauch, Module kosten nur wenn aktiv).
- **Speicherschonend (SSD/NVMe)** — read-only-Systembild, zRAM+Scratch-Partition, TRIM (§7).
- **Appliance-Updates** — A/B, signiert, install-on-reboot (§8).
- **Vertrauenskette** — Secure Boot → Kernel → Module, ed25519 (§15); Endung ≠ Vertrauen (§17).
- **Privilegientrennt** — versteckte System-Accounts + Rollen Admin/Benutzer (§6).
- **Selbst-erhaltend** — systemkritische Teile geschützt; Rescue-System (§9).
- **Leicht zu bedienen** — Defaults, ein Konfig-Ort, geführte Ersteinrichtung.
- **Headless-fähig** — Konsole- und Desktop-Schicht getrennt; Server ohne GUI (§18).

## 1. Architektur-Ebenen

0. **Bootloader** (eigenes, kleines Programm) — wählt OS/Slot, bootet Ross, das
   **Rescue-System** (§9) oder gibt an Windows/Linux/macOS weiter (§2); prüft Signaturen (§15).
1. **Kernel** (klein, stabil, unveränderlich, **UEFI-only, nur x86_64 long mode**) —
   Scheduler (**Multithreading/SMP**, Preemption), Speicher, IPC, **Identitäten/Isolation** (§6).
   Kein 32-Bit-Modus im Kernel.
2. **Modul-Mechanismus** — Signatur, ABI-Kompatibilität, Lifecycle, Transaktionen,
   Rollback, Schutzklassen. Kern von Ross' Identität.
3. **Systemdienste (Ports)**:
   - `display.compositor` + Fenstermanager (**Multihead**)
   - `audio.mixer` + Treiber (→ Lautstärkeregler)
   - `network` (→ Browser, Updates, Rescue-Pakete, Cloud)
   - `fs` (**Btrfs**: CoW + Snapshots, §7–§8) (→ Explorer, Cloud-Mounts)
   - `ai.inference` (lokal llama.cpp ODER Cloud/strata)
   - `gpu.compute` (Vulkan — KI *und* Gaming)
4. **Shell** — Startknopf, Taskleiste, Fensterdeko, Rechtsklick, Benachrichtigungen.
5. **Apps (Module)** — Explorer, Browser, Einstellungen, Modul-/Programmverwaltung,
   Paketmanager. Geschützt gemäß §5, Identity gemäß §6.

## 2. Bootloader (V1 textbasiert, V2 optional grafisch) — FESTGELEGT

Textliste, Pfeiltasten hoch/runter, Enter bootet; V1 bewusst „nix aufwendiges".
Feste, **geschützte** Einträge (nie löschbar): **Ross** + **Ross Rescue** (§9) +
gefundene Fremd-OS.

**Entschieden:** Ross-Kernel **UEFI-only und nur 64-Bit** (x86_64 long mode — UEFI übergibt
direkt im 64-Bit-Modus, kein 32/16-Bit-Trampolin im Kernel). Bootloader fährt
**UEFI + CSM**, damit BIOS-only (Win95) *und* UEFI (Win11) erreichbar sind — die gesamte
16/32-Bit-Arbeit (CSM-Chainload) liegt **allein im Bootloader vor dem Kernel**, nie im Kernel.
Er wählt den **aktiven A/B-Slot** (§8) und prüft Signaturen (§15).

| Zielsystem | Weg | V1 |
|---|---|---|
| Linux | LinuxBootProto / Multiboot (Kernel+initrd) | ✅ leicht |
| Windows 95–XP | BIOS-Chainload (Real-Mode, INT13h) — via CSM | ✅ |
| Windows Vista–11 | UEFI-Chainload (`bootmgfw.efi`) | ✅ |
| macOS | nur EFI-Weiterreichung (z. B. an OpenCore) | ⚠ best-effort |

## 3. Modulformat — `.rpp` = Ross Program Package

Komprimiertes, signiertes Container-Paket (`.rpp`, zstd) mit `manifest.toml` + Dateien
+ **ed25519-Signatur** + **BLAKE3-Hash**. Läuft als Userspace-Server, spricht nur über Ports.
(**`.rpp` ist das Install-Paket, nicht die ausführbare Datei — die ist `.rex`, §17.**)

```toml
[id]
name = "ki.lokal"
version = "1.0.0"
abi = "ross/1"              # Kompatibilität wird VOR Aktivierung geprüft
min_version = 3             # Anti-Rollback-Zähler (§15)

[iface]
provides = ["ai.inference"]
requires = ["gpu.compute"]  # weglassen => CPU-Only-Betrieb

[role]
class  = "optional"         # core | system | standard | optional (§5)
scope  = "user"             # "system" (nur Admin) | "user" (im Nutzerordner) (§5)
identity = "self"           # "self" (Pro-App) | "system:<name>" (§6)

[grant]                    # vom Nutzer sichtbar freizugeben
capabilities = ["ram.large", "modeldir"]
```

Lebenszyklus: installieren → freigeben → aktivieren (ohne Reboot) → nutzen → update/
rollback → deinstallieren (nur wenn nicht `protected`, §5).

## 4. Modultypen (Beispiele, nicht Ross' Nachbau-Last)

- **Gaming** — Vulkan + Optimierungen (Low-Latency, CPU-Pinning, Drosselung) + Launcher in Rust.
- **Gast-Vollbild** — Ross als schlanker Typ-1-Hypervisor; echtes Windows/Linux als
  Gast-VM mit GPU-Passthrough, bildschirmfüllend. Hotkey → zurück. (**V1-Spielweg**, §13).
- **KI** — Modellverwaltung wie Softwareverwaltung (signierte Kataloge, GGUF),
  Backend lokal (llama.cpp) oder Cloud (strata).
- **Cloud** — meldet **Nextcloud** (lokal), Google Drive, OneDrive, iCloud … über WebDAV/API;
  erscheint im **Explorer als eigenes Laufwerk**. (§16)

## 5. Schutzklassen, Install-Scope & Deinstall-Sicherheit

- **`core`** — Kernel + Modul-Mechanismus. Nie deinstallierbar, nur per System-Update.
- **`system` (protected)** — `display.compositor`, `session`/Shell, `fs`, `audio`,
  `network`, **`rescue`**. Deinstall **abgelehnt**; Austausch nur **atomar** (nie null).
  Läuft unter versteckten **System-Accounts** (§6).
- **`standard`** — vorinstalliert, deinstallierbar (z. B. Browser).
- **`optional`** — nachinstalliert (Gaming, KI, Gast, Cloud).
- **`system`-class Module** laufen immer als geschützte System-Accounts, unabhängig vom Scope.

**Install-Scope (pro Nutzer vs. systemweit):**
- **Admin** installiert `scope = system` **systemweit** (alle Nutzer, `system`-Account).
- **Benutzer** installiert `scope = user` in **seinem Nutzerordner** (z. B. Discord,
  TeamSpeak, Spiele) **ohne Admin** — läuft als Pro-App-Account dieser Session.
- **Keine Windows-Registry** → Einstellungen liegen als Dateien im Nutzerordner;
  „Registry-Zumüllen" ist strukturell unmöglich.
- **Nutzer löschen →** seine Apps + Einstellungen + Dokumente sind weg; **Hauptsystem
  bleibt sauber**, und der Boot lädt nur `system`/`standard`-Module → **schneller Boot**.

**Deinstall-Regel:** fiele eine `system`-Komponente/Session weg → **harte Sperre**; nur
`standard`/`user`-App → erlaubt. **Nie bricken:** Update = Transaktion mit **Rettungsstand**
(= A/B-Slot, §8); Notfall → **Rescue-System** (§9).

**Nutzer-Apps teilen („ein Spiel, viele Spieler, ein Datengrab"):**
- Der Besitzer einer `scope=user`-App kann sie **gezielt** einzelnen (oder allen)
  lokalen Nutzern freigeben — wie Family-Sharing, nur auf OS-Ebene.
- **Binaries bleiben ein Mal vorhanden** (im Ordner des Besitzers, read-only für
  Freigeberechtigter via ACL **pro App-Ordner** — niemals fürs ganze Home).
  Wer die App nutzt, **kopiert nichts**; gespart wird der große Teil (Spiele!).
- **Spielstand & Einstellungen bleiben strikt pro Nutzer:** Die App erhält
  Schreibzugriff nur auf den Profil-Ordner des **jeweils laufenden** Nutzers —
  derselbe Spiel-Code, getrennte Speicherstände, keine Mischung.
- **Identität & Rechte bleiben beim Laufenden:** Freigabe verleiht keine Rechte
  des Besitzers. Wer die App startet, tut das als **eigene** Identität (§6) mit
  **eigenem** Erststart-Consent (§17) und **eigener** Quota (RAM/CPU) — der
  Besitzer stellt nur die Dateien.
- **Vertrauen ändert sich nicht:** Signatur + Hash (§15/§17) bleiben maßgeblich —
  Anker ist der **Herausgeber** (Entwickler-Signatur), nicht der Teilende. Ein
  geteiltes Spiel kann vom Besitzer weder nachträglich manipuliert noch umsigniert
  werden, ohne dass die Prüfung es verwirft.
- **Besitzer-Ausstieg:** löscht sich A oder deinstalliert die App, werden
  Nutzende **vorab gewarnt** und dürfen sich eine **eigene Kopie** anlegen
  (oder ein Admin hebt sie auf `system`-Scope um); deren Spielstände bleiben
  in jedem Fall erhalten.

## 6. Identitäten — System-Accounts & Nutzer (Privilegientrennung)

Wie Windows (`SYSTEM`) und Linux (eigene UID je Dienst).

**A) Versteckte System-/Dienste-Accounts** — kein Login, kein nutzbares Passwort,
unsichtbar in der Liste: jeder `core`/`system`-Daemon unter eigenem Einzel-Account
(`ross-audio`, `ross-net`, `ross-fs`, `ross-compositor` …). Der Nutzer (auch „Admin" per
Durchklicken) hat **keinen Zugriff** auf deren Bereich/Speicher.

**B) Nutzer-Accounts (Menschen)** — angelegt bei der **Ersteinrichtung** (§10):
- **Administrator** — systemweit Module/Treiber/Profile, legt Nutzer an, hebt Rechte auf.
- **Benutzer** — nur Eigenes + `scope=user`-Installationen im eigenen Ordner;
  **systemweite** Aktionen lösen **Admin-Freigabe** aus.
- `scope=user`-Apps laufen als **Pro-App-Account** in der Session (Android-artig).

## 7. Speicherschonung / SSD-NVMe-Pflege (von Anfang an)

- **zRAM zuerst** (komprimierter RAM-Swap) → spart SSD-Schreibzugriffe.
- **zRAM allein reicht nicht** bei AAA + KI + Gast → Overflow in die
  **dedizierte Swap-/Scratch-Partition**.
- **Swap-Partition = der eine „indirekte Mülleimer":** nimmt Swap-Seiten bei vollem zRAM
  und **LRU-verdrängte Temp-Dateien**. **Verschlüsselt** + **bei jedem Boot geleert**.
- **Read-only-Systembild** (§8), **Btrfs CoW + Write-Batching**, **TRIM** aktiv.
- Persistente Ausnahmen für `fsync`-bedürftige Fälle (Download-Resume, DB-Temp).

## 8. Systembild & Updates (Appliance-like, A/B, signiert)

Modell wie PlayStation/Xbox/SteamOS/ChromeOS: **immutable read-only root**; im Alltag
wird nie live überschrieben.

- **A/B (Dual-Slot):** Slot A (läuft), B (bereit). Update füllt den **inaktiven** Slot →
  verifiziert → Bootloader (§2) startet beim Neustart den neuen. Kaputtes Update →
  **automatischer Rückfall auf den guten Slot = eingebauter Rettungsstand**.
- **Aktion = Neustart:** Update **im Hintergrund geladen**, erst beim **nächsten Neustart**
  installiert → keine Störung im Betrieb. Download **manuell oder automatisch** (Schalter).
- **Vertrauen = Signatur + Hash + Anti-Rollback (§15):** ed25519 + BLAKE3 + `min_version`.
  **Hash allein schützt nicht** — die Signatur ist der Anker.
- **Dateisystem = Btrfs (GPL-2.0):** konfliktfrei mit GPL-Ross, weniger Portierarbeit;
  bringt CoW + **Snapshots** (Rettungsstand) + Prüfsummen + Subvolumes + Kompression + TRIM.

## 9. Rescue-System (Recovery-Werkzeug, geschützter Boot-Eintrag)

Kleiner, autarker Ross-Mini-Build als **signiertes Read-only-Image** (`rossrecovery.img`)
— Ross nutzt das eigene Format (kein VHD). Rettungsstand = *Zustand* (A/B-Slot/Snapshot);
Rescue = *Werkzeug*. Kann: Hauptsystem einhängen (ro-Default), **Slot/Boot-Satz-Rollback**,
**defektes Modul/Treiber deaktivieren**, **Systemdiagnose** aus Lifecycle-Logs, **Pakete
nachladen** (signiert) übers Netz, Dateisystem prüfen. **Sicherheit:** Rescue = physikalischer
Zugriff → Hauptsystem **verschlüsselt (FDE)**; Rescue öffnet nur mit Nutzer-Key (Enterprise: FDE an).

**Rescue-Mini-Build (M3-8, Implementierung).** Das Werkzeug liegt als reine
`no_std`-Logik in `rossrecovery` (Bestand, Inventur ro, Rollback, Sperrliste,
Paketprüfung), der autarke Mini-Build `ross-rescue.efi` dockt es an der
Firmware-BlockIO und bootet als zweites EFI; die Modulsperrliste wohnt auf
`state.first_lba + 2` in derselben Satz-Mechanik wie Boot-Zustand und
Kontentop. Bewiesen am echten Medium: Bestand einer hängenden Lage,
Sperrliste, Rollback B→A mit Rücklesung — die Anti-Rollback-Böden bleiben
unverändert; ein Rescue, der den Boden senkte, wäre ein Einbrecher mit
Werkzeug. Das Netz-Nachladen (M3-9) und das Konsumieren der Sperrliste durch
den Boot folgen; Details: [`docs/19-rescue.md`](docs/19-rescue.md).

## 10. Ersteinrichtung, Login, Targets & „normales OS"

**Ersteinrichtung (geleitet):** Disk/Partition (+ FDE optional/an) → **mind. 1 Admin**
(Name+Passwort+Rolle) → weitere Nutzer/Rollen → Zeitzone/Land → **Ziel wählbar:
Desktop (Standard) oder Server/Headless (§18)**. Kein Pflicht-Online-Zwang. Danach
**Login** (grafisch oder Konsole, je Target).

**Desktop ab erstem Boot:** Shell + Explorer + Browser-Grundlage + Einstellungen (OS +
Komponenten) + Modul-/Programmverwaltung + Paketmanager + Audio/Netz/Display. Rechtsklick
„Deinstallieren": `standard`/`optional` sofort (systemweit nur mit Admin-Freigabe);
`system`/`core` abgelehnt mit lesbarem Grund.

## 11. Multihead · Multithreading · Sparsamkeit

- **Multihead:** N Ausgänge unabhängig (je Auflösung/HiDPI/Hz, Hotplug → Fenster
  wandern), Modi Erweitern (Standard)/Duplizieren/„Screen pro Gast"; GPU-beschleunigt.
- **Multithreading (Kernel):** SMP + Preemption; Policy „Game-Thread gepinnt, Rest im
  Hintergrund" → sparsam im Idle, fokussiert unter Last.
- **Sparsam:** kleiner Kernel; **Module kosten nichts, wenn nicht aktiv**; native Rust-Apps
  + **ein gemeinsames GUI-Toolkit (Ross-eigen, §12 revidiert 2026-12-26)**; getrennte Adressräume.

## 12. GUI-Toolkit & Browser — FESTGELEGT

- **GUI — revidiert 2026-12-26: Eigenbau statt egui.** egui war die Start-Empfehlung
  (MIT/Apache, `wgpu`, GPL-verträglich); gebaut und jetzt festgelegt ist der
  **Ross-eigene Weg**: RossFont + `rossdisplay::stapel` + `rossgui`-Widgets füllen
  den a11y-Baum — **kein Fremd-Crate, kein std-Zwang**, Lizenzreinheit und
  Determinismus vor Bequemlichkeit. egui bleibt Option für Nutzer-Apps, die selbst
  std wählen, nie als Kern-Pforte. Arbeitspakete → [`docs/38`](38-m20-desktop-sitzung.md).
- **Browser:** **(c) Mini-Browser** als Basis (Einstellungen/Hilfe/leichte Seiten) **+
  (b) Gast-Web** (echtes Chrome/Firefox im Gast-Vollbild) fürs echte Surfen. (a) WebKit-Port
  später, wenn überhaupt.

## 13. Roadmap-Meilensteine (mit V1/V2-Gaming)

- **M0 — Bootloader + Kernel-min**: Bootloader (UEFI+CSM, A/B-Slot, §2/§8) mit OS-Erkennung
  + Chainload Linux/Windows + Rescue-Eintrag; **UEFI-Kernel** bootet, Interrupts, Task, Framebuffer.
  → ab hier als **Headless/Console-Target** lauffähig (§18); Desktop erst ab M3.
- **M1 — Modul-Mechanismus + Identitäten**: Manifest/.rpp, Signatur, Lifecycle, IPC/Ports,
  Quarantäne, Rollback, Schutzklassen + §5-Scope + §6-Accounts; **A/B-Slots + Rettungsstand**.
- **M2 — Basis-Ports + Speicherschonung**: **Btrfs** + read-only-root + zRAM +
  **Scratch-Partition** + `audio` (**Mischer mit Latenzpfad** — Fundament von Medien-
  und Spielsound) + `network`; **signierte A/B-Updates** (§8); GUI-Toolkit (Ross-eigen,
  mit **a11y-Baum + übersetzbaren Texten** ab Tag 1, §21).
- **M3 — Shell + Apps + Ersteinrichtung + Rescue**: Desktop, Startmenü, Explorer,
  Einstellungen, Modulverwaltung, Paketmanager; **Installer (Nutzer/Rollen)** + Login;
  **Rescue-Mini-Build**; **Medien-Abnahme**: Musikspieler (Dateien + Streams) und Video
  (GOP + synchrones `audio`) sind benutzbar → Rechner läuft als Medien-PC.
  ← Enterprise-tauglicher Stand
- **M4 — KI-Modul (CPU-Only)**: `ai.inference` mit llama.cpp, Modell-Store + Auswahl.
  Ab hier möglich: **Screenreader/Sprachsteuerung** (§21) auf lokaler KI-Basis.
- **M5 — `gpu.compute` + Multihead**: Vulkan; hebt KI-Offload UND (späteres) native Gaming.
- **M6 — Gast-Vollbild** (V1-Spielweg): Hypervisor + GPU-Passthrough; Windows-/Linux-Gast;
  **Cloud-Modul** (Explorer-Mounts); Gast-Audio über virtio-sound auf das `audio`-Port —
  **YouTube & Co. laufen im Browser-Gast** (kein eigener Browsermotor).
- **M7 — Gaming-Modul + Launcher**: Optimierungen + Rust-Launcher auf M5/M6;
  **Spiele mit Ton sind hartes Abnahnekriterium** (`audio`-Andockung, §22).
- **M8 — Betriebssicherheit unter Virtualisierung** *(abgeschlossen ✅, QEMU)*:
  RosS wiederholbar stabil **als Gast** (QEMU-Matrix, saubere Degradation,
  Regressionssuite) **und** eingebauter Hypervisor `rosshyp` robust (wiederholter
  Gastbetrieb ohne Zustands-Leck, Gast-Absturz isoliert, KVM-nested sauber).
  Alles in QEMU abnehmbar → [`docs/26`](26-m8-virtualisierung-stabil.md).
- **M12 — Datei- und Paket-Zweck** ✅ *(abgeschlossen, Software, QEMU/Host)*:
  `.rpp`/`.rex` deklarieren je Datei einen **Zweck** (`enum Dateizweck`) und einen
  **Starteinstieg** im signierten Manifest (ABI `ross/2`), **fail-closed** geprüft
  und als **Datei-Katalog** bereitgestellt — bewiesen nimmt ein aufnehmendes
  Programm (Sinnbild: die RustEngine) seinen Dateibaum **nach Zweck** über die
  echte Prüfkette auf und verweigert Nicht-Einstieg-Dateien, statt Pfade zu
  raten (§17). Rein in QEMU/Host abgenommen, öffnet keine Hardware-Baustelle;
  Engine-Anbindung als dokumentierter Downstream-Handoff.
  Spezifikation → [`docs/29`](29-datei-paket-konzept.md); Arbeitspakete + Tor →
  [`docs/30`](30-m12-datei-paket-zweck.md).
- **M13 — Echte Krypto-Wurzel (S-1)** ✅ *(abgeschlossen, Software, QEMU/Host)*:
  ersetzt im ganzen Repo den dokumentierten FNV-1a-Platzhalter durch
  **handimplementierte** Krypto in `rosslib` (`no_std`, `forbid(unsafe_code)`,
  **keine Fremd-Crates**): **SHA-256/512** (FIPS 180-4) + **Ed25519** (RFC 8032),
  gold-getestet gegen Standard-Vektoren. Dockt an die **bestehenden** Traits
  (`Digester`/`Signer`/`SignatureVerifier`) an — keine Grenze verschiebt sich;
  das Toy-Backend bleibt als Test austauschbar grün. Macht die Vertrauenskette
  (V1-Signaturpflicht, A/B-Update, M12-Zweck-Unterschrift) erstmals **real**.
  Abgenommen in QEMU/Host: zwei Läufe `M0 ERFOLG` mit A/B-Depot und Paketkette
  über echte Ed25519-Signatur gegen den Verleger-Anker, Manipulation fail-closed,
  kein Panic; `rosslib`-Gold gegen FIPS 180-4/RFC 8032, Workspace-Tests grün.
  Arbeitspakete + Tor → [`docs/31`](31-m13-krypto-wurzel.md); Sicherheitspunkt
  S-1 → [`docs/23`](23-sicherheits-modell.md).
- **M14 — Ereignisjournal & Beweiskette (S-3 + S-8)** ✅ *(abgeschlossen, QEMU/Host,
  direkt nach M13)*: ein **anhängendes, mit echter Krypto (SHA-256, M13)
  verkettetes Journal** auf der bestehenden State-Partition (`rossblk::zustand`);
  erste Einspeiser sind V1-Absagen und V7-EPT-Verletzungen; **Behörden-Übergabe
  nur auf Nutzerbefehl** (kein Auto-Upload). Macht „jeder Fehlweg bleibt spürbar"
  (Grundregel 5) erstmals zum manipulationssicheren Beweis. Zwei-Boot-QEMU-Beweis
  (Persistenz) und Akten-Export-Wehr- + Beweislauf grün (`docs/32`).
  → [`docs/32`](32-m14-ereignisjournal.md).
- **M21 — Anker-Tafel & Prüfer-Nachweis (S-10)** *(aktuelle Software-Baustelle —
  **vor** M15 vorgezogen, weil M15s Allowliste **diese** Tafel ist)*: löst den
  einzelnen Verlegerschlüssel durch eine **zweckgebundene Anker-Tafel**
  (update · modul · akte · pruefung · tafel), Änderungen nur mit **Quorum N von
  M**, Widerruf über die Sperrliste; Pakete tragen **Prüfer-Unterschriften als
  Urkunden** (Autor zählt nicht als eigener Prüfer) — „keine Übernahme ohne
  Gegenprüfung" wird maschinell prüfbar und zuschreibbar. Kein Netzwerk-Pfad
  (S-5). Stand der Arbeit: **M21-1** Host-Kern `rossanker` (Tafel-Parser,
  Tausch- und Urkunden-Prüfung) ✅; **M21-2-A** eingebrannte `STARTTAFEL` als
  Kernel-Vertrauensroot ✅ (Verlagsanker unverändert als `update`-Eintrag);
  **M21-2-B Wechsel-Pforte** ✅ — die aktive Tafel liegt persistiert auf der
  State-Partition (`ROSSAFV1`, dazu ihr Anti-Rollback-Boden `ROSSAFB1`), ein
  Kandidat auf dem Wechselmedium wird **gegen die alte Tafel** geprüft und der
  Wechsel geschieht **nur auf echten Tastendruck** (S-5: Schweigen ist kein
  Befehl); jede Vertrauensänderung steht im Journal (S-3). Bewiesen im
  QEMU-Vierfachstart (`scripts/tafel-qemu.sh`: Wehr ohne Taste — Wechselmedium
  bytegleich · Befehl `T` — seq 2, Boden gemerkt, dasselbe Fremd-Paket-Byte gilt
  · Stand überlebt den Boot, Wiederholung abgelehnt · Rückbau — niemand
  beglaubigt, Rescue). **M21-2-C Urkunden-Zählung** ✅ — zweite Stufe hinter
  der Signaturentscheidung: fremd-verlegte Pakete (Anker-Zweck `modul`)
  brauchen ein **Urkunden-Bündel** (`ROSSPRU1`, Seitenstück in `/Pakete`,
  bindet an den Paket-Digest) mit mindestens einem unabhängigen Tafel-Prüfer
  (`pruefung`); fehlt die Zählung, nimmt die Pforte ihr Angebot zurück und
  der Grund steht benannt im Journal (S-3) — bewiesen im QEMU-Vierfachstart
  `scripts/urkunden-qemu.sh`. **M21-2-D `akte`-Anker aus der Tafel** ✅ — die
  Geltung des Akten-Signierers wohnt nicht mehr im Quelltext, sondern bei der
  **aktuellen** Tafel: die Starttafel führt den Geräte-Key (aus dem Anlage-
  Saamen) als dritten Eintrag `akte`; der Kernel gate-t **jeden** Export gegen
  die aktive Tafel (fail-closed — keine Geltung, kein Export), die Verweigerung
  steht im Journal (S-3), und `pruefakte --tafel` lässt hostseitig nur gelten,
  was die Tafel (roh, Stand oder Kandidat) beglaubigt — bewiesen im
  QEMU-Dreifachstart
  `scripts/akte-qemu.sh`: Wechsel auf eine Tafel **ohne** `akte`-Eintrag
  entzieht dem `E`-Befehl die Geltung, der Export bleibt aus.
  Offen: Zeitquellen-Frage (Urkunden-Fristen
  ohne echte Uhr, `docs/39` offene Punkte).
  → [`docs/39`](39-m21-anker-tafel-und-pruefer-nachweis.md).
- **M15 — Ausführungspforte (V3)** *(Baustelle offen, seit M21-2-D)*: verkettet Signatur →
  Verleger-Allowliste (= M21-Anker-Tafel, `docs/39`) → Zweck zu **einer** Pforte im Produktionspfad; nichts
  Unbeglaubigtes startet, jeder Fund geht ins Journal. **M15-1 Pforten-Kern** ✅ —
  `rosspaket::pforte::erlaube` entscheidet in fester Reihenfolge (Signatur →
  Tafel **pflichtgebunden** → Zweck), 19 benannte Absagegründe mit festem
  Journal-Text; die Pforte verschärft die Aufnahme **asymmetrisch** (§17,
  Unterordnung): ein `modul`-Anker schreibt nie das Depot, der stärkere
  `update`-Anker darf Module ausliefern (sichtbar in `Freigabe::buerge`).
  **M15-2 Production-Anbindung** ✅ — beide Startpunkte des Kernels laufen
  durch die Pforte gegen die *aktive* Tafel: Vorrat (`vorrat_durch_pforte`)
  und A/B-Slot (`depot_anlegen`, Pflicht `update`); Vertrauens-Absagen stehen
  als „Start aus fremder Quelle” im Journal (`Art::FremdeQuelle`,
  Journal-Rohcheck in `tafel-qemu.sh`). → [`docs/33`](33-m15-ausfuehrungspforte.md).
- **M16 — Ransomware-Abwehr: Änderungswächter + Köderfeld (S-2 + S-6; V4/V8)**
  *(M16-0 bis M16-3 ✅ 2026-12-28/29)*: Änderungsraten-Wächter in
  Ross' **eigener** Dateiablage (`rossmappe`, M16-0 — `rossbtrfs` bleibt der
  reine Leseweg) mit umkehrbarer Auto-Sperre auf der Modulsperrliste (Rescue
  bleibt offen); Beweis ist ein Ross-Skript mit 1000 Schreibvorgängen (Host)
  und der QEMU-Sturm (`scripts/sturm-qemu.sh`: die Sperre wirkt über den
  Neustart, die Beute bleibt lesbar). Das Köderfeld (M16-2) legt Lockvögel mit
  Satz-Kennzeichnung in die Mappe und bremst maschinelle Lesegänge stufig
  (50→200 ms, **nie eine Sperre**); der QEMU-Beweis `scripts/koeder-qemu.sh`
  zeigt Treffer ⇒ Journaleintrag (`Art::KoederTreffer`) und die Gegenprobe:
  kein legitimer Nutzerpfad wird gehemmt. Der Muster-Report (M16-3) fügt die
  Funde ab Schwelle `GRUPPEN_MIN = 2` zu genau **einem** `Musterbericht` und
  einer **Anomalie-Karte** zusammen (kein Eigenfeuer, Schwelle auf der Karte);
  QEMU-Beweis `scripts/muster-qemu.sh`: eine Karte, eigene Einträge, Rechner
  bedienbar, keine Sperre. → [`docs/34`](34-m16-ransomware-abwehr.md).
- **M17 — Geräte-Grundlage: PCI-/ACPI-Enumeration + Treiber-Bindung (M10-1/2)**
  *(M17-0/1/2 ✅ — M17-0/1 2026-12-29: Fundament-Crate `rossinventar` (kein `unsafe`)
  plus Kernel-Naht: ACPI-Schau über die UEFI-Config-Tafeln (XSDT **und**
  RSDT-Pfad, prüfsummengeprüft, 0 Absagen), PciIo-Walk ohne Verwurf, Klassen-Bindung
  als Tafel; QEMU-Beweis `scripts/gervat-qemu.sh`: 11 Geräte, 9 gebunden, VGA (03/00)
  bewusst ungebunden. M17-2 2026-12-30: Bindung und **Fähigkeit** getrennt
  (`faehigkeits_tafel`/`kann_treiben`), alle neun `ist_*`-Filterstellen fragen jetzt
  die abgelegte Bootsentscheidung (`schleusse`/`Durchlass`, fail-closed ohne Inventar),
  die `KLASSE_*`-Konstanten sind weg; QEMU-Tauschbeweis `scripts/tausch-qemu.sh`:
  e1000 und virtio-net binden in vertauschten Slots identisch als `netz`, gefahren
  wird nur der e1000, für virtio-net steht die Absage benannt im Log, die
  Zuordnung ist über beide Läufe identisch; Crate 46 Prüfungen, Workspace 809 Tests)*:
  prüfsummengeprüfte ACPI-/PCI-Enumeration, Bindung nach Vendor/Device/Class,
  Gerätetausch-Beweis; alles in **QEMU (q35)** abnehmbar. → [`docs/35`](35-m17-geraete-enumeration.md).
- **M18 — Echte Block-/Eingabegeräte: AHCI + USB-HID (M10-3/4)** ✅ *(beide
  Teile genommen 2027-01-01; Vorgeschichte richtiggestellt: ein als
  „M18 fertig" verbuchter Abschnitt im Gesprächskontext stellte sich als
  fehlerhaft heraus — Provider-Log, Git-Historie, GitHub und System-Protokolle
  zeigen einhellig, dass dieser Durchgang nie stattgefunden hat; kein
  Datenverlust, Baustand war und ist M17-2 `11ee62b`)*:
  **M18-2** ist genommen — USB-Tastatur über Ross' eigenen xHCI-Treiber
  (`rossusb`, HID-Boot-Protokoll, gepollt), bewiesen in
  `scripts/usbhid-qemu.sh` („BESTANDEN — 6 sichtbare und 14 maskierte
  Anschlaege"), mit Firmware-Abmeldung vor der Übernahme und kausalem
  Tipp-Nachweis (kein Anschlag gilt als getippt, ohne dass der Gast ihn
  meldet). **M18-1** ist genommen — pollender `ich9-ahci`-Zugriff (Crate
  `rossahci`), bewiesen in `scripts/ahci-qemu.sh` durch **Hash-Identität**:
  dieselbe Datei über Ross' AHCI und über den UEFI-BlockIO-Pfad gelesen,
  derselbe SHA-256; leerer und fremder Port scheitern fail-closed mit
  benanntem Fehler, die Fundplatte wird über die GPT-Platten-GUID
  wiedererkannt. Beides QEMU-abnehmbar.
  → [`docs/36`](36-m18-echte-block-eingabe.md).
- **M19 — Anzeige-Laufzeit + IOMMU + echter Klang (M10-5/6 + M11-1)** *(geplant, nach M18)*:
  Anzeige per PCI-BAR zur Laufzeit, DMA-Isolation-Nachweis via `intel-iommu`,
  echtes `intel-hda`-Backend am selben `rossaudio`-Mixer; danach bleibt nur echtes
  Blech (Vulkan-Vollbild, Blank-Metal, AMD-V/M9) geparkt. → [`docs/37`](37-m19-anzeige-iommu-klang.md).
- **M22 — Glasfaser: 82599ES (ixgbe) per VFIO-Durchreichung** *(geöffnet
  2026-12-30, Auftrag des Autors; erste Stufe braucht kein Blech)*: zweiter
  Netztreiber-Kern (`rossnet::neun_zehn`, datenblatt-verifizierte Zahlen am Mock),
  Bindung `netz` nach `0x8086:0x10FB`, Silizium-Abnahme per VFIO-Durchreichung
  der 82599ES (Port-an-Port-Beweis über Linkpartner); QEMU kennt keinen 82599 —
  Beweisregel steht in docs/41. Erster Blech-Korpus (`wz`) eingetroffen und
  gesichert. → [`docs/41`](41-m22-glasfaser-82599.md).
- **M20 — Desktop-Sitzung** *(Fernziel der Folge; in QEMU unabhängig von M14–M19)*:
  macht aus Ross' heutiger Desktop-*Vorführung* (ein Rahmen, ein Tastendruck, ein
  Pixel-Beweis) eine **durchgehende, bedienbare Sitzung** — Ereignis-Loop, Maus-/
  Zeigerpfad, überlappende lebende Fenster, abreißbare App-Prozesse im eigenen
  Adressraum und ein echtes Toolkit am bestehenden a11y-Baum (§21: vier Bedienwege).
  Baut **nur** auf Bestehendem auf (`rossdisplay`/`rosscompositor` M3/M5,
  `rossgui`-Baum, Anmeldung, fünf Eigenapps); **keine** neue Vertrauensgrenze —
  App-Start läuft über die M15-Pforte, Funde/Crashs ins M14-Journal, Maus über
  M18, Anzeige-Laufzeit über M19. Beide Vor-Entscheidungen **gelegt** (2026-12-26):
  **Eigenbau** (RossFont-Widgets, kein egui, kein Fremd-Crate) und **App als
  Prozess im eigenen Adressraum**. → [`docs/38`](38-m20-desktop-sitzung.md).
- **M9 (geparkt) — AMD-V/SVM-Backend für `rosshyp`**: `rosshyp` ist Intel-VMX-only;
  der AMD-Pfad (VMCB statt VMCS) ist ein eigener großer Meilenstein nach M8.
- **V2 — natives Gaming in Ross** *(geparkt: Trigger = belastbare AMD-GCN+-Karte
  + tragbare GPU-Preise)*: eigene Spiel-Laufzeit (Vulkan + Kompatibilitäts-/Launcher-
  Layer), damit Spiele ohne Gast direkt in Ross laufen. **Dazu: Ton auf echter
  Onboard-Soundkarte** (Codec-Enumeration + PCI-Backend + Format-Handschlag,
  [`docs/24`](24-m7-gaming-modul.md)) — über den selben `rossaudio`-Mixer wie M7,
  damit Gast- und Nativ-Ton eine gemeinsame Grenzlinie haben (§22).
  **Ausgearbeitet als Spur B / echte Hardware (M10 + M11) in
  [`docs/25`](25-v2-echte-hardware.md)** — PCI-/ACPI-Geräte-Modell, echte
  Treiber (AHCI/USB-HID/Anzeige/AC-HDA), Vulkan am echten Gerät. QEMU stellt
  genau diese echten PCI-Geräte bereit, also sind M10 und M11-1 im QEMU
  gültig abnehmbar; nur Vulkan-Vollbild und Blank-Metal-Boot brauchen den
  echten AMD-Rechner.
- **Ferne Ziele — Andock-Schicht & Tausch-Modus** *(Visionsschrift 2026-12-29, nicht
  eingeplant; Voraussetzung sind M18/M19, SMP und ein **eingefrorenes Dienst-AB**)*:
  Die **Andock-Schicht** lässt fremde Software *in* Ross laufen, indem sie die
  dokumentierte Linux-Syscall-Fläche in Ross-Dienste übersetzt und den Rest namentlich
  absagt (Linuxulator-Weg; wine läuft *auf* dieser Schicht → Windows-Software ohne
  eigenes Win32). Der **Tausch-Modus** lässt ganze Betriebssysteme *neben* Ross in
  Hardware-Partitionen laufen — eigene Kerne je CCD/CCX (vermessen, nicht geraten),
  Geräte direkt per IOMMU, Übergabe über `ross.api` und mitgebrachte Inbox-Treiber;
  Erst-Szenario ist ein **selbst gebauter schlanker Windows-Arbeitsplatz** aus der
  ISO des Nutzers (Bau-Rezept, keine fremden ISO-Bytes). Vorboten: **Blech-Korpus**
  (Sammler-Skript auf Linux-Live-Stick; echte Firmware-Bytes füttern die
  `rossinventar`-Host-Tests — Realitäts-Prüfung statt QEMU-Erfindungen) und
  **Ross-Diagnose-Stick** (M17-Inventar auf echtem Blech, Report zurück auf den
  Stick). → [`docs/40`](40-ferne-ziele-andock-tausch.md).

**Meilenstein-Gate (Regel):** Nach jedem erreichten Meilenstein wird vor dem Start des
nächsten ein ausführlicher **Sicherheits- und Bug-Check** durchgeführt: Code-Audit des
Meilenstein-Zuwachses (unsichere Pfade, Ganzzahl-/Index-Überläufe, Fehlerpfade,
Ressourcen), Abhängigkeitsprüfung und Skript-Audit. Funde werden behoben; das
Protokoll liegt außerhalb des öffentlichen Repos, die Fixes und zusammengefassten
Lehren fließen in Spec/Docs zurück. Seit 2026-12-23 prüft das Gate zusätzlich gegen
das Sicherheitsmodell [`docs/23`](23-sicherheits-modell.md): jeder neue Pfad nennt,
welche Impfungen (V1–V7, S-Pakete) ihn decken — oder benennt die Lücke ehrlich.

## 14. Entscheidungen

**Festgelegt:** Bootloader UEFI+CSM · Kernel UEFI-only + **nur 64-Bit (x64+): kein
32-Bit-Kernel/-ABI, 32-Bit nur im Gast; Ziel jetzt x86_64, später aarch64 (auch 64-Bit)** ·
macOS nur weitergereicht ·
Multihead „einfachster Weg" · Ressourcen sparend · Schutzklassen + System-Accounts ·
Rollen Admin/Benutzer · **Install-Scope user vs. system** · **Ross = GPL Open-Source** ·
Ersteinrichtung mit Nutzeranlage · **Rescue = eigenes signiertes Ross-Image** · **FDE an
(Enterprise)** · **zRAM-first + verschlüsselte Swap-/Scratch-Partition** · **read-only-Systembild
(A/B)** · **`.rpp`-Modulpakete** · **Secure Boot + ed25519 + BLAKE3 + Anti-Rollback + offline Key
(§15)** · **GUI = Eigenbau (RossFont/Widgets; revidiert 2026-12-26, → docs/38)** · **Browser = Mini + Gast-Web** · **Dateisystem Btrfs** ·
**Executables mit Endung `.rex`, Endung ≠ Vertrauensanker (§17)** · **Cloud-Module (§16)** ·
**Gaming V1=Gast / V2=nativ** · **Zielhardware AMD jetzt, Intel später; Konsole nur für
vom Besitzer selbst entsperrte Geräte (Hobby, kein Lock-Bypass durch Ross)** ·
**Session-Targets Desktop/Headless getrennt + CLI-Parität (§18)** ·
Barrierefreiheit + Sprachneutralität von Anfang an (§21): a11y-Baum und
Übersetzungs-Schlüssel sind Pflicht im Toolkit, Sprachsteuerung als Modul ab M4;
**vier gleichwertige Bedienwege: Tastatur+Maus / Sprache / Screenreader / Controller** ·
**Andocken per Ports-API: Programme/Spiele nutzen `ai.inference` konfigurationsfrei
(OpenAI-kompatibler Endpunkt + Broker-Socket), RustEngine dockt als `re-agent`-Provider an (§22)** ·
**Ökosystem-Regel: Andocken an Einzel-Funktionen ist das Prinzip; Rechte vergibt nur der
Broker pro Capability — Andocken ≠ Hochprivilegierung; KI-Standard = `system` (§22.1/§22.2)** ·
**Nutzer-Apps teilbar: Binaries einmal, ACL read-only pro App-Ordner; Spielstand/Identität/
Quota immer beim laufenden Nutzer; Vertrauen bleibt bei der Herausgeber-Signatur (§5)**.

**Keine offenen Architektur-Entscheidungen mehr** — Rest = Detail/Feinschliff. Offene
*Umsetzungs*-Punkte für M0: konkretes Crate-Set (siehe Toolchain-Plan im Gespräch).

## 15. Vertrauenskette (Chain of Trust) — „sicherste Methode"

1. **UEFI Secure Boot**: Firmware prüft per Signatur, dass der Ross-Bootloader echt ist
   (Schlüssel im Firmware-`db`).
2. **Bootloader → Kernel**: Bootloader prüft Kernel per **ed25519** gegen Public Key.
3. **Kernel → Module/Updates**: jedes `.rpp`/Update braucht **ed25519-Signatur** +
   **BLAKE3-Integrität**. Gefälscht ⇒ verworfen (Hash allein reicht nicht).
4. **Anti-Rollback**: `min_version`-Zähler blockt Downgrade auf alte, verwundbare Builds.
5. **Offline-Schlüssel**: privater Signaturschlüssel offline (HSM/Kalt); Geräte kennen nur
   Public Key; Schlüssel-Rotation + Revocation-Liste.
6. **A/B + TPM (optional)**: verifiziertes Update kann nie das laufende Slot treffen; FDE-Key
   an gemessene Startkette (TPM-PCR) siegelbar, Passphrase-Fallback für Rescue.

Muster wie Android Verified Boot / ChromeOS / Fuchsia. Algorithmen **ed25519** + **BLAKE3**.

## 16. Cloud-Speicher als Explorer-Mounts

- **Cloud-Modul** meldet **Nextcloud** (lokal), Google Drive, OneDrive, iCloud … über
  WebDAV / Anbieter-API an; erscheint im **Explorer als eigenes Laufwerk**.
- Zugangsdaten **einmal** eintragen → **verschlüsselt im Nutzer-Profil**; TLS.
- Nutzbar für **Backups / Snapshots / private Dokumente**; optionale Offline-Zwischenablage
  in der Scratch-Zone (bei Boot geleert).
- **Lokales Nextcloud** = Datenhoheit (Enterprise-Profil); Cloud-Anbieter optional.

## 17. Executables & Dateitypen — `.rex` (Ross executable)

**Problem:** Unter Linux entscheidet **Permission-Bit + exec-Format**, nicht der Name, ob
etwas ausführbar ist → in der Shell nicht erkennbar. Ross macht Dateitypen sichtbar.

- **`.rex`** = Ross-native, launchbare Datei (**ELF64** + Signatur). Ross hat **keinen
  32-Bit-Loader** — `.rex` ist immer 64-Bit. Doppelklick/Aufruf startet.
  `.rpp` bleibt das **Install-Paket** (≠ ausführbar). *(Alternative `.exe` möglich — sag Bescheid.)*
- **Sicherheit zuerst — Endung ≠ Ausführungsfreigabe:** Launchbar ist nur, was
  **Signatur + Hash (§15)** besteht **und** beim **Erststart** Herausgeber + benötigte
  Capabilities zeigt. Die Endung ist reine **Anzeige/Assoziation**, nie Vertrauensanker
  (sonst `bild.pdf.rex`-Trick à la Windows).
- **Explorer** badge't launchbare Dateien mit Typ + Herausgeber → kein Raten.
- **Shell:** installierte Apps laufen per **Namen** (über App-Pfad, wie Linux-Befehle, kein
  `./`-Zwang); Dateien im aktuellen Ordner nur per **`./pfad`** → schützt vor versehentlichem
  Ausführen, bleibt aber durch `.rex` sichtbar.
- **Skripte** ebenfalls typmarkiert; Ausführung über signierte Engine/Modul.
- **`scope=user`-Apps** im Nutzerordner sind ebenfalls `.rex` → beim Nutzer-Löschen sauber weg (§5).

## 18. Session-Targets — Desktop vs. Headless (getrennte Schichten)

Begriffe trennen („Shell" ist doppeldeutig):
- **Kommando-Shell / Konsole** — Text-Login + Befehle; gibt es **immer** (auch headless).
- **Desktop-Shell** — grafische Hülle (Startknopf, Taskleiste, Fenster); nur im Desktop-Target.

Beide sind **Module** (§5) → Schichten sind sauber trennbar. Ross hat zwei **Targets**:
- **Desktop (Standard):** Boot → Login → `display.compositor` + Desktop-Shell + Apps.
- **Server/Headless:** nur Konsole + Remote-Admin über `network`; **kein** Compositor, kein
  GPU-Stack → kleinerer Fußabdruck **und** kleinere Angriffsfläche.
- **Umschaltbar** bei Ersteinrichtung/Installer/Rescue und in den Einstellungen; mehrere
  Konsolen (VT1..n) + optional ein Desktop-Slot, wie bei Linux.

**Headless verwalten:** Remote-Shell-/Admin-Dienst (SSH-artig) über `network`; jede Aktion,
die die GUI kann, hat ein **CLI-Gegenstück** (**Konfig-Parität**) — nichts ist nur grafisch
erreichbar; Updates per CLI.

**FDE-Wrinkel für Server (ehrlich):** verschlüsseltes Hauptsystem bootet nicht allein →
Schlüssel per **TPM gesiegelt** oder **Netzwerk-Unlock beim Boot** (à la Linux `dropbear`
im initramfs). Im Server-Target konfigurierbar.

**Roadmap-Fit:** M0–M2 sind ohnehin Konsole/headless; Desktop erst M3 → Headless gibt es
„umsonst", solange der Compositor fehlt.

## 19. Desktop · Icons · Verknüpfungen · Hintergrund

**Icons für `.rex` (§17):**
- **Ohne Icon:** Ross zeigt ein **generiertes Fallback-Icon** — Buchstabe des
  Programmnamens auf einer **farbigen Fläche, die aus dem Namen deterministisch
  abgeleitet** wird (gleicher Name → gleiche Farbe). Nie ein hässliches
  Standardbild, immer eindeutig wiedererkennbar.
- **Mit Icon (empfohlen):** der Entwickler legt ein Icon ins `.rpp`. Ross akzeptiert
  ein **rasterloses Format (SVG)** plus **PNG in mehreren Größen** (16/32/48/128/256)
  → sauber bei jeder DPI-Stufe und **Multihead** mit unterschiedlichem Skalierungsfaktor.
  Deklariert im Manifest:
  ```toml
  [icon]
  vector = "icon.svg"                       # bevorzugt
  raster = ["icons/16.png", "icons/48.png", "icons/256.png"]
  ```
- **Anzeigeregeln im Explorer** (§18 desktop): Vorschau → `.svg`, sonst größte passende
  Rastergröße, sonst generiertes Fallback. Der **Erststart-Dialog** zeigt dasselbe Icon +
  Herausgeber + benötigte Capabilities (§17) → Wiedererkennen vor dem Ausführen.

**Verknüpfungen ablegen — so simpel wie möglich:**
- **Aus dem Startmenü** (Rechtsklick): „Auf Desktop ablegen", „An Taskleiste anheften",
  „An Startmenü anheften".
- **Drag & Drop** aus Explorer/Startmenü auf Desktop.
- **Neuer Ordner** auf dem Desktop per Rechtsklick.
- Eine Verknüpfung ist eine kleine Datei **im Nutzerordner** (kein Systemeintrag) →
  beim **Nutzer-Löschen** verschwindet sie mit (§5). Anheftungen an Taskleiste/Startmenü
  liegen ebenfalls im Nutzerprofil, nie im System.

**Hintergrund:** Ross kann (a) **Bild** (PNG/JPG) oder (b) eine **lokale HTML-Seite** als
**Live-Wallpaper** anzeigen. Die HTML-Variante ist die „persönliche Startseite": Links auf
installierte Programme/Spiele (als Kacheln), die per Klick starten. Diese HTML liegt im
**Nutzerordner** und wird von einer **sandboxed Engine** gerendert (kein Web-Zugriff, keine
Netzwerkrechte, nur lokale Verknüpfungs-Ports → sonst wäre der Desktop ein Browser-Angriffs-
vektor). Ross bringt eine **Standard-Startseite**, die installierte Apps automatisch auflistet.

## 20. Integrierter System-Assistent („Ross weiß Bescheid")

Genau das Muster, das du unter Linux/OpenCode nutzt: du sagst der KI, was du willst, sie
**prüft das System** und **richtet es ein**. Ross baut das als **KI-Modul (§4) + Konsole/
Desktop-Service** — lokal per **llama.cpp beim Boot** oder per **Cloud-API (strata)**, Backend
umschaltbar (§4, FDE/Datenhoheit beachten: lokal → Daten bleiben im Haus).

**Der Assistent handelt nie „blind", sondern über die vorhandenen Ross-Ports:**
- **Lesen:** er kann **nur**, was seine Capabilities erlauben — z. B. `fs` im Nutzerbereich,
  Modul-/Paketverwaltung, Einstellungen.
- **Fenster-/Programm-Zugriff = Consent pro Fenster (Default deny):** Die KI sieht **nie
  einfach alle Fenster**. Der **Compositor** fungiert als **Window-Access-Broker**; die KI
  bittet um eine **befristete, widerrufbare** Erlaubnis — mit einem Klick
  **Zulassen (heute/immer) / Ablehnen**. Stufen je separat: (1) Titel/App, (2) Screenshot,
  (3) Textinhalt, (4) Steuern. **Aktive Erlaubnis = Badge am Fenster + Protokoll-Eintrag.**
  (Ist unser Capability-/Erststart-Consent §5/§6/§17, nur feiner.)
- **Handeln = Freigabe + Transaktion:** jede Systemänderung läuft als **signierte
  Ross-Transaktion** mit **Preview** und **einer Bestätigung**; sie erbt die Rechte des
  **angemeldeten Nutzers** (Benutzer → nur eigener Bereich; Admin-Freigabe nötig für
  `system`/systemweite Änderungen) und ist **rollback-fähig** (§8). Kein Assistent-Recht,
  das der Nutzer selbst nicht hätte.
- **Lokale HTML verwalten:** der Assistent editiert die Desktop-Startseite als `.html`
  im Nutzerordner (Abschnitt hinzufügen, Kacheln sortieren) — er darf sie nicht „live
  patchen", sondern schreibt über `fs`, dann rendert die sandboxed Engine neu.

**Ehrliche Grenzen:**
- Er ist **kein** Root-Backdoor: er hat keine Rechte über den Nutzer hinaus; alles, was
  er tut, ist **protokolliert** (Lifecycle-Log) und rückgängig machbar.
- **Ohne Modell = ohne Dummheit:** ist kein Modell geladen, ist der Assistent einfach
  nicht da — der Desktop funktioniert ohne ihn vollständig weiter (Modul kostet nichts, §11).
- **„Lokal = sicher" nur halb:** lokal schließt den Hauptvektor (Daten gehen raus) aus,
  aber nicht Lesen sensibler Fenster, **Handeln** auf Injection aus Fensterinhalt oder
  Ausspähen über andere Nutzer → deshalb Default deny + Bestätigung + Injection=Data.
- **Cloud = extra Warnung:** bei externem Backend zeigt derselbe Consent-Dialog zusätzlich
  **„verlässt das Gerät"**. **Offline/lokal zuerst** als Standard.

## 21. Barrierefreiheit & Sprachneutralität (von Anfang an)

**Warum jetzt entschieden:** Beides lässt sich kaum nachrüsten. Hat das Toolkit (M3)
erst hartcodierte Texte und mausabhängige Bedienung, wird Übersetzung und Screenreader-
Unterstützung im Nachhinein teuer. Deshalb ist beides **Pflicht ab dem ersten Widget**.

**Vier gleichwertige Bedienwege (Grundprinzip):**

1. **Tastatur + Maus** — voller Komfort für alle ohne Einschränkung.
2. **Sprachsteuerung (Headset)** — für Menschen, die die Hände nicht benutzen können:
   Diktat + Steuerung, damit ist der ganze Desktop sprachbedienbar.
3. **Screenreader (+ Tastatur)** — für blinde und sehbehinderte Menschen; später
   kombinierbar mit Braillezeile.
4. **Controller (Gamepad)** — bei einem Gaming-OS gleichberechtigt: **fokus-basierte**
   Navigation (Stick/D-Pad = Fokus bewegen, A = aktivieren, B = zurück, Left-Stick
   drücken = Overlay/Schnellzugriff). Damit ist das ganze System wie eine Konsole vom
   Sofa aus bedienbar — und es ist zugleich ein weiterer Weg für Menschen, die nur
   einen Controller sicher bedienen können.

Die Wege sind **Kombinierbar** (blind + sprachbedient ist normal), aber jeder für sich
ist **vollständig**. Die bindende Regel daraus: **alle vier Wege landen bei denselben
Aktionen** — auf dieselben Buttons, dieselben Menüs, dieselben Consents (§20). Es darf
keine Bedienung geben, die nur per Maus existiert (sonst scheitert Weg 2/3/4), und keine,
die nur per Sprache existiert. Ein einziger Aktionsraum, vier Zugänge.

**Controller-Ehrlichkeiten:** Navigation klappt überall (deshalb Fokusmodell Pflicht);
**Tippen** per Controller ist schmerzhaft → für Texteingabe gibt es eine **Bildschirmtastatur**
(Fokus + Controller) als regulären Weg 4-Fallback. Der Compositor behandelt den Controller
als **normalen Eingabegeber** (Focus-Events, keine Sonderrechte) — das Gaming-Modul (M7)
liefert nur die Belegung/Mapping, der Aktionsraum bleibt derselbe.

### 21.1 Sprachneutralität (i18n)

- **Kein harter Text im Code:** alle UI-Zeichenketten sind **Schlüssel**
  (`settings.gpu.title`), die Texte liegen in **externen Katalogen pro Sprache**
  (z. B. `locale/de.toml`, `locale/en.toml` im `.rpp`, §3). Module dürfen eigene
  Übersetzungen mitliefern — die Community kann pro Modul übersetzen (passt zu GPL).
- **Deutsch + Englisch ab V1**; weitere Sprachen als Community-Beiträge.
- **Sprachwahl pro Nutzer**, nicht fürs ganze System (mehrere Nutzer, ein Rechner);
  Fallback-Sprache, wenn ein Schlüssel fehlt.
- **Plural-/Zahlen-/Datumsregeln pro Sprache** (CLDR-artig) und ein Schriftstapel, der
  **RTL und CJK-Shaping** kann — sonst sind „andere Sprachen" nur europäische.
- **Ross-Termi** (`.rex`, `.rpp`, Slot, Schutzklasse) haben kanonisch **englische**
  Fachbegriffe; **Schlüssel bleiben englisch, nur Werte werden übersetzt** (sonst
  brechen Übersetzungen bei jeder Umbenennung).
- Tastatur: Layout-Auswahl ab M3; **IME** (CJK-Eingabe) als Modul später.

### 21.2 Barrierefreiheit (a11y)

- **Accessibility-Baum ist Pflicht im GUI-Toolkit:** jedes Widget meldet Rolle, Name,
  Zustand und Fokus an den Systemdienst `a11y` (der Compositor sammelt es; das ist
  genau das, was egui über **AccessKit** schon mitbringt). → Ein Screenreader kann
  alles erfassen, was eine sehende Person sieht.
- **Tastatur zuerst:** jede Aktion ohne Maus erreichbar (Fokusmodell, Tab-Reihenfolge,
  Kurzbefehle). Das ist zugleich die Basis für Sprachsteuerung — und hilft dem
  Headless-Target (§18), weil nichts „nur grafisch" geht (CLI-Parität, §18).
- **Sprachsteuerung per Headset:** lokales Speech-to-Text (whisper.cpp-artig über
  `ai.inference`, M4) mit **Diktat** und **Befehlen** („Öffne Firefox", „Klicke auf OK",
  „Fenster schließen"). Wichtige Regel: **Sprache löst dieselben Aktionen aus wie ein
  Klick** — mit denselben **Consents** (§20) und Transaktionen. Kein Sonderrecht,
  kein Sonderweg an der Sicherheit vorbei.
- **Screenreader + Vorlesestimme (TTS)** lokal (piper-artig) als Standard, Cloud optional;
  Ansage von Fokusänderungen, Meldungen und — wichtig — von **Consent-Dialogen**.
- **Visuell:** UI-Skalierung je Monitor (Multihead, §11), hohe Kontraste,
  farbenfehlsicht-sichere Paletten, einstellbare Textgrößen.
- **Gaming:** Remapping, Untertitel, reduzierte Effekte als Vorgaben an das
  Gaming-Modul (§13/M7) — Barrierefreiheit endet nicht vor dem Vollbild.

**Ehrliche Grenzen:**
- **Consent-Dialoge müssen selbst barrierefrei bedienbar sein** (Sprache/Tastatur),
  sonst schließen die Sicherheits-Dialoge aus §20 genau die Nutzer aus, die man
  schützen will. Das ist eine Testpflicht, kein Nice-to-have.
- **a11y ist kein Add-on-Modul:** der `a11y`-Dienst ist Klasse `system` (geschützt, §5)
  und immer aktiv — er ist dünn (Baum + Brücke zu Screenreader/Sprache) und kostet
  im Ruhezustand praktisch nichts (§11).
- **Sprachsteuerung braucht ein passendes Modell:** Offline gilt — so gut wie das lokale
  STT-Modell; schlechtes Modell = schlechte Steuerung. Cloud-STT wäre möglich,
  aber es verlässt das Gerät (Warnung wie §20).

**Roadmap-Fit:** M2/M3 setzen **a11y-Baum + String-Schlüssel** im Toolkit voraus;
**Screenreader und Sprachsteuerung** kommen ab **M4**, weil sie die lokale
KI-Infrastruktur (`ai.inference`) brauchen — vorher gibt es sie bewusst nicht.

## 22. Andocken an das System — Ports als API für Apps & Spiele

**Prinzip:** Die Ports aus §3 sind nicht nur die Sprache *zwischen* Modulen,
sondern auch die **offizielle Andock-API für Programme**. Ein Spiel oder eine
Engine verlangt beim Start einfach den Port — **kein Konfigurieren, kein
Modell-Download, kein API-Key**: Der Service-Broker löst `ai.inference` auf,
prüft die deklarierte Capability (`requires = ["ai.inference"]`, §3) und gibt
eine befristete Session. Das ist derselbe Mechanismus wie beim Fenster-Consent
(§20) — nur dass die KI die *Nachfragerin* ist und der Broker *Antwortender*.

**Ein Vertrag, zwei Andockformen** (damit Linux- und Ross-Code identisch bleiben):

1. **Ross-nativ:** Unix-Socket am Broker. Der Kernel kennt die **Peer-Identität**
   jedes Aufrufs → Quotas, Logs und Capability-Prüfung hängen am Spiel selbst.
2. **OpenAI-kompatibler Endpunkt** (loopback, TLS optional): damit funktioniert
   jeder bestehende Stack ohne Ross-Wissen. **Genau hier dockt RustEngine an:**
   ihr `re-agent` abstrahiert Provider bereits hinter einem Trait
   (Ollama / llama.cpp / OpenAI-kompatibel) — auf Ross wird daraus einfach ein
   weiterer Provider „System-KI" mit Auto-Discovery des Endpunkts.

**Was das für Spiele-Entwickler heißt (der +Punkt für Ross):**

- **Keine Modell-Kopie pro Spiel** (Modelle sind Gigabyte schwer) — alle Spiele
  teilen **ein** geladenes Modell: spart RAM/VRAM, Update kommt **zentral** über
  den signierten Modell-Katalog (§4), nicht per Spiel-Patch.
- **Datenschutz gilt automatisch:** Der Nutzer entscheidet *einmal* lokal vs.
  Cloud (§20), und jede KI-Nutzung aller Spiele ist **protokolliert** und
  quotiert — ein Spiel kann nicht heimlich eine Cloud-API füttern, weil es ihr
  nie einen Key sieht.
- **Dasselbe Spiel läuft auf beiden Systemen:** Engine-Code spricht OpenAI-
  kompatibel; auf Linux zeigt der Provider auf `llama-server`/Ollama, auf Ross
  auf den System-Broker. **Kein port-spezifischer KI-Code.**

**Ehrliche Grenzen:**

- **Erststart-Freigabe bleibt:** „plug & play" meint *keine Konfiguration*, aber
  **ein** Consent-Dialog beim ersten KI-Aufruf eines Spiels (welches Spiel,
  welches Backend, lokales Modell vs. Cloud) — danach still, widerrufbar (§20).
- **Capability statt Modellname:** Spiele fragen „kleines lokales LLM",
  „Embeddings", „STT" nach — **nicht** „Modell XY v3". Sonst bricht jedes Spiel,
  sobald der Nutzer das Modell wechselt. Der Broker löst die Anforderung auf.
- **Quota & Fairness:** Pro-Identitäts-Budget (RAM, Token/min, GPU-Anteil),
  damit ein Spiel nicht den Rechner zulegt — unter Last entscheidet die
  Kernel-Policy (§11: Game-Thread hat Vorrang, Inferenz teilt sich).
- **Latenz-Stufen realistisch:** In-Game-NPC-Dialog braucht lokale Inferenz mit
  Priority; bis M5 (`gpu.compute`) läuft der Endpunkt CPU-only — gut für
  Dialog/Assistenten, nicht für Echtzeit-Streams.
- **Antwort = Daten, nie Befehl:** Was die KI zurückgibt, ist für das Spiel
  Inhalt wie Textur-Bytes — Injection auch über die KI-Schiene geblockt (§20).

**Roadmap-Fit:** M4 liefert den **Multi-Client-Endpunkt** von `ai.inference`
(beide Andockformen) inklusive Broker-Session + Quota; M5 ergänzt GPU-Freigabe
und Inferenz-Priorität für Echtzeit-Nutzung.

### 22.1 Verallgemeinerung — Andocken ist DAS System-Prinzip fürs Ökosystem

Der KI-Fall ist nur das Beispiel: **Jeder Port** (`audio`, `network`, `fs`
scopes, `gpu.compute`, `cloud`, später `input`) ist eine Andockstelle für
fremde Programme. Ein Programm implementiert nicht selbst, was das System
schon kann — es dockt an und wird dadurch **schlanker und schneller gebaut**;
ein Fix an einer Systemfunktion wirkt außerdem sofort für **alle** andockten
Programme, und der Nutzer hat **eine** Stelle für Einstellungen & Datenschutz.

**Andocken ≠ Berechtigung — die Regel, die das Ökosystem trägt:**

- Jede angezogene Funktion ist eine **eigene Capability**: Wer `ai.inference`
  andockt, hat danach kein `fs`-Schreibrecht und kein Netzwerk. Rechte
  vergibt **ausschließlich der Broker pro Port** (API-seitig, §3/§5/§6) —
  niemals „der Account“ für alles.
- **Keine Rechte-Kette:** Ein andocktes Programm darf seine Rechte nicht an
  Dritte weitergeben und kann sich auch nicht über andere Programme
  hochprivilegieren; jeder Aufruf wird gegen die **eigene Identität** (§6)
  geprüft. Ein Spiel, das die System-KI nutzt, bekommt deren *Antwort*, aber
  nie deren *Rechte*.
- **Sichtbarkeit:** Jede aktive Andockung ist im Consent-/Protokoll-System
  sichtbar (§20) — andocken hinterlässt immer eine Spur, nie eine Hintertür.

### 22.2 „system" ist die Voreinstellung, der eigene Server die Ausnahme

- Solange ein Programm nichts anderes konfiguriert, steht seine KI-Nutzung auf
  **`system`**: Es benutzt **genau das Modell, das der Nutzer fürs System
  eingestellt hat** — dasselbe Modell für alle andockten Apps und Spiele,
  geladen einmal, genutzt von vielen. Keine Extrawurst.
- Ein Programm darf bewusst ein **eigenes** Backend betreiben (dediziertes
  Modell, eigener llama-server im eigenen Scope) — legitim, aber dann ist es
  **sein** Backend mit **seinen** Kosten: eigener RAM/VRAB-Abzug von seiner
  Quota, eigene Freigabe, im Protokoll klar vom System-Modell getrennt.
- Die Auswahl ist eine **Nutzer-Einstellung pro Programm**, nicht dem
  Programm vorbehalten: Der Nutzer kann ein Programm zwingen, wieder auf
  `system` zu gehen.

### 22.3 Die Bedienwege aus §21 sind ebenfalls Andockfunktionen

- **STT/TTS stellt das System als Capability bereit** (ein Whisper-/piper-
  artiges Modell für alle): Ein Programm kann diktieren und vorlassen, ohne
  selbst ein Modell mitzubringen — Sprachbefehle im Programm mappern dabei
  auf dessen **eigene Aktionsliste** (dieselbe, die Maus/Tastatur/Controller
  nutzen, §21). „Sprache = Klick" gilt auch andockt.
- **Wer seinen a11y-Baum veröffentlicht (AccessKit), erntet doppelt:** auf
  Ross den System-Screenreader, auf Linux **Orca/AT-SPI** praktisch geschenkt
  — dieselbe einmalige Arbeit, zwei Systeme. (Ehrlich: „geschenkt" ab dem
  Tag, an dem der Baum live ist — Custom-Renderer veröffentlichen ihn nicht
  von selbst.)
- Umgekehrte Richtung: Programme, die das heute schon richtig machen (z. B.
  RustEngine mit Capability-Registry als Aktionsraum), sind später
  **Referenz-Andock-Beispiele** für Ross-Module — Engine und OS testen
  dieselben Regeln, nur aus verschiedenen Sitzen.

### 22.4 KI-Zugriffskontrolle — standardmäßig aus, erst global, dann pro Programm

**Grundsatz (Beschluss 2026-12-17):** Niemand entscheidet über die KI im
System als der Nutzer selbst — und zwar **bewusst aktivierend**, nicht durch
Nachlässigkeit. **Die KI-Funktion ist ab Ersteinrichtung deaktiviert**; erst
wer sie in den Systemeinstellungen einschaltet, hat sie. Eine komplett
deaktivierte KI hat **keinen** Zugriff auf das System: kein Mikrofon, keine
Dateien, kein Bildschirm, keine Programmstarts — der `ai.inference`-Dienst
läuft dann gar nicht, und Capability-Anfragen aller Programme werden mit
„abgewiesen" beantwortet, als gäbe es die KI nicht.

**Die Regler in den Systemeinstellungen (zwei Ebenen):**

1. **Global — was darf die KI überhaupt?** Ein Schalter je Wirkbereich,
   mindestens: Chat/Antworten · Bilder erzeugen · Programme starten ·
   Internetzugang · Explorer/Dateien · Desktop steuern (a11y-Baum lesen und
   Aktionen ausführen) · Mikrofon hören (STT) · Sprechen (TTS). jeder Bereich
   ist **eigenständig** regierbar — „Chat ja, Desktopsteuerung nein" ist eine
   normale Konfiguration, keine Sonderbehandlung.
2. **Pro Programm — geerbte Erlaubnis mit Deckel.** Ein Programm erbt die
   globalen Schalter; darüber stellt der Nutzer **pro Programm** enger (z. B.
   global darf die KI Dateien lesen, dieses Spiel darf es nicht). Enger
   machen geht immer, weiter als global nie — die globale Ebene ist die
   Obergrenze, nie ein Vorschlag.

**Anschluss an bestehende Regeln:** Das ist die konkrete Form von §20
(Consent-Pflicht, widerrufbar) und §22 („Andocken ≠ Hochprivilegierung"):
Der Erststart-Consent-Dialog zeigt genau diese Schalter, ein Widerruf wirkt
sofort, und jede KI-Nutzung bleibt protokolliert (§22). Der
„komplett aus"-Zustand ist dabei kein Trick, sondern der Auslieferungszustand
— Datenschutz durch Weglassen, nicht durch Versprechen.


**Anschlagtafel (M3-7c, Implementierung).** Die Login-Maschine liegt als
reiner Zeichen-Automat in `rossinstall::anmeldung` und wird von Konsole und
Desktop geteilt (§18-Doktrin): beide Wege prüfen gegen dasselbe Kontentop und
dieselbe Verriegelung. Fund aus dem Boot-Beweis: die GOP-Leinwand hängt an
`&BootServices`, die Konsole an `&mut SystemTable` — die Taste wird deshalb
als Wert (`Key` ist `Copy`) gelesen und die Leinwand pro Rahmen neu geholt,
statt einen GOP-Handle über die Schleife zu halten.
