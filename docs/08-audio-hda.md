# M2-14: Audio — HDA-Controller-Treiber `rosshda`

Spec §13 verlangt den `audio`-Port (Mischer mit Latenzpfad) und §22 Ton
als hartes Abnahnekriterium. Ross zerlegt das wie bei NVMe: **zuerst die
reine no_std-Treiberlogik** (Crate `rosshda`, 9 Goldtests gegen einen
QEMU-treuen Mock), **dann die Andockung** (Kernel, Abnahme
`scripts/boot-qemu.sh` mit `-device intel-hda -device hda-duplex`).
Der eigentliche Mischer (`rossaudio`, M2-4) bleibt davon getrennt — er
liefert die Frames, der Treiber schiebt sie in den DMA-Puffer.

## Die Naht `Geraet`

```rust
pub trait Geraet {
    fn reg_lesen(&mut self, off: u32) -> u32;
    fn reg_schreiben(&mut self, off: u32, wert: u32);
    fn reg_lesen8(&mut self, off: u32) -> u8;        // STATESTS/GIST/IC
    fn reg_schreiben8(&mut self, off: u32, wert: u8);
    fn reg_lesen16(&mut self, off: u32) -> u16;      // CORBWP/RIRBWP/RIRBCOUNT
    fn reg_schreiben16(&mut self, off: u32, wert: u16);
    fn phys_lesen(&mut self, adr: u64, ziel: &mut [u8]);
    fn phys_schreiben(&mut self, adr: u64, quelle: &[u8]);
    fn seite_allozieren(&mut self) -> Result<u64, Fehler>;
    fn millis(&mut self) -> u64;                     // Wanduhr fuer Budgets
}
```

Der Treiber kennt kein UEFI und keine PCI-Konfiguration: BAR-Zuweisung,
Bus-Master-Freigabe und Seitenbeschaffung liegen im Kernel-Modul `hda`
(PciIo-Rohbindung wie bei `rossnvme`, seit M2-14 mit 8-/16-Bit-Griffen).

## Reihenfolge des Anschaltens

1. GCAP lesen, Version pruefen, CRST-Zyklus (1 ms Duld ueber WALLCLK;
   STATESTS wird protokolliert, nicht erzwungen — QEMU meldet keine
   Codec-Praenz).
2. Eine 4-Ki-Seite als Ring: CORB@0, RIRB@0x100, BDL@0x200, Position@0x300.
   Zaehltor RIRBCOUNT=1, Klingel-Löschkante an RIRBSTS.
3. Cadenz-Tastung (STATESTS), Funktions- und Widget-Aufzaehlung ueber
   Verben, DAC und Pin kueren (Pin nur mit bewiesener Eignung).
4. Wiedergabe: Codec D0 + Format + Konvektion (= Stream-Tag) + Pin
   OUT_EN; Controller-Strom: SRST-Zyklus, FORMAT, CBL, LVI, BDL,
   Positions-Rueckgabe, RUN.
5. Verbrauch: LPIB und Positions-Puffer lesen, Perioden nachfuellen.

## Die drei Mock-Lektionen (was der Specspiegel nicht zeigte)

- **BDL-Einträge sind 16 Byte, nicht 8.** Der Intel-HDA-Spec-Text ist
  da missverstaendlich; QEMUs `hda_cmd_fifo` liest Laenge bei `pos + 8`
  und Interrupt-Marke bei `pos + 12`. Ein 8-Byte-Layout schreibt das
  Laengenwort ins Reservert — der Controller consumes stumm 0 Byte und
  LPIB bleibt null. Ross legt Eintrag `i` bei `0x200 + i*16` an
  (Adr@0, Len@8, IOC im Reservert +12) und hat es im Goldtest verankert.
- **Verb-Erfolg beweist nur die RIRB-Klingel.** `CORBRP` liest in QEMU
  hart 0 zurueck (die Spec sagt: rueckwaerts-kompatibel reserviert), und
  die Antwort liegt fruehestens nach dem naechsten CORB-Write an
  (QEMU triggert die Verb-Abarbeitung an der CORBWP-Schreibkante). Ross
  wartet auf `RIRBSTE` bzw. `RIRBCOUNT >= 1` und liest die Antwort aus
  dem Slot.
- **Pin-Eigenschaften beweist nur die Ruecklese-Grenze.** Die
  Codec-Firmware (QEMU `hda-duplex`) laedt Pin-Steuer als Preset
  (0x40 = Output-faehig, 0x20 = Input) und **verwirft Schreibversuche
  auf unbekannte Bits**. Wer OUT_EN blind setzt und zurueckliest,
  verwechselt Preset mit Selbstsetzung. Ross schreibt die Bitmaske und
  prueft erst die gemessene, dann die vorgefundene Preset-Eigenschaft —
  und beschriftet den Befund honest. Der echte Linux-Treiber faehrt
  dieselbe Zweigbahn (`pin_cap_check_and_fix` + `def_cfg_check_and_fix`).

## Die Exclusive-Open-Falle (Boot-Haenger, 18.12.2026)

Der erste Andock-Versuch oeffnete jeden PciIo-Handle zuerst
`EXCLUSIVE`. Auf dem ICH9-LPC-Handle (8086:29c0, unter QEMU-q35 das SMBus-
Pseudo-Geraet) haengte die Firmware in einer Warteschleife auf Port 0x608
mit Bittest — der Boot stand still, ohne irgendeinen Ross-Druck nach der
NVMe-Routine. Diagnoseweg: serielle Marker bis zur letzten Runde, dann
QMP `info registers` (Spin in `inl %dx,%eax`, `bt $0x17`) und der
Vergleichslauf mit dem M2-13-Kernel **ohne** Audio-Code: gleicher Haenger
— taetigte den Verdacht gegen `open_protocol_exclusive`, nicht gegen HDA.

**Ross-Konsequenz:** Klassierung laeuft nur noch ueber `GetProtocol` —
Ross liest Vendor/Device/Klasse, ohne Firmware-Treibern den Besitz
streitig zu machen. Auf den Controllerklassen (NVMe 010802, HDA 0403xx)
sitzt in dieser Umgebung kein Firmware-Treiber; der Treiber-Reset
entlaedt die Firmware zusaetzlich. Der Exklusive-Weg bleibt ausdruecklich
verworfen und begruendet (Kommentar in `nvme_suche`).

## Verifizierte Zahlen (QEMU 11-Blech, dreifach gegen Source)

- Slotgroessen: CORB 4 B, RIRB 8 B; `CORBWP@0x48`/`CORBRP@0x4a`,
  `RIRBWP@0x4c`/`RIRBRP@0x4e` (16 Bit); `RINTCNT@0x5a` existiert, aber
  OVMF haelt keinen Interrupt-Handler — Klingeltoi-Tore bleiben zu,
  Ross pollt.
- `GCAP = 0x4401` (6 Ausgaenge, 2 Eingange, Rev 1.0); SRST am
  Ausgabe-Strom antwortet mit Status `0x20000001`.
- QEMUs SD_CTL-Schreibmaske `0x1cff001f` laesst FORM und RUN durch,
  loescht SRST **nicht** selbst — Ross loescht ihn explizit.
- Stream-Tag muss 1..15 sein (Bits 23:20); QEMUs `hda_can_mix`
  verwirft Tag 0 — Ross nutzt Tag 1 fuer Kanal 0 (`konv = tag << 4`).
- Formate: 0x0001 = 44.1 kHz/16 Bit/Stereo, 0x0011 = 48 kHz;
  QEMU-zehrung 192 B/ms nur bei echtem Backend-Takt.
- `intel-hda` = 8086:2668, Klasse 040300; `hda-duplex` antwortet mit
  Codec-ID **0x1af40022** (Vendor 1af4, Funktion 1 = Wiedergabe-AFG,
  5 Widgets, DAC 2, Pin 3, Pin-Caps 0x8000000c).
- BDL: 16-Byte-Eintragsraster, ein Eintrag ueberdeckt die ganze
  8-Ki-Ringseite (QEMU: ein Eintrag pro Periode, 64 KiB-Obergrenze).

## Abnahme

`scripts/boot-qemu.sh` faehrt drei Audio-Geraete mit (`-audiodev none` =
stummer, aber getakteter Backend) und verlangt im dritten Boot:
`eigener Treiber steht — Codec 1af4:0022` und
`Wiedergabe rollt — LPIB … Position …` — der Nachweis, dass der
Controller-DMA die Pufferseite wirklich verzehrt, nicht nur, dass Ross
schreiben konnte. Der Mischer fuellt derweil lautlos (M3 macht daraus
den hoerenen Latenzpfad); das I16-Pullen erfolgt ueber garantierte
Ausrichtung, nicht ueber Casts.

## Was folgt

- M3: `audio`-Port — Mischer mit Latenzpfad an den Treiber andocken,
  Aufnahme-Pfad (Input-Strom + Pin-Eingang) ergaenzen.
- Spaeter: Interrupt-Betrieb statt Polling (dann RINTCNT-Tor +
  Klingel-Löschkante im Handler) und Steckbruecken-Erkennung (ELD).
