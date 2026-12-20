# M6 — Gast-Vollbild (V1-Spielweg): Arbeitspakete

Ziel aus docs/00 §13: **Hypervisor + GPU-Passthrough; Windows-/Linux-Gast;
Cloud-Modul (Explorer-Mounts); Gast-Audio über virtio-sound auf das
`audio`-Port.** Gast im Vollbild, Hotkey zurück (§102). Wie bei M5 muss
vor dem ersten Code die Entscheidung stehen, **was auf diesem Werkzeug
überhaupt beweisbar ist** — und wieder gilt: Ross baut den eigenen Teil
und benennt die Ersetzung ehrlich.

## Die Ersetzung, ehrlich benannt (Entscheidung M6-1, 2026-12-19, verifiziert am Werkzeug)

Sondenlage auf devki (CPUID-Sonde als eigene UEFI-App, Lauf
`.tmp/ross/m6/probe3.log`/`probe4.log`):

* Der Build-Rechner hat `/dev/kvm`, `kvm_intel.nested=Y`, und die CPU
  trägt VMX. Ross kann VMX also **wirklich** erreichen.
* Unter `-machine q35,accel=kvm -cpu host,+vmx` meldet die Sonde:
  `vmx=JA`, Anbieter `KVMKVMKVM` (Intel i3-N305). Der Hypervisor-Weg
  ist unter QEMU beweisbar — verschachtelt auf echtem KVM.
* Ohne diese Schalter (so liefen **alle früheren Volltriebe**) meldet die
  Sonde: `vmx=NEIN`, Anbieter `TCGTCGTCGTCG` — TCG emuliert kein VMX.
  Die M6-Läufe brauchen darum `accel=kvm` und `-cpu host,+vmx`
  ausdrücklich; die bisherigen Beweisläufe bleiben unangetastet unter TCG.

Daraus die fünf Ersatzungen, jeder Punkt eine Grenze, keine Ausrede:

1. **Hypervisor: eigener VMX-Kern (Crate `rosshyp`, no_std).** Ross führt
   VMXON, VMCS, EPT (2-MiB-Seiten, identitätsgemappte Untergrenze) und den
   VM-Eintrag direkt ins IA-32e — kein Real-Mode-Gefrickel; der Einstieg
   ins emulierte Real Mode braucht `unrestricted guest` und wird nur
   genommen, wenn der Capability-MSR es hergibt. Den Gast-Bring-Up baut
   Ross selbst: Hypervisor richtet GDT und Gast-Seitentabelle ein. Die
   VM-Exit-Behandlung trägt,
   was der Beweispfad verlangt: CPUID (Gast darf fragen), HLT,
   Preemption-Timer, MSR-Fenster, Dreifachfehler — jeder Grund benannt,
   keiner verschluckt. Beweis: echter VMX-Betrieb **in** der Ross-VM
   unter KVM (Verschachtelung), Gast-Herzschlag auf der Konsole.
2. **GPU-Passthrough: Grenze, ehrlich gesetzt.** Unter QEMU gibt es kein
   VT-d und kein durchgereichtes Gerät — physischer Passthrough ist auf
   diesem Werkzeug nicht beweisbar (Muster: M5-3 wies die Grenze am
   `device_del`-Versuch nach). Ross baut stattdessen den **Bildschirm-
   Fenster-Pfad**: der Hypervisor legt ein Framebuffer-Fenster in den
   Gast-Speicher, der Gast malt hinein, der Compositor trägt das Fenster
   als Vollbildkarte und der Hotkey kehrt zum Desktop zurück (§102) —
   bewiesen am Pixel, genau wie der Zweitkopf. Der echte Passthrough
   folgt auf echter Hardware; die Naht (Gast malt, Ross zeigt) bleibt
   dieselbe.
3. **Gast: eigener Ross-Demo-Gast statt Windows/Linux.** Es gibt hier
   keinen Windows-Installer und keinen Linux-Build, und Fremd-Binärblöcke
   verbietet die Regel wie bei M4 (llama.cpp → eigener Kern). Der
   Beweispflicht genügt ein **Ross-Demo-Gast**: ein no_std-Langmode-
   Binärbild aus dem Repo (Zweitbau wie das M4-Bild, Python-Linker ohne
   Fremdwerkzeug), das den Postkasten füttert, die Streifen malt und den
   Ton sendet. Ein echter Multiboot-/Linux-Lader ist ein Antrag, sobald
   ein fremder Gast-Kernel auf diesem Rechner liegen darf; die
   VMCS-Eintrag-Maschine des `rosshyp` ist dafür schon gebaut.
4. **Gast-Audio: virtio-sound-Nachbau, Ton auf dem `audio`-Port.** Ross
   emuliert dem Gast ein virtio-Sound-Gerät (PCI, Common/Notify-
   Kapabilities, Split-Ring) und schiebt jedes Play-PCM auf das
   `audio`-Port — Beweis: LPIB-Verzehr an echtem HDA-DMA, genau wie der
   Medienpfad seit M2. Das ist die schwerste Geräte-Nachbauarbeit seit
   e1000; sie steht darum nach Vollbild und Postkasten.
5. **Cloud-Modul: HTTP-Mount im Explorer über den eigenen Stapel.**
   Kein NFS/SMB-Monteur (kein Fremdwerkzeug, kein fremder Daemon): der
   Mount ist ein **WebDAV-achtiger HTTP-Ordner** gegen Ross' eigenen
   Stapel (rossnet: TCP, HTTP-Leser) — Beweis: Wirts-Server liefert
   Dateiliste und Bytes, der Explorer zeigt beides, das geladene Bild
   erscheint als Karte im Screenshot-Pixel. Samba/NFS sind Anträge mit
   eigenen Paketen.

Und das M5-Erbe: die **Rechen-Maschine am Gerät** braucht ein echtes
Rechen-Gerät — QEMU führt keines (M5-1-Entscheidung). Die Schiene
(M5-2-Vertrag) bleibt die Naht, die CPU-Referenz die einzige Erfüllerin,
bis echtes Gerät da ist; das ist keine M6-Arbeit, sondern ein Hardware-
Antrag (M7/V2). Der Volltrieb nennt die Maschine ehrlich beim Namen.

## Arbeitspakete (Reihenfolge ist Pflicht; Details werden bei Arbeitsbeginn festgeschrieben)

| # | Paket | Beweis |
|---|-------|--------|
| M6-1 ⏳ | **Hypervisor-Kern** (`rosshyp`, no_std): Capability-MSR-Leser (Fixtures aus der ersten Beweisboot-Serienausgabe), VMXON/VMCS-Layout, EPT-Bau, Exit-Grund-Tabelle, Postkasten-Protokoll; Kernel-Andock M6-1a ✅ (Beweislauf unter KVM, 2026-12-20); M6-1b: VMXON/VMXOFF ✅ (Beweislauf 2026-12-20), Rest: VM-Eintrag + Gast-Herzschlag | Host-Goldproben gegen MSR-Fixtures; Volltrieb (KVM-Lauf): Ross meldet VMXON geglückt und Gast schlägt |
| M6-2 ⏳ | **Gast-Vollbild**: Ross-Demo-Gast (langmode, Zweitbau), Framebuffer-Fenster, Compositor-Vollbildkarte mit Hotkey zurück (§102) | Gast-Streifen am Screenshot-Pixel, Rückweg am Desktop-Pixel |
| M6-3 ⏳ | **Gast-Audio**: virtio-sound-Nachbau für den Gast, Treiber im Demo-Gast, PCM → `audio`-Port → HDA | LPIB-Verzehr eines Gast-Tons |
| M6-4 ⏳ | **Cloud-Modul**: HTTP-Ordnermount im Explorer über rossnet | Liste + Bildbytes vom Wirts-Server, Pixel bewiesen |
| M6-5 ⏳ | **Tor M6** (§13) | Audit, README, Docs |

## M6-1a — Beweis und Lehren des Sonde-Laufs (2026-12-20)

Der Volltrieb unter `-machine q35,accel=kvm -cpu host,+vmx` (Protokolle
`.tmp/ross/m6/boot-m6b.log`/`boot-m6c.log`) liest die Capability-MSRs per
`rdmsr` und legt sie `rosshyp` vor; die Konsole trägt Rohzeile, Deutung
und Steuerpaare. Fünf Lehren, jede im Code festgehalten:

1. **Halbbedeutung berichtigt.** Die untere Hälfte eines Steuerungs-MSRs
   trägt die **Pflicht-Einsen direkt** (Linux, `adjust_vmx_controls`:
   „bit == 1 in low word ==> must be one"), nicht deren Umkehrung. Die
   erste Deutung hatte die Hälften verwechselt und lieferte im echten
   System `nadel 0xFFFFFFE9` statt `0x56`.
2. **Drei Bit-Stellungen berichtigt** (nach `vmxfeatures.h`):
   Preemption-Timer = Pin-Bit **6** (Bit 5 sind die virtuellen NMIs),
   Secondary-Aktivierung = Primary-Bit **31**, EPT = Secondary-Bit **1**.
3. **Widerspruch wacht.** `SteuerZiel::setze` prüft zuerst, ob die
   Erlaubnis die Pflicht überhaupt deckt — ein sich widersprechendes
   Capability-MSR wird mit `Widerspruch(bits)` benannt, statt still-
   schweigend eine unzulässige Setzung zu liefern. Die KVM-Werte
   erfüllen die Inklusion; die Prüfung macht die Aussage nachprüfbar.
4. **Gemessene Setzung (KVM-Gast, i3-N305):** Pflicht/Erlaubnis am Nadelpaar
   `0x16`/`0xFF`, Trieb `0x04006172`/`0xFFF9FFFE`, Ausgang
   `0x00036DFB`/`0x007FFFFF`, Eingang `0x000011FB`/`0x0000F3FF`,
   zweite Hand `0`/`0x06137BFF` — die Ross-Setzung heißt darauf
   `nadel 0x56`, `trieb 0x840061F2`, `zweit 0x2`, `ause 0x2B6FFB`,
   `ein 0x13FB`; Basic-Kennung `0x11E57ED0`, VMCS-Größe 4096,
   EPT mit PWL4/2MiB/1GiB/WB, Sperre `0x5`.
5. **Sonden-Disziplin.** Ohne VMX-Fahne in CPUID.1:ECX[5] rührt die Sonde
   kein MSR an (TCG-Läufe melden die benannte Absage und booten weiter);
   `cpuid` schreibt EBX über eine push/pop-Klammer, weil LLVM den
   Register reserviert.

## M6-1b (erste Stufe) — VMXON am echten CPU (2026-12-20)

Der Volltrieb `boot-m6d.log` (KVM, drei Triebe) beweist den Eintritt in
die VMX-Root: zwei seitengereine `LOADER_DATA`-Blätter als VMXON- und
VMCS-Bereich (`0xE9F7000`/`0xE9F8000`), die Revisionskennung `0x11E57ED0`
aus der rosshyp-Deutung vorn in beide geschrieben, `CR4.VMXE` gesetzt,
`VMXON`—`VMXOFF`, `CR4` zurück. Zwei Lehren:

1. **Der VMXON-Operand ist ein Speicherfach, kein Registerwert.**
   `VMXON r/m64` erwartet die Adresse des Bereichs *im Operanden* —
   der Kernel legt die Bereichsadresse auf den Stack und ruft
   `vmxon qword ptr [rsp + 8]` (derselbe Weg wie Linux' `vmx_ops.h`).
   CF (unzulässiger Zustand) und ZF (überraschend schon in Root) werden
   zu benannten Statuszahlen, nie zu einem Abort.
2. **Ein- und Ausstieg gehören zusammen.** Die Stufe betritt die Root
   und verlässt sie im selben Zug; Interrupts bleiben während des
   Übergangs aus (`pushfq`/`cli`/`popfq`), der Rechner kehrt in den
   Sonden-Zustand zurück — der nächste Trieb bootet unverdrossen.

Rest von M6-1b: VMCS mit dem Füllplan füllen, VMLAUNCH, der Demo-Gast
(`scripts/mkguest.py`, 38 Byte) schlägt im Postkasten.

## Beweismittel-Form

Wie seit M4: jedes Paket bekommt (1) Host-Goldproben gegen nachgebaute
Geräte-/Register-Treue, (2) eine Beweiszeile im Volltrieb-Protokoll,
(3) wo immer möglich das Pixel am Screenshot. Ein Volltrieb gilt nur mit
allen Ankern der `>>> M0 ERFOLG`-Bedingung.
