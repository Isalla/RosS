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
   eigenen Paketen. Für die Update-Zustellung über diesen Mount gilt die
   Festlegung im Abschnitt „M6-4 — Festlegung der Update-Zustellung".

Und das M5-Erbe: die **Rechen-Maschine am Gerät** braucht ein echtes
Rechen-Gerät — QEMU führt keines (M5-1-Entscheidung). Die Schiene
(M5-2-Vertrag) bleibt die Naht, die CPU-Referenz die einzige Erfüllerin,
bis echtes Gerät da ist; das ist keine M6-Arbeit, sondern ein Hardware-
Antrag (M7/V2). Der Volltrieb nennt die Maschine ehrlich beim Namen.

## Arbeitspakete (Reihenfolge ist Pflicht; Details werden bei Arbeitsbeginn festgeschrieben)

| # | Paket | Beweis |
|---|-------|--------|
| M6-1 ✅ | **Hypervisor-Kern** (`rosshyp`, no_std): Capability-MSR-Leser (Fixtures aus der ersten Beweisboot-Serienausgabe), VMXON/VMCS-Layout, EPT-Bau, Exit-Grund-Tabelle, Postkasten-Protokoll; Kernel-Andock M6-1a ✅ (Beweislauf unter KVM, 2026-12-20); M6-1b ✅ (VMXON/VMXOFF 2026-12-20; VMCS gefüllt, VMLAUNCH + Gast-Schlag 2026-12-23) | Host-Goldproben gegen MSR-Fixtures; Volltrieb (KVM-Lauf): Ross meldet VMXON geglückt und Gast schlägt |
| M6-2a ✅ | **Gast malt** (Serienbeweis): Postkasten-Schacht 5, Bild-Fenster als WB-RAM, Demo-Gast malt 8 Streifen, 72/72 Stichproben (2026-12-23) | Beweiszeile `Gast-Bild: 72/72 — der Gast malt` |
| M6-2b ✅ | **Compositor-Vollbildkarte** mit Hotkey zurück (§102): F12 (2026-12-23, Beweisstation bestanden) | Gast-Streifen am Screenshot-Pixel (Blau (10,10), Gelb (10,300)), Rückweg am Desktop-Gold (40,40) |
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
   `nadel 0x56`, `trieb 0x060061F2`, `zweit 0x2`, `ause 0x2B6FFB`,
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

### Die Gastzustands-Lehre (M6-1b(3), 2026-12-20, abgeschlossen 2026-12-23)

Unter KVM scheiterte der Gasteinlass mit einem **synthetischen**
Ausstieg Grund 33 (`INVALID_STATE`, Bit 31 = „Einlass fehlgeschlagen“) —
die Ausstiegs-Qualifikation trägt den Folgecode der Einlassprüfung
(`0` = Regelverstoß, `4` = VMCS-Verknüpfung). Sechs Regeln waren es,
die Ross' Füllplan verletzte, die ersten vier aus dem laufenden KVM-Code
(6.12.121) belegt, die letzten beiden durch Messung (Abtast-Matrix im
Gast) gefunden — sie stehen in keiner Wirtsprüfung, nur im Prozessor:

1. **PAE ist Pflicht — und PAE ist Bit 5.** `ia32e ⇒ CR4.PAE (0x20)`;
   Ross' Wunsch trug irrtümlich Bit 3 (= DE) — die CR4-Tafel lautet
   Bit 3 = DE, Bit 4 = PSE, Bit 5 = PAE, Bit 17 = PCIDE. KVM prüft
   `vmcs12->guest_cr4 & X86_CR4_PAE` und synthetisiert bei Fehlen
   Grund 33 mit Folge 0. Ross' `pruefe_eingang` prüft das jetzt.
2. **Gast-CR4 ist verhandelt, nicht frei:** KVMs synthetisierte
   CR4-Fixed-Bits (MSR 0x488/0x489) erlauben nur, was sein
   Guest-CPUID kennt — Ross prüft den Gast-CR4 gegen die **gemessene**
   Erlaubnis, nicht gegen Wunschlisten.
3. **Der Gast-TR darf nicht unbenutzbar sein.** KVMs `tr_valid`
   (vmx.c) verlangt im geschützten Modus Present, Typ 3 oder 11,
   TI-Bit klar — der Wirt-TR-Ausweg (UEFI lädt keinen TR) gilt für
   den Gast nicht: der Füllplan setzt jetzt Selektor 0x28 und
   Zugriffsbyte 0x8B (P, Typ 0xB). In Long Mode lädt der Prozessor
   den TR allein aus dem VMCS — ein GDT-Eintrag ist nicht nötig.
   Ross' Vorprüfung lehnt einen unbrauchbaren Gast-TR seither ab,
   bevor der Prozessor es tun kann.
4. **Auch der Wirt-TR ist Pflicht — und die Kodierung ist die halbe
   Miete, mit falscher Quelle die ganze.** `nested_vmx_check_host_state`
   (nested.c) verwirft `vmcs12->host_tr_selector == 0` als VMfailValid
   8; schreibt KVM den Feldwert zudem in vmcs02, verwirft die echte
   Hardware den Einlass mit INVALID_STATE (33, Folge 0). Ross' Füllplan
   schreibt den notfalls ersetzten Selektor (UEFI lädt den TR nie) seit
   je unter 0x0C0C — und das ist richtig: der 16-Bit-Wirt-Bereich endet
   beim TR 0x0C0C, **ein Wirt-LDTR existiert nicht**. Die Irrfahrt: ein
   Abgleich mit dem GAST-Bereich (080C = LDTR, 080E = TR) legte die
   Spiegelvermutung 0x0C0C = LDTR nahe, der "Fix" auf 0x0C0E schrieb auf
   eine reservierte Endung — KVM verwirft solche VMWRITEs still — der
   TR blieb 0 und VMLAUNCH brachte sauber Fehler 8. Lehre: Feldnamen
   nur gegen dieselbe Region in KVMs `vmx.h` prüfen (dort
   `HOST_TR_SELECTOR = 0x0c0c`), nie gegen analog benannte Nachbarn.
   `pruefe_eingang` verlangt derweil einen Nichtnull-Selektor mit
   klaren RPL/TI-Bits (`WirtTrFehlend`).
5. **Die zweite Hand braucht Bit 31 der ersten.** Die Sekundär-
    Steuerung (vmcs12-Feld 0x401E) gilt nur, wenn die Primärsteuerung
    Bit 31 („Activate secondary controls") setzt — Ross'
    `TRIEB_ZWEIT_AKTIV` saß auf Bit 25 (TSC-Offsetting). EPT und UG
    waren Blindgänger: KVMs `nested_cpu_has2` prüft zuerst Bit 31 und
    übersah die zweite Hand völlig. Fix: Bit 31, Zweitwert
    `ZWEIT_EPT|ZWEIT_UG` (0x82); Pflicht `ZweitOhneAktivierung` hält
    die Kopplung fest. Die Goldsetzung heißt seither
    `trieb 0x840061F2`, `zweit 0x82`.
6. **Reservierte Schranken — der Prozessor prüft still, KVM kopiert
    nur.** Die Abtast-Matrix (zehn Feldstufen im Gast, jede mit
    VMCS-Neuladen und Neu-Start) ließ Grund 33 Folge 0 überall
    bestehen; gefunden hat sie erst die Schranken: GDTR/IDTR-Schranke
    0xFFFF ist in IA-32e reserviert (`TafelSchrankeReserviert`), und
    die Gegenprobe mit einzeln auf 0xFFFFFFFF gehobenen Schranken traf
    **genau und nur die Gast-TSS-Schranke** — die sieben anderen
    Segmenteschranken waren bei 0xFFFFFFFF harmlos. KVMs
    `prepare_vmcs02_rare` kopiert alle Schranken unbedingt in vmcs02;
    keine Wirtsprüfung kennt diese Regeln, nur der Einlass. Der Füll-
    plan schreibt seither 0xFFFF für alle Gast-Segmenteschranken
    (`TrGrenzeReserviert` sichert die TR-Schranke ab) — der reine
    64-Bit-Gast wertet Schranken ohnehin nicht aus. Hygiene gleich mit:
    die GAST-PDPTR-Felder (0x280A–0x2810) werden jetzt auf 0 gestellt,
    damit nie VMCLEAR-hartes 0xFFFF…FF durch die unbedingte Kopie in
    vmcs02 landet (sie waren nicht der Giftträger, gehören aber
    geführt).

**Beweis M6-1b(3) (2026-12-23, devki unter KVM 6.12.121):**
`Ross meldet Anlauf: Kenn 0 roh 0x34 Grund 0x34 Folge 0x0 Beweis 1` —
`Ross meldet Gast-Schlag: Takt 0 -> 554729827 — der Herzschlag wuchs
ueber zwei Ausstaege.` Der Demo-Gast läuft unter echtem VMLAUNCH, der
Vorwegnahme-Timer (Grund 52) hebt je Ausstieg den Takt im Postkasten;
Protokoll `.tmp/ross/m6/v612/serial-matrix.log`. Damit ist M6-1b
abgeschlossen: VMXON/VMXOFF, VMCS gefüllt, VMLAUNCH bewiesen,
Gast-Herzschlag auf der Konsole.

## M6-2 — Festlegung der Gast-Vollbild-Naht (2026-12-23)

Der Beweis zerlegt sich in zwei Stufen, jede mit eigenem Beleg:

**M6-2a — Der Gast malt (Serienbeweis).** Der Postkasten-Vertrag
  (`rosshyp/src/post.rs`) wächst um die Schacht 5 `GASTBILD`
  (Offset 40): der **Wirt** schreibt vor dem Einlass die GPA des
  Bild-Fensters hinein, der Guest liest `mov r10, [rsi+40]`
  (`4C 8B 56 28`) — die einzige Art, wie der Gast erfährt, wohin er
  malt (kein Gerät, kein CPUID-Trick; §23 V7: nur Fenster, die Ross
  ihm zeigt).
  * Das Bild-Fenster: **freie WB-RAM-Stufe vier MiB über dem
    Postkasten-Fenster** (`BILD_ABSTAND`), 320 Seiten (1,25 MiB) für
    **640×512 px, 32 Bit BGRA**. Kein neues UC-Blatt nötig: die
    Gast-Tafel spiegelt den Raum ohnehin identisch und die EPT gibt
    RAM unter `RAM_BIS` frei — UC braucht nur der Postkasten.
    `ruestzeug_holen` sucht Fenster + Bild als **Paar**: nur wer
    beide Stufen frei vorfindet, wird genommen.
  * Der Gast (`scripts/mkguest.py`, Zweitbau, 256 Byte) malt 8
    Querstreifen à 64 Zeilen; jede Bandfarbe steht als Immediate im
    Code (`mov edx, Farbe`), die Palette am Blobende ist datenloser
    Echtheitsblock (8 BGRA-Worte = `rosshyp::post::PALETTE`, den der
    Wirt gegen seine eigene prüft). Schreibzeiger ist R10
    (`mov [r10],edx`, `41 89 12`). Danach Herzschlag-Schleife wie
    bisher (Takt in Schacht 4) — die Postkarte bleibt der erste
    Beweis, das Bild der zweite.
  * Der Wirt prüft nach VMXOFF 3 Zeilen × 3 Spalten × 8 Streifen
    (72 Stichproben) gegen die Palette und meldet
    `Gast-Bild: 72/72 Probe-Pixel wie die Palette — der Gast malt.`
    Nur bei vollen 72 gilt das Bild als bewiesen und die GPA wird in
    `GAST_BILD` für M6-2b hinterlegt. Dazu zählt er den
    Kanarienstein 0xCAFEB0BA aus (vor dem Einlass über das ganze
    Bild gelegt): `Bildzaehlung: Kanarie 0` beweist lückenlose
    Malerei, kein Stückwerk.
  * Plausibilität des Bilds vor dem Einlass: strukturell statt auf
    feste Länge — mindestens 64 Byte, höchstens 8192 (das Gast-Blatt
    sind zwei Seiten; ein größeres Bild würde die Gast-Tafel
    überschreiben), vielteilig, Einstieg `48 89 FE`
    (`mov rsi, rdi`), Fenster-Lesezug `4C 8B 56 28` und
    Bildschreibzug `41 89 12` im Code, das unerreichte `F4` zuletzt
    im Code, letzte 32 Byte == Palette.

**Beweis M6-2a (2026-12-23, devki unter KVM 6.12.121):**
`Ross meldet Bildzaehlung: Kanarie 0 Blau 40960 Weiss 40960 Schwarz
40960` und `Ross meldet Gast-Bild: 72/72 Probe-Pixel wie die Palette —
der Gast malt.` Protokoll: `.tmp/ross/m6/v612/beweis-m6-2a.log`.
Zwei Lehren aus der Fehlersuche, beide festgehalten:
1. **Nested-KVM-#GP(0):** wiederholte `mov`-Ladezugriffe aus einer
   Schleife auf eine kanonische Gast-Adresse sterben auf dem
   verschachtelten Testwirt (L0-Emulations-Quirk) — nach SDM dürfte
   ein mov von kanonischer Adresse im 64-Bit-Modus kein #GP erzeugen.
   Ausweg: Farben als Immediate, Palette datenlos. Kein Produkt-
   Mangel, keine Anforderung angehängt.
2. **Ross-Orakel (`ross-orakel`):** Zweitbau als Host-Crate —
   core-only-Decoder des Instruktions-Untersatzes, symbolischer
   Gast-Durchläufer, Einlass-Prüfer (VMCS-Entry-Checktafel, Handbuch
   3C Anhang C). Es sagte den 72/72-Beweis vor dem ersten Boot
   vorher (`echter_blob_malt_das_ganze_Bild`: 327680 Wörter,
   lückenlos, Herzschleife) und prüft jede Blob-Änderung ohne
   Boot-Lauf. Die Fehlersuche-Sonden (Brotkrumen-Leiter,
   Ausstiegs-Spur, RIP-Bytes, Idt-Zeile) sind nach dem Beweis auf
   den sauberen Produkt-Blob zurückgebaut; nur die Ausnahme-Meldung
   (Vektor, Fehlercode, Gast-RIP) bleibt dem Haelter als Produkt-
   selbstdiagnose.

**M6-2b — Der Compositor zeigt (Pixelbeweis).** Nach dem Desktop
 trägt derKernel das Gast-Bild als **Vollbildkarte** auf den
 ersten Kopf (§102: bildschirmfüllend), ein Hotkey kehrt zum Desktop
 zurück. Beweis wie beim Zweitkopf: Screenshot-Pixelprobe —
 Streifenfarbe an (10,10) und (10,300), nach dem Hotkey wieder
 Desktop-Pixel. Das Bild wird **kopiert**, bevor es zeigt: die
 Vollbildkarte liest das Gast-Fenster genau einmal aus (der Gast
 kann nach VMXOFF nicht mehr schreiben — die Root ist zu), und
 der Weg ist derselbe wie bei Filmkarte und Zweitkopf.

**Der Hotkey ist F12, nicht Strg (Fund, 2026-12-23, ehrlich benannt).**
 Die erste Festlegung nannte die rechte Strg-Taste. Ein Sonde-Lauf mit
 jeder Kandidatentaste über `sendkey → ReadKeyStroke` zeigte: diese
 UEFI-Schnittstelle liefert **Modifikatoren (Strg/Shift/Alt) und Menü
 gar nicht** — nur druckbare Zeichen und echte Sondertasten (F1–F12,
 Pfeile, Insert, Delete, Home, End, PgUp, PgDn, Pause). Der Treiber kann
 nicht liefern, was die Schnittstelle nicht meldet. Also ist der Hotkey
 **F12** (UEFI-Scan `0x0016`, die Vollbild-Verlass-Konvention). Die
 Strg-Codes (`0xE01D` rechts, `0x1D` links) bleiben zusätzlich accepted,
 damit auf echter Hardware, die sie liefert, der Hotkey sofort wirkt.
 Welche Taste wirklich ankam, meldet die Serie ehrlich (im Beweis:
 `Hotkey-Scan 0x0016`).

**Beweislauf (2026-12-23, Beweisstation bestanden).** Eine externe
 Pixel-Lesonnde (nicht der Wunschpuffer) prüft drei Screenshots:
 vorher Desktop-Gold bei (40,40) `224,176,48`; nach F12 Gast-Streifen
 (10,10) `0,0,255` (Blau) und (10,300) `255,255,0` (Gelb); nach zweitem
 F12 wieder Desktop-Gold bei (40,40). Protokoll:
 `.tmp/ross/m6/v612/serial-m62b.log`, Kette: `boot-m62b.sh`.

Grenze, ehrlich benannt: ein Windows-/Linux-Gast mit eigenem
Grafiktreiber ist Antrag (§22 Ersetzung 3); die Naht — Gast malt
ins Fenster, Ross zeigt es, Hotkey zurück — ist dieselbe.

## M6-3 — Festlegung des Gast-Tonwegs (2026-12-24)

Erst die Festlegung, dann der Code (§13, Muster M6-1/M6-2). Ross baut
dem Gast ein **virtio-Sound-Gerät** — Nachbau nach der virtio-1.0-Norm
(modern, kein Legacy), kein QEMU-Halten: der Gast sieht exakt das Gerät,
das `rosshyp` beschreibt. Kein Interrupt, kein MSI: **Ross arbeitet jede
Queue synchron im PIO-Ausstieg ab**, ehe die `out`-Anweisung des Gastes
zurückkehrt; der Gast treibt die benutzte Liste durch Lesen an (gleicher
Kern, gleiche Kernebene — Kohärenz ohne Fintel).

**Gerät und Adressen (Vertrag zwischen Ross, Gerät und Gast-Treiber):**

- PCI: Slot **11**, Funktion 0, Bus 0. Vendor `0x1AF4`, Device `0x1059`
  (virtio-sound, non-transitional), Header-Typ 0, Capability-Zeiger 0x34.
- Ross fängt **`0xCF8`/`0xCFC`–`0xCFF`** ab (IO-Bitmap-Bit) und
  beantwortet Konfigurationslesungen nur für Slot 11; jedes andere Ziel
  liest `0xFF`, Schreibungen (BAR) werden gemerkt, wirken nicht.
- Capability-Kette bei 0x40 (alle auf **BAR 4**, Typ IO): Common
  (`cfg_type 1`) Offset `0x0000` Länge `0x100`, Notify (`cfg_type 2`)
  Offset `0x0100` Länge `0x100` Multiplikator `4`, Device (`cfg_type 4`)
  Offset `0x0200` Länge `0x40`; kein ISR-Cap (keine Interrupte). Der
  Gast läuft die Kette und entnimmt ihr Basis und Multiplikator — er
  rät keine einzige Lage.
- IO-Basis: Ross legt die BAR-IO-Welt auf **`0x6000`** — Common
  `0x6000`, Notify `0x6100`, Device-Cfg `0x6200`. Ross fängt das ganze
  Tor `0x6000`–`0x623F` ab; Basis und Slot kennt der Gast aus dieser
  Festlegung, alles Weitere aus der Cap-Kette (Schacht 5 nennt wie beim
  Bild nichts Neues).
- Device-Config (3×`u32` little endian): `jacks=1`, `streams=1`,
  `chmaps=1`. Common-Cfg im Norm-Layout (§4.1.4.3 virtio 1.x):
  `device_feature_select`(0x00), `device_feature`(0x04, read-only, Wert
  `0`), `driver_feature_select`(0x08), `driver_feature`(0x0C),
  `num_queues`(0x12 `=2`), `device_status`(0x14 u8),
  `config_generation`(0x15),
  `queue_select`(0x16 u16), `queue_size`(0x18, Höchstwert 8),
  `queue_enable`(0x1C), `queue_notify_off`(0x1E, read-only: Queue 0→0,
  Queue 1→1), `queue_desc/driver/device`(0x20/0x28/0x30, `u64`).

**Queue-Subset:** `num_queues = 2` — Queue 0 **controlq**, Queue 1
**txq**, Split-Ring, Größe ≤ 8. Ross versteht als Steuerbefehle
`VIRTIO_SND_R_PCM_SET_PARAMS` (`0x0101`, 36 B Anfrage) und
`VIRTIO_SND_R_PCM_START` (`0x0104`, 8 B Anfrage); in den schreibbaren
Antwort-Descriptor schreibt er 12 B (`code`-Echo, `status.code`,
`reason`) und meldet `len = 12`. Als Ton: `virtio_snd_pcm_tx` = Kopf 12 B
(`stream_id/period_id/buffer_id`,
lesbar) + PCM-Daten (lesbar, `i16` mono) + Status 4 B (schreibbar,
`latency_bytes=0`). Jede Anfrage endet in einem Eintrag der benutzten
Liste (`len` = geschriebene Bytes). Die Antwort echopt den Anfrage-Code
und trägt `status.code`: `VIRTIO_SND_S_OK` (`0`) im Regelfall,
`VIRTIO_SND_S_NOT_SUPP` (`2`) für fremde Steuer-Codes,
`VIRTIO_SND_S_BAD_MSG` (`1`) für unlesbare Ringe — nichts versinkt
still.

**Gast-Seite (`scripts/mkguest.py`):** nach dem Malen (M6-2 bleibt
unberührt) läuft der Ton-Takt — **geradlinig, ohne Schleife** (ein
bedingter Zweig auf einen ungelesenen `in`-Wert wäre ein
UnbestimmterZweig im Orakel; das Gerät arbeitet synchron, ein Warten
wäre leeres Pollen): PCI-Identität über CF8/CFC prüfen, Cap-Kette
laufen (Common-/Notify-Basis aus den Capabilities lesen, Wortfürung per
`bswap`), Geräte-Status-Handschalter (0 → ACK → DRIVER →
Features lesen/schreiben → FEATURES_OK → DRIVER_OK), beide Queues
eintragen und aktivieren, `SET_PARAMS` (Normzahlen: Format `5`=S16,
Rate `8`=48000, 1 Kanal), `START`, dann **ein**
TX-Brief: Kopf + **9600 Proben** (440 Hz Sinus, 48 kHz, 16 Bit, mono =
200 ms, als Worttabelle im Blob) + Status; die benutzte Liste wird
**einmal** dreifach abgelesen (`in` von `queue_device` liefert die
niedere Adresse-Hälfte, dann `mov edi,[rsi+24]`; `mov eax,[rdi+2]` =
`used.idx`, `[rdi+4]` = `id`, `[rdi+8]` = `len`), jede Beobachtung legt
Ross in einen **Postkasten-Schacht** (6: Ton-Kennung, 7: Steuer-Antwort,
8: TX-Antwort, 9: Status-Wort der letzten Antwort, 10: used-Finger —
Wort = `idx | id<<16 | len<<48`), Herzschlag weiterschlagen, `hlt`.
Beobachtungen sind Nebenbefund, kein Kontrollfluss.
Die Tontabelle allein misst 19200 Byte (200 ms × 48000 × 2 B), Code und
Ringe kommen dazu — der Blob ist eine volle **32-KiB-Datei** (8 Seiten,
Kappontergrenze `0x8000`; vier Seiten mit `0x4000` fassten den 200-ms-
Ton nicht). Layout: Code bis `0x800`, Palette bei `0x800`, Tontabelle
bei `0x1000` (endet `0x5B00`), Ringe und Briefpuffer `0x5C00`–`0x6243`,
Rest Nullen. **Kein `call 0`/`pop` mehr** — der Blob wird nicht mehr
identitätsgemappt ausgeführt, sondern über den Fenster-Zeiger im
RSI-Zustellreg adressiert (`mov edi, [rsi+ab]`; Schacht 3 = Offset 24
dient als flüchtiger Kratzraum). Der Orakel-Decoder gilt `0x66`-Präfixe
nicht an, darum fasst der Gast je zwei 16-Bit-Ringfelder zu **einem**
32-Bit-Schrieb zusammen; alle Speicherformen sind ebenerdige
ModRM-Formen mit Disp8 (`8B 7E ab` / `89 07`), ohne `0x66`/`0x67`.

**Ross-Seite:** `ross_vm_ausstieg` behandelt Grund **30 (Instruction
I/O)** neu: Port = Qualifikation Bits 31:16, Größe = Bits 2:0 `+1`,
Richtung = Bit 3 (Wortplan nach Linux `handle_io`, verifiziert gegen
`arch/x86/kvm/vmx/vmx.c`). **Lehre der Nachprüfung:** es gibt *kein*
VMCS-Feld für das Gast-RAX — die 64-Bit-Gast-Felder enden mit RSP/RIP/
RFLAGS (vollständiges `enum vmcs_field` in `asm/vmx.h`); beim Ausstieg
steht der Gast-RAX noch im **physischen** Register, weil der Ausstieg
die Common Registers nicht antastet. Darum sichert das Trampolin RAX
vor dem Handler-Ruf in eine Arbeitszelle und stellt sie nach dem
Rückweg zurück — der Handler liest das Ausgabewort dort und schreibt
das Lesewort dort hin (Größen-merge: 8/16-Bit-Zugriffe lassen die
höheren Bits stehen). Weiter: `GAST_ANWEISUNG` += neues Feld
`AUSE_BEFEHLESLAENGE` 0x0000_440c (`VM_EXIT_INSTRUCTION_LEN`); das
bisherige `EIN_BEFEHLESLAENGE` (0x401a) ist die *Einlass*-länge und
hier die falsche Hand. Kein Decoder, weil der Gast selbstgeschrieben
ist; String-/REP-Zugriffe (Bit 4 der Qualifikation): anhalten,
benennen. Das Geräte-Modell wohnt in `rosshyp` (no_std, `forbid`
unsafe — Speicherzugriffe über ein `Speicher`-Merkmal; der Wirt legt eine
1:1-Zeiger-Implementierung bei, die Host-Tests einen `Vec`-RAM).
Unbekannte Ports: Anhalt mit Portzahl im Laufblock.

**Wiedergabe und Beweis:** der empfangene PCM-Strom liegt nach dem
Gastlauf im Wirt-Puffer. Ross dockt eine Spur an den Mischer
(`audio`-Port, Allowliste §22 — derselbe Weg wie `ton.wav` seit M2),
füttert die Proben mono→stereo ein und pumpt bis zum Verzehrsnachweis:
Beweiszeile `Ross meldet Gast-Ton: … verzehrt, LPIB …`. Zweiter,
externer Beweis: QEMU läuft mit `-device intel-hda
-device hda-duplex,audiodev=w0 -audiodev
wav,id=w0,out.filename=probe.wav`; eine Python-Lesonnde zählt im wav
die Nulldurchgänge und verlangt einen 440-Hz-Anteil (Periode ~109
Samples bei 48 kHz) über mindestens 100 ms — der Gast-Ton ist dann
nachweislich durch den HDA-DMA geflossen. (Kette: `boot-m63.sh`.)

## M6-4 — Festlegung der Update-Zustellung (2026-12-20, vom Autor genehmigt)

Was das Cloud-Modul später können soll: **Updates von einem separaten
Server aufs Gerät**. Die Zustellung ist entschieden — nicht NFS/SMB,
nicht FTP, sondern **HTTP über TCP (rossnets eigener Stapel)**.

- **Das Manifest ist der Kern.** Auf dem Server liegt ein Manifest, das
  jede auslieferbare Datei mit ihrer Version nennt. Der Client muss die
  Bibliothek nicht durchstöbern. Ablauf eines Update-Laufs: Manifest
  laden → lokal gegen die installierten Versionen abgleichen → nur die
  Dateien mit Versionsunterschied laden (`GET` mit `Range`, absturz-
  sicher fortsetzbar) → mit den bestehenden Signaturen und Prüfsummen
  verifizieren und anwenden (M4-Bahn: A/B-Slot, Versuch, Rückfall — die
  wechselt nur die Quelle, nicht die Mechanik).
- **Der Server erzeugt das Manifest per stündlichem Cron** (ein Bau-
  skript in `scripts/`). Das Manifest wird selbst signiert — sonst
  trickst ein unterschobenes Manifest den Client zum Herunterladen.
- **Protokollwahl:** HTTP/1.1 genügt (die Signatur trägt das Ver-
  trauen, nicht der Kanal); HTTPS später als Option, kein Kriterium.
  **FTP abgelehnt:** zwei Verbindungen, kein brauchbares Fortsetzen,
  TLS umständlich — und kein Vorteil gegen HTTP. Als **Rettungspfad
  dient TFTP über UDP** (seit M3-4 bewiesen): ein kaputter Slot zieht
  sich damit sein Paket im LAN selbst.
- **Vorarbeit in M6-4:** rossnet bekommt **TCP** (herausgefunden ist
  bisher nur UDP) — HTTP braucht es, es gehört in den M6-4-Umfang.

### Zwei Update-Klassen (2026-12-23, vom Autor festgelegt)

**Systemdateien können nur nach einem Neustart installiert werden;
Programme und Spiele im Userspace werden während des Betriebs
aktualisiert.** Ein Spiel-Update darf niemals einen Neustart verlangen.
Das teilt die Zustellung in zwei Klassen:

- **Systemklasse** (Kernel, Treiber, EFI-Programme): Anwendung wie
  gehabt über die M4-Mechanik — A/B-Slot, Versuch, Rückfall; die neue
  Fassung tritt mit dem nächsten Boot an. Das Manifest nennt sie als
  Slot-Inhalt.
- **Userspace-Klasse** (Programme, Spiele, ihre Daten): Update im
  laufenden Betrieb. Die Mechanik ist der **atomare Austausch**: Die
  neue Fassung wird als neue Datei geschrieben und per `rename` an den
  alten Pfad gesetzt — das laufende Programm bleibt an der alten
  Datei geöffnet und läuft unverdrossen weiter, der nächste Start des
  Programms bekommt die neue Fassung. Auf btrfs ist das der
  naturgegeben leichte Weg (Copy-on-Write, kein Teil-Schreiben). Das
  Manifest führt die Klasse je Datei, damit der Client weiß, was wann
  wirkt.
- **Rückfall für Userspace** ist dieselbe Münze: die alte Fassung
  bleibt als Vorversion greifbar (Snapshot oder Versionspfad), der
  Rückfall ist wieder nur ein `rename` — ohne Neustart.

## Beweismittel-Form

Wie seit M4: jedes Paket bekommt (1) Host-Goldproben gegen nachgebaute
Geräte-/Register-Treue, (2) eine Beweiszeile im Volltrieb-Protokoll,
(3) wo immer möglich das Pixel am Screenshot. Ein Volltrieb gilt nur mit
allen Ankern der `>>> M0 ERFOLG`-Bedingung.
