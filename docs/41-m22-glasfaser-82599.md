# 41 — M22: Glasfaser — 82599ES (ixgbe) per VFIO-Durchreichung

**Geöffnet 2026-12-30 — Auftrag des Autors.** Grund: „da Glasfaser zum neuen
Standard wird, sind Treiber für solche Anschlüsse ein Plus für Ross." Die
Mechanik-Regeln der V2-Spur (docs/25) gelten weiter: Bindung nur nach
genannten IDs, fail-closed, jeder Fehlweg benannt, nichts ungeprüft geglaubt.

## Das Gerät — gemessen, nicht geraten (§17)

Erster Blech-Korpus eingetroffen (docs/40 §5): der Rechner **`wz`**
(i3-N305); sein Feldmaß ist als **Text-Korpus** unter
`.share/ross/blech-sammler/blech-n305-20261230-0529` eingemietet
(SHA256SUMS sichern jeden Posten; `fehlwege.txt` leer — jeder Posten gelang).

| Fakt | Wert (aus dem Korpus) |
|---|---|
| Karte | Intel **82599ES** 10-Gigabit SFI/SFP+, **zwei Ports** |
| Kennung | Vendor `0x8086`, Device **`0x10FB`**, Revision `01` |
| BARs je Port | BAR0 **128 KiB MMIO (64-bit)** — Registerseite; BAR2 I/O (deaktiviert); BAR4 16 KiB MMIO |
| Host | `wz` — i3-N305, UEFI-Boot ja, **DMAR-Tafel vorhanden (136 B)** — IOMMU ist da, Durchreichung möglich |
| Weiteres Netz an `wz` | I226-V `0x125C` rev 04 (×2), Wi-Fi `0x272B` — *nicht* Ziel dieses Pakets |

Feldmaß des Antriebs: die Messwerte stammen aus einem **Linux-Feld**, nicht
aus Ross. Ross bindet dieses Gerät erst, wenn Linux es **nicht** mehr hält —
per `vfio-pci`. Das ändert nichts am Wert der Messung (Silizium antwortet
gleich, wer auch immer es treibt), aber es ist offen zu nennen (§17).

Der 82599 ist die **ixgbe-Familie** — Registerlayout, Descriptor-Format und
PHY-Zugriff sind grundverschieden vom e1000 (docs/09). Ross' Netzschicht ist
deshalb seit je auf einer `Geraet`-Naht (kein UEFI, kein PCI im Treiber): Der
10G-Treiber wird ein **zweiter Treiberkern im selben Crate**, so wie NVMe und
AHCI zwei Treiber unter einer Blockebene sind.

## Warum nicht einfach QEMU

QEMU emuliert **keinen 82599** (Modelle: e1000/e1000e/igb=82576/vmxnet3/virtio).
Darum gilt für dieses Paket eine bewusst geänderte Beweisregel, die hier
ausdrücklich steht: **die Logik-Beweise laufen gegen einen datenblatt-treuen
Mock (Host), die Silizium-Abnahme läuft gegen echtes Blech per
VFIO-Durchreichung.** Auf `wz` ist der Autor das Blech: Die Karte wird beim
nächsten Neustart des Build-Gastes durchgereicht; der Ross-Harness in der VM
startet sie dann mit `-device vfio-pci,host=…` — Ross spricht **echte
Silizium-Register**, der Entwicklungs-Loop bleibt aber wie gewohnt (Seriellog,
Neustart, Screenshots).

## Beweislage M22-0 — die drei Zeugen statt des Datenblatt-PDF

Das Intel-82599-Datenblatt liegt auf dem Build-Rechner **nicht als Text** vor
(kein PDF-Werkzeug installiert; Installation ist gesperrt). Die Dreifach-
Verifizierung trägt deshalb — **als ausdrücklich benannte Ersetzung** — ein
Trio felderprobter, unabhängiger Treiber; jede Registerzahl muss in allen
drei gleich stehen. QEMU ist **kein Zeuge**: `hw/net` modelt den 82599 nicht,
und `igb_regs.h` (82576/I210) legt die Ringblöcke auf 0xC000/0xE000 statt
0x1000/0x6000 — es führt in die Irre.

Spiegel unter `.tmp/ross/m22/spiegel/` (Stand 2026-12-31): Linux
`ixgbe_main.c`, `ixgbe_common.c`, `ixgbe_82599.c`, `ixgbe_type.h`; DPDK
`dpdk_ixgbe_type.h` (Deskriptor-Union, Zeilen 3300–3375); FreeBSD
`freebsd_ix_txrx.c` (Zeilen 340–466), `freebsd_ixgbe_type.h`.

Kernzahlen (alle drei Zeugen gleich — Belegung im Treibermodul
`rossnet::neun_zehn` kommentiert): RX-Blocksockel `0x1000`, TX `0x6000`,
Ringregisterabstand `0x40`; `SRRCTL(0) 0x2100`; `RAL/RAH(0) 0x5400/0x5404`
(`AV` = Bit 31); `FCTRL 0x5080` (MPE `0x100`, UPE `0x200`, BAM `0x400` —
andere Lagen als beim e1000); `EICR 0x800`, `EIMC 0x888`, `EIMC_EX(0/1)
0xAB0/0xAB4`; `LINKS 0x42A4` (`UP` = Bit 30; `STATUS` führt kein Link-Bit);
`DMATXCTL 0x4A80` (`TE` Bit 0); `RXCTRL 0x3000` (`RXEN` Bit 0);
`RXDCTL/TXDCTL.ENABLE 0x0200_0000`, `SWFLSH 0x0400_0000`; Advanced-
Deskriptoren 16 B (Union-Lagen: TX `buffer_addr@0`/`cmd_type_len@8`/
`olinfo_status@12`, wb `status@12`; RX `pkt_addr@0`/`hdr_addr@8`, wb
`status_error@8`/`length@12`/`vlan@14`), `SRRCTL.DESCTYPE_ADV 0x0200_0000`,
`BSIZEPKT` in Bits 6:0 (1-KiB-Schritte, ungeschoben).

**Entscheidung Advanced statt Legacy:** alle drei Zeugen behandeln Advanced
als Regelfall der 82599 (DPDK und FreeBSD schreiben die 16-B-Union; Legacy
ist Abwärtskompatibilität), und nur Advanced liefert das saubere
DD/EOP-Rückmeldepaar, das Ross' Poll-Betrieb braucht.

**Bewusst nicht gesetzt** (in `neun_zehn.rs` begründet): `HLREG0`, `RXDESC`,
`RDRXCTL`-RSC-Bits, `RXPBSIZE`/`RXPOFFMX`/`RTRPCS` — nirgends referenziert,
82599-seitig wirkungslos auf dieser Bahn oder VMDq-only.

## Arbeitspakete

| Paket | Ergebnis | Abnahme |
|---|---|---|
| **M22-0** Host-Kern | `rossnet::neun_zehn` (ixgbe-Logik, `no_std`): Register-Offset-Tabelle, Reset-/Init-Folge, Ring-Anlage (eine TX-/RX-Schlange zuerst, **Advanced-Deskriptoren** 16 B), Link-Prüfung — **jede Zahl dreifach verifiziert** (Linux `ixgbe` ≡ DPDK `ixgbe` ≡ FreeBSD `if_ixgbe`, s. Abschnitt Beweislage), an der Mock-Naht gepinnt wie bei e1000/NVMe/AHCI. MAC-Quelle ist `RAL(0)`/`RAH(0)` mit `AV`-Prüfung (fail-closed bei `AV = 0`); das `EERD`-Bitbangen des EEPROMs ist bewusst ein Folgepaket | **genommen (host-seitig, 2027-01-01):** 15 Goldproben gegen den datenblatt-treuen Host-Mock (`rossnet/tests/neun_zehn_mock.rs`) — Init-Reihenfolge (`TE` vor Ring-Freigaben, `RXCTRL.RXEN` zuletzt), Reset-Art nach Link (`RST`/`LNK_RST`), Descriptor-Bits und -Lagen, **Link-Absage benannt** (fail-closed ohne PHY), MAC ohne `AV` bricht, Grenzen/Kappen geprüft; `cargo test` + clippy + fmt grün |
| **M22-1** Naht + Bindung | `ahci`-Muster wiederholt: Fähigkeits-Zeile `netz nach_ids(0x8086, 0x10FB)` **erst mit lebendem Code**; kein neuer MMIO-Adapter nötig — `netz::UefiGeraet` erfüllt `Geraet` schon, der 82599-Zweig in `besuche_netz` ruft `neun_zehn::Steuerwerk::neues(geraet)`; die Dienst-Bahnen (`ki_besuch`, `cloud_besuch`) sagen dem 82599 **benannt ab** (M22-4 dockt an) | **genommen (2027-01-01):** QEMU-Standardlauf `scripts/boot-qemu.sh` GRÜN (0 Fehlschläge, e1000-Bahn unverändert: MAC aus EEPROM, ARP-Antwort, UDP-Rahmen mit DD); Geräte-Tausch `tausch-qemu.sh` GRÜN (beide Netze binden in beiden Slot-Lagen als `netz`, virtio-net bleibt benannte Absage, Zuordnungsmenge identisch). **Ehrliche Randnotiz:** QEMU emuliert keinen 82599 — der 10FB-Zweig lief in diesen Läufen nie an, bewiesen ist hier nur „andere Netze binden weiter". Außerdem braucht `tausch-qemu.sh` echtes KVM; auf devki fehlt `artak` die Gruppe `kvm`, darum fuhr der Tauschbeweis als TCG-Nachfahrt (`.tmp/ross/m22/tausch-tcg.sh`, identische Beweisschritte). Silizium-Beweis folgt mit M22-2 |
| **M22-2** vfio-Inbetriebnahme | Harness `scripts/glasfaser-qemu.sh` (bereit): `-device vfio-pci,…`; Inventar zeigt die Karte, Treiber erreicht BAR0, **MAC-RAL gelesen**, Reset-Folge am echten Silizium nachgewiesen; der Harness bindet nichts selbst um und nennt stattdessen die drei Vorbereitungs-Schritte (`modprobe vfio-pci`, `unbind`, `new_id`). Status auf devki: Port `06:10.0` sichtbar, hängt an `ixgbe`; **IOMMU-Gruppe fehlt** — der Build-Gast hat keine DMAR-Tafel und `CONFIG_VFIO_NOIOMMU` ist aus, nötig ist ein vIOMMU der äußeren Maschine (`-device intel-iommu,intremap=on,caching-mode=on`) mit Neustart | Seriellog: Bindungszeile, MAC-Wert, Reset quittiert; kein Link ⇒ benannte Absage, kein Abort. Fail-closed-Pfad des Harness geprüft (benannte Absage, Exit 2); Silizium-Beweis ausstehend bis vIOMMU-Neustart |
| **M22-3** Pakete über Glas | RX/TX-Ring am echten Port; Link-Up gegen Linkpartner (der zweite Port derselben Karte per Kurzhantel/DAC, oder Switch); Datagramm sendet und holt antwortendes Paket | Beweis im Log: MAC-Filter, Link-Status, gesendetes/empfangenes Paket mit Längen-Deckel; Abnahme durch den Autor am Blech |
| **M22-4** Netz-Dienst am 10G | der Netzdienst (M4) fährt wahlweise auf `net10g` — eine Zeile im Journal nennt den Treiber beim Namen | `net status` zeigt `net10g`; Regression: e1000/virtio-Pfade unverändert GRÜN |

**Reihenfolge:** M22-0 braucht kein Blech — **host-seitig genommen
(2027-01-01)**, 15 Goldproben grün. M22-1 (Naht + Bindung im Kernel) ist
**genommen (2027-01-01)**: Fähigkeits-Zeile und Dispatch zusammen committet,
Standard- und Tauschlauf GRÜN. M22-2 hat seinen Harness
(`scripts/glasfaser-qemu.sh`, Fail-closed-Pfad am heutigen devki geprüft —
benannte Absage, Exit 2): die 82599ES ist im Build-Gast sichtbar
(`06:10.0`, hängt an `ixgbe`), aber verschachtelte Durchreichung braucht eine
IOMMU-Gruppe, und der Gast hat kein IOMMU (keine DMAR-Tafel;
`CONFIG_VFIO_NOIOMMU` ist aus). Nötig ist ein Neustart des Build-Gastes mit
vIOMMU der äußeren Maschine (`-device intel-iommu,intremap=on,
caching-mode=on`), danach Port auf `vfio-pci` umbinden (der Harness nennt die
drei Schritte). Erst dort zählt ein Wort über den 82599 als Silizium-Beweis.
**Tor (§13):** Registerzahlen nur aus verifizierter Quelle; jeder Pfad ohne
Medium/Link ist eine benannte Absage; Bus-Master wird nie ungeprüft gesetzt.

## Was dieses Paket NICHT ist

- **Kein** voller USB-/PCIe-Stack, keine SR-IOV-VFs, keine Unterbrecher
  (pollend wie alles in Ross), kein Flow-Control/Ausverhandlung in Stufe 1.
- **Kein** IOMMU-Treiber — die DMAR-Tafel auf `wz` beweist nur die
  Durchreichungs-Fähigkeit; IOMMU-Härtung bleibt M19 (docs/37).
- **Kein** I226-V und kein Wi-Fi — andere Chips, je eigene Pakete, wenn ein
  Auftrag sie will.
