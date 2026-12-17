# M2-9: NVMe — die reine Treiberlogik `rossnvme`

Spec §7 verlangt NVMe-Pflege (TRIM) und §13 den Gerätetreiber. Wie bei
`rossblk`→Kernel-Discs zerlegt Ross das Problem: **zuerst die reine
no_std-Logik** (dieses Crate, 20 Tests), **dann die Andockung** (PCI-
Enumeration + MMIO im Kernel, QEMU `-device nvme` als Abnahme — M2-10).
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
beides aus einem 16-MiB-Rahmen. Verkehrte Welten (Treiber zeigt aus dem
Rahmen) panicen im Mock — Adressirrwitz bleibt nicht unbemerkt.

## Die Tore (bewusste Grenzen, keine Überraschungen)

Ein Start scheitert benannt (`Fehler`), nie still, wenn der Controller
außerhalb dieser Linien liegt:

- **Befehlssatz:** nur NVM I/O Command Set (CAP.CSS Bit 0). Sonst
  `KeinNvmCss`.
- **Seitengröße:** MPSMIN muss 0 sein (4 KiB), sonst `SeiteNichtVierKiB`;
  CC.MPS wird fest 0 geschrieben.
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
- **Reihenfolge:** Einschalten (CC.EN, RDY abwarten) → Admin-Queue (AQA/ASQ/
  ACQ) → Identify Controller → Set Features (Number of Queues) → Create IO
  CQ **vor** Create IO SQ. IO-Kommandos vor `io_erzeugen` sind
  `IoNichtInitialisiert`, IO vor Namespace-Prüfung `KeinNamespace`.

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

## Der Skript-Mock als Zweit-Implementierung

`tests/mockbetrieb.rs` (798 Zeilen) ist ein eigenständiger NVMe-Controller:
er packt CQEs selbst, schaltet Phasen selbst, sammelt PRP-Listen selbst —
aus keiner Konstante des Treibers abgeschrieben. Trifft sich der Rust-
Treiber mit ihm bis aufs Byte (Medium-Muster `(i*7+13)%251` über 32 MiB),
ist das Format getroffen, nicht selbstbehauptet. Elf Controller-Varianten
erzwingen die Fehlerpfade: RDY bleibt aus, CFS brennt, CSS ohne NVM,
DSTRD=3, 16-KiB-Format, Metadaten-Format, Schutz-Modus, NSZE=0, falsches
SQES-Schema, knappe Queues (bewilligt 4 → erzwingt Ringumläufe mit
Phasenwechsel), plus der gesunde Pfad.

## Wo die Stücke sich treffen

- **M2-10 (Andockung):** Kernel findet die NVMe-PCI-Funktion (Class 0108
  02), mappt BAR0 (MMIO), baut `Geraet` über den MMIO-Fenster und meldet
  das Ergebnis als weiteren `BlockDevice` an `rossblk` — dieselbe Bahn, die
  M2-4 für Firmware-BlockIO legte. Abnahme: `scripts/boot-qemu.sh` mit
  `-device nvme`.
- **§7-TRIM:** `bereiche_verwerfen` ist die einzige Schreibart außer dem
  Dateisystem selbst; der Scratch-Ordner (M2-6) kann sie nach dem Löschen
  füttern.
- **Btrfs-Root (M3):** mountet über `BlockDevice`, gleichgültig ob die
  Bytes von Firmware, virtio oder NVMe kommen.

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
