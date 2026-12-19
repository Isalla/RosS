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
| M6-1 ⏳ | **Hypervisor-Kern** (`rosshyp`, no_std): Capability-MSR-Leser (Fixtures aus der ersten Beweisboot-Serienausgabe), VMXON/VMCS-Layout, EPT-Bau, Exit-Grund-Tabelle, Postkasten-Protokoll; Kernel-Andock M6-1a: MSR-Dump als Beweiszeile; M6-1b: VMXON + VM-Eintrag + Gast-Herzschlag | Host-Goldproben gegen MSR-Fixtures; Volltrieb (KVM-Lauf): Ross meldet VMXON geglückt und Gast schlägt |
| M6-2 ⏳ | **Gast-Vollbild**: Ross-Demo-Gast (langmode, Zweitbau), Framebuffer-Fenster, Compositor-Vollbildkarte mit Hotkey zurück (§102) | Gast-Streifen am Screenshot-Pixel, Rückweg am Desktop-Pixel |
| M6-3 ⏳ | **Gast-Audio**: virtio-sound-Nachbau für den Gast, Treiber im Demo-Gast, PCM → `audio`-Port → HDA | LPIB-Verzehr eines Gast-Tons |
| M6-4 ⏳ | **Cloud-Modul**: HTTP-Ordnermount im Explorer über rossnet | Liste + Bildbytes vom Wirts-Server, Pixel bewiesen |
| M6-5 ⏳ | **Tor M6** (§13) | Audit, README, Docs |

## Beweismittel-Form

Wie seit M4: jedes Paket bekommt (1) Host-Goldproben gegen nachgebaute
Geräte-/Register-Treue, (2) eine Beweiszeile im Volltrieb-Protokoll,
(3) wo immer möglich das Pixel am Screenshot. Ein Volltrieb gilt nur mit
allen Ankern der `>>> M0 ERFOLG`-Bedingung.
