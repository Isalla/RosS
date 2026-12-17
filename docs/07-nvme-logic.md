# M2-9/M2-10: NVMe — Treiberlogik `rossnvme` und Andock im Kernel

Spec §7 verlangt NVMe-Pflege (TRIM) und §13 den Gerätetreiber. Wie bei
`rossblk`→Kernel-Discs zerlegt Ross das Problem: **zuerst die reine
no_std-Logik** (Crate `rossnvme`, 20 Tests), **dann die Andockung** (seit
M2-10 im Kernel, Abnahme `scripts/boot-qemu.sh` mit `-device nvme`).
Der Treiber kennt kein PCIe, keinen Allocator, keine Interrupts: Er
arbeitet auf einer schmalen Naht `Geraet` (fünf Methoden) und ist damit
gegen einen Skript-Mock vollständig prüfbar.

## Die Naht `Geraet`

```rust
pub trait Geraet {
    fn reg_lesen(&mut self, off: u32) -> u32;        // 32-Bit-Registerfenster
    fn reg_schreiben(&mut self, off: u32, wert: u32);
    fn phys_lesen(&mut self, adr: u64, ziel: &mut [u8]);   // Pufferseiten
    fn phys_schreiben(&mut self, adr: u64, quelle: &[u8]);
    fn seite_allozieren(&mut self) -> Result<u64, Fehler>; // seiten-ausgerichtet
}
```

Der Kernel liefert später MMIO-Zugriffe und Seitenausgabe; der Mock liefert
beides aus einem 16-MiB-Rahmen. Verträge: `seite_allozieren` liefert
**nullgefuellte** Seiten (der Phasen-Zähler der Completion-Ringe setzt Null
voraus — UEFI garantiert das nicht, der Kernel-Nullteiler schon).
Verkehrte Welten (Treiber zeigt aus dem Rahmen) panicen im Mock — Adressirrwitz bleibt nicht unbemerkt.

## Die Tore (bewusste Grenzen, keine Überraschungen)

Ein Start scheitert benannt (`Fehler`), nie still, wenn der Controller
außerhalb dieser Linien liegt:

- **Befehlssatz:** nur NVM I/O Command Set — CAP.CSS ist Bits 37:36
  (NVM-Wert 1, also Hi-Bit 5), nicht Bit 0. Sonst `KeinNvmCss`.
- **Seitengröße:** CAP.MPSMIN (Bits 51:48) muss 0 sein (4 KiB), sonst
  `SeiteNichtVierKiB`; CC.MPS wird fest 0 geschrieben.
- **Eintragungsgrößen:** 64-B-SQEs und 16-B-CQEs (CC.IOSQES=6, CC.IOCQES=4)
  werden per Identify-Controller erzwungen; Widerspruch ist `IdentSchema`.
- **Adressierung:** nur PRP (kein SGL). PRP-Liste passt in genau eine Seite
  → harte Obergrenze `max_seiten = seite/8 + 1` Seiten pro Transfer.
- **Formate:** nur LBADS 9 (512 B) und 12 (4 KiB), keine Metadaten (MS=0),
  kein Protection-Modus (DPS=0). Sonst `FormatAbgewiesen { lbads, ms, dps }`;
  NSZE/NCAP=0 ist `KapazitaetNull`.
- **Transfergrößen:** der kleinste von drei Deckeln gewinnt — MDTS
  (`1 << (12 + MDTS)` Bytes, MPSMIN=0), PRP-Vermoegen und das 12-Bit-NLB-
  Feld. Überschreitung: `TransferZuGross { blocks, max }` vor dem Kommando.
- **Poll-Schleifen:** jede Warteschleife (CSTS.RDY, CQE-Eintreffen) hat ein
  Schritt-Budget (`MAX_POLL_SCHRITTE`); Überschreitung meldet
  `Zeitueberschreitung(wo)`, CSTS.CFS meldet `ControllerVersagt`. Eine tote
  Scheibe erzeugt keinen Hängesystemlauf.
- **Reihenfolge:** Zurücksetzen (CC.EN=0, RDY=0 abwarten) → Veraltungsqueue
  konfigurieren (AQA/ASQ/ACQ, nur bei EN=0 erlaubt) → Einschalten (CC.EN,
  RDY abwarten) → Identify Controller → Identify Namespace + Format-Tore →
  Set Features (Number of Queues) → Create IO CQ **vor** Create IO SQ.
  IO-Kommandos vor `io_erzeugen` sind `IoNichtInitialisiert`, IO vor
  Namespace-Prüfung `KeinNamespace`.

## Betriebsmodell

Ein Kommando in flight, synchron: SQ-Eintrag bauen (64 B, `kommando::Sqe::
bauen`), Schwanz-Tür klopfen, CQ-Kopf ablesen, Phasen-Bit vergleichen (Ring
kennt einen Phase-Umschalter pro Umlauf), CID gegen die gesendete prüfen
(`CidFremd`), Statusfeld deuten (SCT/SC/DNR → `Fehler::Status`). Flush ist
ein **NVM**-Kommando auf der IO-Queue, nicht Admin. TRIM (`bereiche_
verwerfen`) sendet Dataset Management mit AD-Bit (CDW11 Bit 2) und 16-Byte-
Ranges exakt nach `nvme.h`: cattr@0, nlb@4, slba@8 — CDW10 = Anzahl-1.

Doorbell-Adressen rechnet `Cap::tueren_offset` aus CAP.DSTRD
(`0x1000 + (2y + {0 fuer SQ, 1 fuer CQ}) · (4 << DSTRD)`); der Mock fährt
eine Variante mit DSTRD=3 (Schritt 32) durch denselben Test.

## Der Skript-Mock als Zweit-Implementierung — mit ehrlicher Grenze

`tests/mockbetrieb.rs` (~820 Zeilen) ist ein eigenständiger NVMe-Controller:
er packt CQEs selbst, schaltet Phasen selbst, sammelt PRP-Listen selbst.
Trifft sich der Rust-Treiber mit ihm bis aufs Byte (Medium-Muster
`(i*7+13)%251` über 32 MiB), stimmen Treiber und Mock überein — **nicht
mehr**. Elf Controller-Varianten erzwingen die Fehlerpfade: RDY bleibt aus,
CFS brennt, CSS ohne NVM, DSTRD=3, 16-KiB-Format, Metadaten-Format,
Schutz-Modus, NSZE=0, falsches SQES-Schema, knappe Queues (bewilligt 4 →
erzwingt Ringumläufe mit Phasenwechsel), plus der gesunde Pfad.

Die Blechfeuerprobe (M2-10) hat die Grenze schonungslos gezeigt: Der Mock
war nicht aus Konstanten des Treibers kopiert, aber aus denselben
*Annahmen* seines Autors. Sieben Specspiegel-Fehler (Register-Offset,
CAP-Bits, Phasenbit-Lage, PRP1-Offset, LBAF-Lage, Create-Felder,
Set-Features-Feld) waren damit für jede Host-Prüfung unsichtbar und brannten
erst auf echtem Silizium auf. Lehre: **Unabhängig ausgezählte Quellen sind der
Standard** — für dieses Crate QEMU `hw/nvme` (`ctrl.c`, `include/block/
nvme.h`), Linux `include/linux/nvme.h` und EDK2 `NvmExpressDriver`; der Mock
bewohnt danach dasselbe verifizierte Lager, beweist aber nichts Neues mehr.

## Blechfunde M2-10: die sieben Specspiegel-Korrekturen

Alle sieben saßen im Treiber ODER beiden (Mock) — Host-Tests waren grün, QEMU
verwarf still. Jede Zahl sitzt jetzt gegen Spec/NVM-Express 1.4c, QEMU-Meister
und Linux verifiziert im Code kommentiert:

1. **CSTS-Offset 0x1C**, nicht 0x18 (Fig. 84: CAP 0x00/0x04, VS 0x08,
   INTMS 0x0C, INTMC 0x10, CC 0x14, CSTS 0x1C, NSSR 0x20, AQA 0x24,
   ASQ 0x28/0x2C, ACQ 0x30/0x34).
2. **CAP-Bits** (Fig. 85): TO 31:24, MPSMAX 55:52, MPSMIN 51:48,
   DSTRD 35:32, CSS 37:36 (NVM = Wert 1 = Hi-Bit 5), CSS-Test formerly auf
   Hi-Bit 8, MPS um vier Bits nach rechts — beide berichtigt.
3. **CQE-Phase ist DW3 Bit 16**, also innerhalb des 16-Bit-Statuswortes
   **Bit 0** (`PHASE_BIT = 1`); der Statuscode steht eine Stufe höher,
   Ross schiebt ihn jetzt mit `statusfeld() = status >> 1` herüber
   (QEMU: `cpu_to_le16((req->status << 1) | phase)`).
4. **SQE-PRP1 sitzt bei Bytes 24..32** (DW6/7), bei 16..23 sitzt MPTR —
   Ross lieferte den Puffer im Metadata-Zeiger ab, der Controller sah
   PRP1=0 und schrieb Identify-Daten auf Guestspeicher Adresse 0.
5. **id-ctrl-Fenster:** SN Bytes 4..24 (20 B), MN 24..64 (40 B); NN
   516..520, SQES 512, MDTS 77.
6. **id-ns LBAF-Tabelle ab Byte 128** (NVMe-Base-2.x-Lage, QEMU/Linux/EDK2
   einig; je Eintrag 4 B: MS 128/129, LBADS 130), FLBAS Byte 26, DPS
   Byte 29. Die früheren 124/176 sind beide tot.
7. **Queue-Anlagefelder:** Create CQ/SQ — QID = CDW10 Bits 15:0, QSIZE
   Bits 27:16 (0-basiert); CDW11 CQ = PC|IEN|IV(31:16), CDW11 SQ =
   PC|QPRIO|CQID(31:16). **CQES/SQES gehören ausschließlich in CC** — nie
   in DW11. Und Set Features „Number of Queues“ trägt das Ansinnen in
   **CDW11** (NCQR 15:0, NSQR 31:16, 0-basiert), nicht in CDW10; die
   Antwort kommt in CQE DW0.

## Wo die Stücke sich treffen

- **M2-10 (Andockung, erledigt):** `mod nvme` im Kernel sucht die
  NVMe-PCI-Funktion (Class 0108.02) über die handgeschriebene PciIo-Roh-
  bindung (PI-Spec, feldweise gegen EDK2 edk2-stable2025.02 verifiziert —
  das `uefi`-Crate 0.30 hat kein PciIo), schaltet BAR0/Bus-Master über
  `Attributes`, dockt `rossnvme` an und meldet die Scheibe als
  read-only-`BlockDevice` bei `rossblk` an; die Partitionstafel wird über
  den eigenen IO-Pfad gelesen. Abnahme: `scripts/boot-qemu.sh` mit
  `-device nvme` (beide NVMe-Greps im Verdict).
  Bewusste Tore: identisches Mapping bis ExitBootServices (keine eigenen
  Seitentabellen vor M5), kein vIOMMU im Abnahmefall, Rückfall
  `GetProtocol`, wenn Ovmf-NvmExpressDxe die Funktion belegt — und der
  Treiber-Reset übernimmt den firmware-initialisierten Controller.
  Das TRIM-Range-Layout (cattr@0/nlb@4/slba@8, 16 B) ist gegen QEMU-
  `nvme.h` und Linux `nvme_dsm_range` bestätigt.
- **§7-TRIM:** `bereiche_verwerfen` ist die einzige Schreibart außer dem
  Dateisystem selbst; der Scratch-Ordner (M2-6) kann sie nach dem Löschen
  füttern.
- **Schreibpfad (M2-12, erledigt):** `schreibeblocke` ist seit M2-9
  mock-geprüft; M2-12 bewies ihn auf echtem Blech — `NvmePlatte`
  implementiert `write_blocks` über denselben Prallpuffer-Weg wie das Lesen
  und die Boot-Feuerprobe schreibt und liest 4 KiB Muster durch die
  Scratch-Partition zurück (`Schreibpfad OK`, Abnahme-Grep). Ross schreibt
  damit über den eigenen Treiber, nicht über die Firmware — Voraussetzung
  der §8-Update-Bahn (M2-13: Ziel ist nur der inaktive Slot, nie die
  laufende Root).
- **Btrfs-Root (M2-11, erledigt):** mountet über `BlockDevice`, gleichgültig
  ob die Bytes von Firmware, virtio oder NVMe kommen — bewiesen auf allen
  drei Pfaden in einem Boot.
- **A/B-Bahn auf eigenem Ring (M2-13, erledigt):** der Schreibpfad trägt jetzt
  die §8-Update-Bahn — der Kernel legt das geprüfte Depot-Paket (Prüfsumme →
  Signatur → Struktur → Anti-Rollback, in dieser Reihenfolge) über denselben
  Prallpuffer-Ring auf den inaktiven Slot, liest es ganz zurück und vergleicht
  byteweise, ehe er den Boot-Zustand vormerkt (`rossblk::zustand`, ein LBA,
  Rücklese-Bestätigung). Ziel ist, grundgesetzlich, nur der inaktive Slot; die
  laufende Root bleibt read-only. Abnahme im Dreifachstart desselben Mediums
  (`boot-qemu.sh`): Anlegen → Bestätigen → Rückfall bei hostseitig
  injizierter Fehlerlage.

## Tests

`cargo test -p rossnvme` — 20: 8 Unit (CAP-Zerlegung nach Fig. 85,
Türen-Offsets bei DSTRD 0/3, SQE/CQE-Rundreise, PRP-Plan 1/2/Liste mit
Versatz, MDTS-Deckel) und 12 Mock-Betrieb (Identifikation Feld für Feld,
Reads über Seiten-/Prp2-/Listengrenze bis 64 KiB mit Versatz,
Schreiben-Wiederlesehen durchs Medium, TRIM auf Null, LBA-/MDTS-/
Ausrichtungs-/Kapazitätsgrenzen benannt, vier Formatabweisungen,
muellige/tote Controller, DSTRD=3, knappe Queues mit Ringumlauf, IO ohne
Queues verboten). Clippy clean; das Crate compiliert zusätzlich sauber auf
`x86_64-unknown-uefi` (reines `no_std` + `alloc`).
