# M8 — Betriebssicherheit unter Virtualisierung

**Beschlossen 2026-12-25.** Solange keine belastbare AMD-GCN-Karte da ist, ist
das **die eine Baustelle**: RosS in der Virtualisierung **hart und wiederholbar
stabil** machen — alles **rein in QEMU abnehmbar**, keine neue Hardware.
Erst wenn M8 steht, wird die nächste Baustelle aufgemacht (M10 / Gerät im
echten Blech). Grundsatz des Autors: **eine Baustelle fertig und stabil,
bevor die zweite beginnt.**

## Der Stand, ehrlich benannt (Suche vor dem ersten Kode)

- **RosS als Gast:** läuft seit M0 unter QEMU/OVMF; jede M-Station wurde per
  Hand-Boot-Skript abgenommen (`scripts/boot-qemu.sh`, `.tmp/ross/*/boot-*.sh`).
  Es gibt **keine wiederholbare, automatisierte Stabilitätsmatrix** — „stabil"
  ist heute eine Beobachtung, keine geprüfte Eigenschaft.
- **Eingebauter Hypervisor (`rosshyp`):** führt heute **genau einen** Gast-
  Durchlauf (VMXON → VMLAUNCH → VMXOFF, `kernel/src/main.rs` M6-1b/c). Es gibt
  **keinen wiederholten Gastbetrieb**, **keine Isolation eines Gast-Absturzes**
  (Triple-Fault/ungültiges Opcodes), und der Schutz „ohne VMX-Fahne kein MSR"
  lebt nur als Boot-Sonde.
- **`rosshyp` ist Intel-VMX-only.** Auf AMD (SVM/SVME, VMCB statt VMCS) würde
  die Sonde sauber absagen, aber ein **AMD-V-Pfad existiert nicht**. Das ist ein
  eigener, großer Meilenstein — **nicht** M8 (siehe „Geparkt").

## Was „stabil in Virtualisierung" messbar heißt (Abnahmelehre)

1. **Wiederholbarkeit:** identische Konfiguration → identisches Prüfprotokoll,
   N× hintereinander, ohne Hang, ohne Panik, ohne Blatt-Leck.
2. **Geräte-Breite:** RosS bootet über eine QEMU-Matrix (Maschinentypen,
   OVMF-Varianten, jedes Gerät an/aus, kein Medium, kein GOP) — und **degradiert
   sauber**, statt zu paniken, wenn ein Gerät fehlt.
3. **Gast-Käfig:** ein böser/defekter Gast darf **den Wirt nie zu Fall
   bringen**. Gast stirbt → Ross meldet eine **benannte Isolation**, verlässt
   die VMX-Root sauber, und der **nächste** Gast startet.
4. **Gast unter Wirt:** läuft RosS selbst unter KVM und sieht **kein** VMX,
   rührt es **nicht** an und sagt benannt „kein Hypervisor-Gelände" — nie ein
   Kipp.

## Meilentafel (eine Baustelle, Pakete der Reihe nach)

| Paket | Ergebnis | Abnahmekriterium | Status |
|---|---|---|---|
| **M8-1 · Wiederholbarkeits-Grundlage** | `scripts/stabilitaet.sh`: bootet RosS N× über eine kleine QEMU-Matrix (Zeilen `nackt`/`ton`/`netz`/`bild`), prüft je Lauf Abschluss + „keine Panik" (`[PANIC]:`) + Determinismus-Signatur; schreibt ein Flake-Journal | Matrix fährt grün, N≥10 je Zeile; Funde (falls) protokolliert | ✅ |
| **M8-2 · Gast-Käfig (Isolation + Neustart)** | `rosshyp`/Kernel: Gast läuft **wiederholbar** (kein VMX-Zustands-Leck über Läufe), ein **abstürzender Gast** ist **isoliert** (Wirt überlebt, VMXOFF sauber, nächster Gast startet) | kaputter Gast unter QEMU → benanntes Isolations-Urteil, Boot läuft weiter; Mehrfachläufe lecken kein Blatt | ✅ |
| **M8-3 · Gast-unter-Wirt (KVM-nested)** | RosS unter KVM: VMX-Sonde verhält sich korrekt (rührt VMX nur mit Fahne an), Nested-Pfad ohne Kipp | Boot unter `-enable-kvm` (VMX sichtbar/unsichtbar je nach Flag) beide sauber | ✅ |
| **M8-4 · Regression verankert** | M8-1..3 als **laufende Suite**; wird zum stehenden Gate für „stabil in Virtualisierung"; in README/docs festgeschrieben | Suite läuft; Tor M8 (§13) | ✅ |

**Reihenfolge:** M8-1 ist das Rückgrat (misst erst, wie stabil es *wirklich*
ist — das kann Funde bringen, die M8-2/3 schärfen). M8-2 ist der Kern der
„Virtualisierung stabil". M8-3 rundet die Gast-seite ab. **Tor §13** am Ende:
Audit des M8-Zuwachses (VMX-Zustandsmaschine, Zeiger in der EPT/Gast-Tafel,
Fehlerpfade), Funde in docs/23.

## Ergebnis M8-1 (Abnahme 2026-12-25)

Erster Beweislauf über `scripts/stabilitaet.sh 10` (Kernel-Hash `0524b549…`):

| Zeile | Geraete | Ergebnis |
|---|---|---|
| `nackt` | nur ESP (kein Ton/Netz/NVMe/Bild) | **10/10 grün** |
| `ton`   | + intel-hda/hda-duplex | **10/10 grün** |
| `netz`  | + e1000 (user-netdev) | **10/10 grün** |
| `bild`  | + secondary-vga | **10/10 grün** |

**40 Boote, 0 Flakes, 0 Panik, keine abweichende Determinismus-Signatur.**
Das Flake-Journal (`/home/artak/Projekt/.tmp/ross/m8/stabilitaet/flake-journal.md`)
hat **keinen** `## Flake`-Abschnitt — RosS bootet auf dieser QEMU-Basis heute
bereits **wiederholbar und deterministisch**. Fehlende Geräte degradieren sauber
benannt (`kein HDA-Controller`, `kein Ethernet-Controller`, `kein NVMe-Controller`,
`kein Bildwerk`, `kein Kontentop`), nie ein Kipp.

**Zwei ehrliche Bring-up-Funde** (für künftige QEMU-Stationen festgehalten):
- **q35 zieht automatisch eine `e1000e`-NIC**, deren ROM (`efi-e1000e.rom`) in der
  projekt-lokalen `.tools/qemu` fehlt → sofortiger Abbruch. Gegenmittel: `-nic none`
  (die schweren Stationen umgehen das, indem sie selbst eine `e1000` mit `romfile=` setzen).
- **Zeitachse des Boots:** M0-Banner + Desktop bei ~2,5 s, dann eine ~12-s-
  Demo-Anlaufphase (Startmenü/Spiel-Frames mit Firmware-`stall`), Abschluss
  (`Audio-Dienst: Mischer läuft`, letzte Login-Zeile) bei **~14,6 s**. Daher
  Poll-Fenster 22 s (endet aber kausal ~15 s, sobald die späte Marke da ist).
- **Bewusst ohne Ross-Platte:** die löste den kausalen Login-Pfad aus (wartet auf
  Taste) — Sache der schweren `boot-qemu.sh`, nicht dieses Wiederholbarkeits-Harness.

## Grundlagen M8-2 (Recon 2026-12-25, vor dem ersten Kode)

Die Maschine ist ein **QEMU-Gast mit durchgereichtem VMX** (`/dev/kvm`,
`kvm_intel.nested=Y`). RosS sieht darin echtes VMX und kann selbst Hypervisor
sein — **nested-KVM macht M8-2 *und* M8-3 vollständig in QEMU abnehmbar.**

**Baseline-Beweis** (RosS unter `-machine q35,accel=kvm -cpu host`, Ross-Platte
mit `/guest.bin`): `VMXON geglueckt` → `Anlauf: Kenn 0 … Beweis 1` →
`Gast-Ausstieg: 36 Ausstaege, zuletzt Vorwegnahme-Timer` →
`Gast-Schlag: Takt 0 -> … (wuchs ueber zwei Ausstaege)`. Der heutige
Einzel-Gastlauf ist also **gruen**; der Kaefig setzt darauf auf.

Fakten, die den Kode formen:
- **Gast läuft früh:** `vmx::vmx_sonde` ist der erste Nachweis (Boot-Zeile 102)
  und ruft intern `gast_versuch`. Der Gast endet **vor** der Anmeldung → das
  Harness faengt „Gast-Schlag" kausal ab, bevor eine Taste blockiert.
- **`/guest.bin` ist eingebaut:** `mkbtrfs.py` webt den Demo-Gast (Inode 272)
  in jede Ross-Btrfs-Root — keine separate Bau-Station noetig.
- **Trampolin-Vertrag:** Handler `ross_vm_ausstieg` liefert `0` = `vmresume`
  (Gast weiter), nicht-`0` = Pass-Ende. `ross_vmx_durchlauf()` = **ein**
  VMXON-Sitz; Wiederholbarkeit = denselben Sitz mehrfach durchlaufen, mit
  `VMCLEAR/VMPTRLD/VMWRITE`-Neufuellung zwischen den `VMLAUNCH`en.
- **Heutige Fehlerbehandlung:** jeder unbekannte Ausstieg (u. a. Grund 0
  Ausnahme, Grund 33 Einlassfehler) faellt im Handler auf „Stopp" zurueck —
  der **Wirt ueberlebt bereits**, aber es gibt **kein benanntes
  Isolations-Urteil** und **keinen Mehr-Gast-Betrieb**. Genau das ergaenzt M8-2.

**M8-2-Arbeitsschritte (Reihenfolge):**
1. `ein_gastpass()` aus `gast_versuch` herausloesen (ein Durchlauf, klarer
   Rueckgabe-Typ: Fertig / Abgestuerzt {grund, meldung} / Fehler).
2. Kaefig-Schleife: N Gaeste hintereinander im selben VMXON-Sitz; jeder Pass
   meldet benannt; **ein Absturz ueberlebt der Wirt und der naechste Gast
   startet** (kein Blatt-/VMX-Zustands-Leck ueber die Pässe).
3. kaputter Gast als Beweis: ein absichtlich fehlerhafter Gast (Grund 0/33) →
   benanntes Isolations-Urteil, Boot laeuft weiter; gegen einen gesunden Gast
   im selben Lauf abgrenzen.
4. `scripts/gastkaefig.sh` (KVM, Ross-Platte): N Wiederholungen + ein
   Absturz-Gast, prüft „Wirt ueberlebt, jeder naechste Gast startet".

## Ergebnis M8-2 (Abnahme 2026-12-25)

Käfig-Treiber im Kernel (`kernel/src/main.rs`): `gast_versuch` ist jetzt der
Kaefig — er liest `/guest.bin` einmal und faehrt **drei Sitze** im selben Boot.
Der eigentliche Durchlauf ist nach `gast_sitz(bs, f, saetze, gast, kaputt,
ergebnis)` herausgeloest; `kaputt` stellt den Gast-Anweisungzeiger auf
`RAUM_BIS + 0x1000` (jenseits von Gast-Tafel **und** EPT — weder dort noch dort
liegt ein Rahmen), damit dieser Sitz deterministisch als Absturz endet. Neues
`Ruestzeug::gebe_frei` gibt an **jedem** Ausstiegs-, Fehler- und Erfolgsende
alle unter der Kappe belegten Seiten frei — der Grund, warum Sitz 3 nach Sitz 2
wieder frischen Raum vorfindet (kein Zustands-Leck).

Beweislauf unter nested-KVM (`scripts/gastkaefig.sh 10`, Kernel-Hash `25020e83…`):

| Sitz | Einstieg | Ausstieg | Urteil |
|---|---|---|---|
| 1 gesund | Blob `0` | 36 Ausstiege, Grund 52 (Vorwegnahme-Timer), Beweis 1 | **gesund** |
| 2 kaputt | `RAUM_BIS + 0x1000` | 1 Ausstieg, Grund 0 (#PF, Vektor 0xE, Gast-RIP `0x1000001000`) | **isoliert** |
| 3 gesund | Blob `0` | 36 Ausstiege, Grund 52, Beweis 1 | **gesund** |

Schlusszeile jedes Laufs: `Gast-Kaefig: gesund1=true isoliert=true gesund2=true
(Grund 52/0/52)` → `3/3 — gesunder Gast, kaputter isoliert, naechster Gast
startet. Wirt ueberlebt.` **10/10 Boote grün, kein `[PANIC]:`, kein Blatt-Leck.**
Der kaputte Gast steigt als **#PF (Grund 0, Gast-RIP im Niemandsland)** aus —
nicht als stummer Dreifachfehler; der Wirt erreicht in jedem Sitz VMXOFF und
antwortet benannt. Der angebundene Robustheits-Fix in `scripts/stabilitaet.sh`
(feste END-Marke `Anmeldung vertagt` statt starrer 1-s-Timeout nach dem Mischer)
beseitigt ein **Zeitrennen** in der Determinismus-Signatur (spaete Modell-/Cloud-/
Login-Zeilen fluellen jetzt sicher ein) — M8-1 faehrt danach erneut 4×10 grün.

## Ergebnis M8-3 (Abnahme 2026-12-25)

M8-3 braucht **keinen neuen Kernel-Kode** — die Sonde (M6-1) prüft schon zuerst
CPUID.1:ECX[5] und rührt ohne diese Fahne kein VMX-MSR an. Was fehlte, war ein
Beweis, der das **unter realem KVM** (nicht TCG) in **beiden** Flag-Lagen
verankert. `scripts/gastkvm.sh` faehrt dazu denselben Kernel N× je Lage:

| Lage | QEMU-CPU | erwartetes Verhalten | Ergebnis |
|---|---|---|---|
| `vmx_an` | `-cpu host,+vmx` | Fahne gesetzt → Sonde tritt in die Root (`VMXON geglueckt`), Nested-Pfad fährt den Käfig, Boot läuft weiter | **10/10 grün** |
| `vmx_aus` | `-cpu host,-vmx` | Fahne maskiert → `kein VMX am CPU … keine MSR-Ruehrung`, kein VMXON, Boot läuft weiter | **10/10 grün** |

Belegzeilen (Kernel-Fingerabdruck `8cb8159f…`, nested=`Y`):
- `+vmx`: `VMXON geglueckt` → `Gast-Kaefig: 3/3 … Wirt ueberlebt` → `Anmeldung
  vertagt` (Root unter nested-KVM betreten, Käfig fährt, Boot erreicht das Ende).
- `-vmx`: `kein VMX am CPU (Blatt 1, ECX Bit 5 null) — keine MSR-Ruehrung` →
  `Anmeldung vertagt` (kein VMXON, kein MSR-Griff, kein Panic, kein Kipp).

**20/20 Boote grün, kein `[PANIC]:`.** Damit ist die Invariante gemessen, die
M8-1 (TCG, immer „kein VMX") und M8-2 (KVM, immer „VMX da") einzeln nicht
zeigen: **dieselbe Sonde entscheidet flag-treu** — mit Fahne Root und Käfig,
ohne Fahne sauberer Verzicht — und der Nested-Pfad kippt den Boot nie.

## Ergebnis M8-4 + Tor §13 (Abnahme 2026-12-25)

**Suite.** `scripts/m8-virtualisierung.sh` bündelt M8-1..3 zu einem Gate: es
faehrt `stabilitaet.sh` (TCG, immer moeglich), `gastkaefig.sh` und `gastkvm.sh`
(nested-KVM) hintereinander und uebersetzt jedes Exit-Signal (0 gruen / 1
Abweichung / 2 ohne `/dev/kvm` uebersprungen) in ein Sammelurteil. Abnahme
`m8-virtualisierung.sh 3` auf devki: **21 Boote, alle gruen, `TOR BESTANDEN`**.
Ohne KVM melden die beiden KVM-Teile eine klare Absage und die Suite faehrt nur
den TCG-Teil — Teil-Gruen, nie ein Vorwand. Damit ist „stabil in Virtualisierung"
ein *laufendes* Tor, keine Einzelbeobachtung mehr.

**Tor §13 — Audit des M8-Zuwachses** (`gast_sitz`/`gast_versuch`/`Ruestzeug::gebe_frei`/
`GastErgebnis` in `kernel/src/main.rs`). Geprueft und **bestanden**:

- **Kein Doppel-Freigeben.** Jeder Sitz besitzt sein eigenes `Ruestzeug`
  (eigener `ruestzeug_holen`-Aufruf); `gebe_frei` laeuft auf genau einem
  Terminalpfad (VMXON-Fehl / `ausstieg` / `kenn!=0` / normales Ende), jeder
  sofort von `return;` gefolgt. Kein Pfad gibt zweimal frei.
- **VMXOFF vor Freigabe.** Der VMXON-/VMCS-Bereich wird erst nach `vmxoff()` +
  CR4-Rueckgabe frei (bzw. beim VMXON-Fehlpfad, wo die Root nie betreten war) —
  kein Freigeben waehrend des Root-Aufenthalts (sonst UB).
- **Seitenzahlen 1:1.** Alle acht Besorgungen werden je genau einmal und mit der
  richtigen Blattpzahl frei (`vmcs` liegt in `vmxon + 4096` und geht mit dem
  Zwei-Seiten-Block mit). Sitz 3 findet nach Sitz 2 frischen Raum (kein Leck).
- **Kanonischer Absturz-RIP.** `RAUM_BIS + 0x1000` (< 2⁴⁷) liegt jenseits von
  Gast-Tafel **und** EPT; die Exception-Bitmap (Bit 14) loest den #PF-Ausstieg
  **vor** dem Gast-IDT-Dispatch aus — deterministischer Ausstieg, kein
  Dreifachfehler. Unter 50+ Boots nie ein Kipp.

**Ein kleiner bekannter Punkt (nicht behoben, bewusst):** scheitert innerhalb
eines `ruestzeug_holen`-Aufrufs eine *spaetere* Besorgung, bleiben die vorher
belegten Seiten stehen (Teil-Leck nur auf diesem seltenen Erwerbs-Fehlpfad).
Praktisch folgenlos — jeder *erfolgreiche* Sitz gibt voll frei, und der Pfad
trat ueber 50 Boote nie ein. In docs/23 als bekannter Rest vermerkt; ein Fix
waere ein Rueckgabe-umbauter Acquire-Pfad, der die einfache Zeilen-Kette
aufblaht — lohnend erst, wenn mehrere Kaefige parallel laufen.

Fundstelle Sicherheitsmodell: docs/23 („Tor M8 — Audit des M8-Zuwachses").

## Sicherheitsflächen (docs/23-Gate) — neu in M8

- **VMX-Zustandsmaschine** (VMXON/VMCLEAR/VMLAUNCH/VMXOFF über Läufe): ein
  falsch geführter Zustand = Undefined Behavior. Impfung: jeder Pfad prüft
  Vorbedingung, Root-Eintritt/-Austritt immer gepaart; keine MSR-Berührung ohne
  CPUID-Fahne (der bereits vorhandene Schutz wird zur *geprüften* Invariante).
- **Gast-gesteuerte Adressen** (EPT/Gast-Tafel, PIO-Ringe, Postkasten):
  Gast-Werte sind **nicht vertrauenswürdig** — jede Übersetzung bleibt auf
  die erlaubten Fenster begrenzt (docs/23 Index-/Überlauf-Grundregel).
- **Triple-Fault/Exception-Exit:** der Exit-Handler liest Gast-Zustand — nur
  geprüft und mit harner Feldgrenze.

## Geparkt nach M8 (mit Wieder-aktivierungs-Trigger)

- **M9 (neu) · AMD-V/SVM-Backend für `rosshyp`** — VMCB statt VMCS, eigener
  Exit-Weg. Großer Brocken, braucht AMD-CPU-Ziel (dein A6-6400K oder QEMU
  `-cpu EPYC`/`qemu64` mit SVM). **Trigger:** nach M8, wenn die AMD-Baustelle
  als *nächste* an der Reihe ist.
- **M10 · PCI-/ACPI-Geräte-Modell** (echtes Blech) — braucht keine GPU, aber
  eine eigene Baustelle. **Trigger:** M8 stabil.
- **M11-2 · natives 3D/Vulkan** — **Trigger: eine belastbare AMD-GCN+-Karte
  steckt drin** (RX 550/580 oder HD 7750/R7 250) und GPU-Preise sind tragbar.
  Bis dahin ruht es; die QEMU-gl-Machbarkeitsstation bleibt in docs/25 stehen.
