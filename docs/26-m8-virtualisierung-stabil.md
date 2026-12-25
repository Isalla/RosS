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
| **M8-1 · Wiederholbarkeits-Grundlage** | `scripts/stabilitaet.sh`: bootet RosS N× über eine kleine QEMU-Matrix, prüft Abschluss-Banner + „kein Hang/keine Panik" + sauberen Abbau bei fehlendem Gerät; erstes Flake-Journal | Matrix fährt grün, N≥10 je Zeile; Funde (falls) protokolliert | ⏳ |
| **M8-2 · Gast-Käfig (Isolation + Neustart)** | `rosshyp`/Kernel: Gast läuft **wiederholbar** (kein VMX-Zustands-Leck über Läufe), ein **abstürzender Gast** ist **isoliert** (Wirt überlebt, VMXOFF sauber, nächster Gast startet) | kaputter Gast unter QEMU → benanntes Isolations-Urteil, Boot läuft weiter; Mehrfachläufe lecken kein Blatt | ⏳ |
| **M8-3 · Gast-unter-Wirt (KVM-nested)** | RosS unter KVM: VMX-Sonde verhält sich korrekt (rührt VMX nur mit Fahne an), Nested-Pfad ohne Kipp | Boot unter `-enable-kvm` (VMX sichtbar/unsichtbar je nach Flag) beide sauber | ⏳ |
| **M8-4 · Regression verankert** | M8-1..3 als **laufende Suite**; wird zum stehenden Gate für „stabil in Virtualisierung"; in README/docs festgeschrieben | Suite läuft; Tor M8 (§13) | ⏳ |

**Reihenfolge:** M8-1 ist das Rückgrat (misst erst, wie stabil es *wirklich*
ist — das kann Funde bringen, die M8-2/3 schärfen). M8-2 ist der Kern der
„Virtualisierung stabil". M8-3 rundet die Gast-seite ab. **Tor §13** am Ende:
Audit des M8-Zuwachses (VMX-Zustandsmaschine, Zeiger in der EPT/Gast-Tafel,
Fehlerpfade), Funde in docs/23.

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
