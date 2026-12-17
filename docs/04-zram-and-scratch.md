# M2-6: zRAM und Scratch — Speicherschonung nach §7

Spec §7 verlangt die Kette **zRAM zuerst → Overflow in die Scratch-Partition
→ bei jedem Boot geleert**. `rosszram` setzt diese Kette als Host-Logik um
(19 Tests) und der Kernel-Selbsttest prüft sie auf dem echten UEFI-Target
(Banner: `gpt+slot-plan+read-only-root+zram+scratch`).

## Der Codec (`lz77`)

Kleines, vollständiges LZ77: Literal-Läufe bis 128 Bytes, Rückwärts-Kopien
über ein 2048-Byte-Fenster mit 3..18 Bytes Länge. Kein Huffman, keine
History-Tricks — was es nicht packt, wird roh gelagert, und das ist ein
Ergebnis, keine Ausnahme.

- **Encoder**: greedy, 3-Byte-Positionstabelle; meldet `None`, wenn das
  Ergebnis nicht in den gegebenen Puffer passt (Expansion wird verweigert,
  nie durchgewinkt).
- **Decoder = Angriffsseite**: jedes Token wird gegen Eingangsrest,
  Ausgabegrenze und Fenster geprüft, *ehe* ein Byte geschrieben wird.
  Angekotzte Ströme, Muell und überlange Kopien werden abgewiesen — kein
  Panic (Tests fahren jeden Präfix eines komprimierten Frames und 500
  Müllströme durch).

## Der Pool (`pool::Zram`)

Byte-Budget wird im Konstrukteur gewählt und nie gesprengt: `store` bei
vollem Budget antwortet `OverBudget` und lässt den alten Zustand unangetastet
(korrekte Salden auch beim Ersetzen). `load` berührt die Seite (LRU),
`evict_candidates(want)` liefert die ältesten Seiten bis zur verlangten
Freigabe — Verdrängung entscheidet der Aufrufer, nie der Pool still.
Belegungszahlen stecken in `Stats` für Einstellungen und `ross top` (später).

Verschlüsselung dockt später zwischen Pool und Scratch an (Schlüsselbund §7,
Enterprise-Linie): Slot-Einträge speichern schon heute Länge + Flags + CRC —
alles, was ein Cipher-Rahmen braucht, ohne den Cipher zu erzwingen.

## Die Scratch-Slots (`scratch::Scratch`)

Feld auf der §8-Rolle `ROSS-scratch`: Kopf (Magic `ROSSZS01`, Version,
Generation, CRC) + 16-Byte-Einträge + 4-KiB-Seitendaten.

- **Bei jedem Boot geleert (§7):** `mount` formatiert bedingungslos neu. Der
  alte Kopf wird nur nach CRC-Prüfung gelesen und vererbt allein seinen
  Zähler (+1). Ein Wiederfund alter Seiten ist durch Konstruktion
  ausgeschlossen; `secure_wipe` löscht auf Wunsch auch physisch jeden Frame
  (Rescue/Shutdown).
- **Commit-Punkt = Tabellen-Eintrag:** erst Daten, dann der Eintrag mit CRC.
  Ein Abbruch dazwischen hinterlässt einen freien Slot, nie eine halbe Seite.
- **Prüfen vor Vertrauen:** jeder gelesene Frame wird gegen seine CRC
  verifiziert, komprimierte zusätzlich gegen die exakte Seitengröße
  (Dekod-Länge muss 4096 treffen). Die Länge kommt aus der Tabelle, nie aus
  dem Frame selbst.
- **Read-only ist kein Scratch:** ein Gerät ohne `write_blocks` (z. B.
  `ImageDisk`, die Read-only-Root §8) wird beim Mount mit `ReadOnly`
  abgewiesen — die Rollengrenze liegt im Typsystem.

## Wo die Stücke sich treffen

- Der Seiten-Auslagerer (M5, eigener Task) mietet `Zram` + die
  Scratch-Rolle aus `rossblk::plan::resolve` und schiebt bei `OverBudget`
  die `evict_candidates` hinaus.
- Die Kernel-Bannerzeile 4 meldet die Feuerprobe der ganzen Kette beim Boot;
  `scripts/boot-qemu.sh` verlangt den vollen String
  `gpt+slot-plan+read-only-root+zram+scratch` als Abnahme — der Selbsttest
  läuft damit auf `x86_64-unknown-uefi`, nicht nur auf dem Host.
- TRIM (§7) folgt mit dem NVMe-Treiber: Slot-Freiabe (`free`) ist jetzt schon
  der Punkt, an dem er später discarden wird.

## Tests

`cargo test -p rosszram` — 19: Codec-Rundreisen (Null/Text/Muster/Fenster-
grenze), Verweigerung der Expansion, Präfix- und Müll-Sweeps gegen Panic,
Pool-Budget- und Saldo-Regeln, LRU-Reihenfolge mit Berührung, Scratch-
Mount/Format/Generation, Roh- und Komprimierpfad, CRC-Fälschung (Nachbar-
Slot bleibt lesbar), Commit auf dem Gerät, Boot-Leerung, Read-only-Aweisung,
secure_wipe bis aufs Byte.
