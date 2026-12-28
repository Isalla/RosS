#!/usr/bin/env bash
# Ross M16-2 — das Köderfeld am echten Medium: Lockvögel und Tarpit unter QEMU.
#
# Was dieser Harness zeigt (docs/34 §13, M16-2-Abnahme), und nur was er zeigt:
#   Koeder  Die Verwaltung legt einen benannten Lockvogel aus (`K` als Befehl,
#      S-5). Er ist sichtbar wie jede Datei und sagt selbst, dass er eine
#      Attrappe ist (§13-Tor 4: kein Wert, keine Falle, keine Strafe).
#   Gegenprobe Ein legitimer Nutzer liest seine eigenen Akten — vor und nach
#      allen Treffern. Er trifft nirgends eine Tarpit und wird nie gehemmt
#      (Abnahme: „kein legitimer Nutzerpfad läuft in eine Tarpit").
#   Tarpit  Der maschinelle Lesegang (`ki-rolle`) trifft den Lockvogel: jeder
#      Treffer bremst ihn stärker (50 → 100 → 200 ms, Verdopplung mit Kappe),
#      die Uhr des Firmware misst mit. Gebremst wird durch `stall` — der
#      Kernel hält die Zeit an, die Mappe kennt keine.
#   Journal Legen, jeder Treffer und die Entlassung sind Journaleinträge
#      (Art `KoederTreffer`, S-3/§13-Tor 5); die Kette bleibt ok.
#   Bild  Nach den Läufen prüft `mappe_stand` dasselbe Bild auf dem Host:
#      Lockvogel mit Kennzeichnung [KOEDER], Daten prüflauf-bestätigt (§17).
#   Fluechtig Der Köder überlebt den Neustart (Scheibe), die Hemmung nicht
#      (Boot-Sicht): Boot 2 beginnt wieder bei der Grundstufe.
#
# Nutzung:  scripts/koeder-qemu.sh [--timeout SEK]
# Erfolg:   Exit 0 wenn beide Boote und die Bild-Prüfung grün sind; Exit 1 bei
#           Abweichung; Exit 2 wenn die Umgebung fehlt — keine Panik.
set -uo pipefail
cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

ROSS="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PREFIX="$ROSS/.tools/qemu"
export LD_LIBRARY_PATH="$PREFIX/usr/lib/x86_64-linux-gnu"
export RUSTUP_HOME="$ROSS/.tools/rustup"
export CARGO_HOME="$ROSS/.tools/cargo"
unset RUSTUP_TOOLCHAIN

# Ablage unter .tmp/<projekt>/<aufgabe> — nie ein System-Temp.
PROJEKT="$(cd "$ROSS/../.." && pwd)"
ARBEIT="$PROJEKT/.tmp/ross/m16/koeder"
mkdir -p "$ARBEIT"

TIMEOUT=150
[[ "${1:-}" == "--timeout" ]] && TIMEOUT="$2"

if [[ ! -r /dev/kvm || ! -w /dev/kvm ]]; then
  echo "ABSAGE: /dev/kvm nicht lesbar/schreibbar — echtes KVM nicht verfuegbar."
  exit 2
fi

echo "== Kernel bauen (uefi-Target, .tools-Toolchain) =="
"$CARGO_HOME/bin/cargo" build --release --target x86_64-unknown-uefi \
  -p ross-kernel --features efi 2>&1 | tail -1
EFI="$ROSS/target/x86_64-unknown-uefi/release/ross-kernel.efi"
[[ -f "$EFI" ]] || { echo "FEHLER: $EFI nicht gefunden"; exit 2; }

echo "== Ross-Platte bauen (Layout + State + Depot + Gast) =="
python3 "$ROSS/scripts/mkbtrfs.py" "$ARBEIT/btrfs.img" >/dev/null
python3 "$ROSS/scripts/mkupdate.py" --in "$ARBEIT/btrfs.img" \
  --out "$ARBEIT/depot.bin" >/dev/null
[[ -f "$ARBEIT/depot.bin" ]] || { echo "FEHLER: Depot fehlt"; exit 2; }
PLATTE="$ARBEIT/koeder-nvme.img"
"$CARGO_HOME/bin/cargo" run --release -q -p rossblk --example mkgpt -- \
  "$PLATTE" --btrfs "$ARBEIT/btrfs.img" --depot "$ARBEIT/depot.bin" >/dev/null 2>&1 \
  || { echo "FEHLER: mkgpt baute die Platte nicht"; exit 2; }
python3 "$ROSS/scripts/mkfat.py" "$ARBEIT/esp.img" "$EFI" EFI/BOOT/BOOTX64.EFI >/dev/null
cp -f "$PREFIX/usr/share/OVMF/OVMF_CODE_4M.fd" "$ARBEIT/"
cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_4M.fd" "$ARBEIT/OVMF_VARS_rw.fd"
rm -f "$ARBEIT"/serial-*.log "$ARBEIT/qmp.sock"

STAAT=24582                       # Beginn der State-Partition auf der Ross-Platte
MARK_BEREIT="Mappe: bereit"       # die Frage des Beweises — erst dann ist die Taste ein Befehl
MARK_ENDE="Verkettung"            # der Journal-Report am Boot-Ende
MARK_PANIK="[PANIC]:"
KOEDER=".steuererkennungen.txt"
ROLLE="ki-rolle"
NUTZER="ross-nutzer"

FEHLER=0
sag() { printf '  %s\n' "$1"; }

# ---- Ein Köderfeld-Boot auf dem gleichbleibenden Bild ------------------------
# $1 = Laufname; $2 = "taste" ⇒ `K` per QMP, sobald die Frage steht (S-5: eine
# echte Taste, nie ein Rat). Ross hält am Boot-Ende; der Harness wartet auf den
# Report und beendet QEMU. Das NVMe-Bild bleibt liegen.
koeder_boot() {
  local name="$1" geschmack="${2:-}"
  local ser="$ARBEIT/serial-$name.log"
  rm -f "$ser" "$ARBEIT/qmp.sock"
  "$PREFIX/usr/bin/qemu-system-x86_64" \
    -L "$PREFIX/usr/share/qemu" \
    -machine q35,accel=kvm -cpu host,+vmx \
    -m 512 -display none -vga std -no-reboot -nic none \
    -qmp "unix:$ARBEIT/qmp.sock,server=on,wait=off" \
    -serial file:"$ser" \
    -drive if=pflash,format=raw,readonly=on,file="$ARBEIT/OVMF_CODE_4M.fd" \
    -drive if=pflash,format=raw,file="$ARBEIT/OVMF_VARS_rw.fd" \
    -drive format=raw,file="$ARBEIT/esp.img" \
    -drive format=raw,file="$PLATTE",if=none,id=nvm0 \
    -device nvme,drive=nvm0,serial=ROSSJOURNAL \
    -audiodev none,id=n0 -device intel-hda -device hda-duplex,audiodev=n0 \
    >/dev/null 2>"$ARBEIT/qemu-$name.log" &
  local pid=$! erreicht=0
  for _ in $(seq 1 50); do
    [[ -S "$ARBEIT/qmp.sock" ]] && break
    kill -0 "$pid" 2>/dev/null || { echo "  FEHLER: QEMU starb beim Start."; return 1; }
    sleep 0.2
  done
  if [[ ! -S "$ARBEIT/qmp.sock" ]]; then
    echo "  FEHLER: QMP-Socket erschien nicht — QEMU startete nicht:"
    tail -3 "$ARBEIT/qemu-$name.log" | sed 's/^/    /'
    kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true
    return 1
  fi
  if [[ "$geschmack" == "taste" ]]; then
    (
      until grep -qaF "$MARK_BEREIT" "$ser" 2>/dev/null; do sleep 0.2; done
      for versuch in 1 2 3; do
        python3 "$ROSS/scripts/qmp-shot.py" "$ARBEIT/qmp.sock" --sendkey k && break
        echo "(Taste-Versuch $versuch per QMP nicht uebergeben)"
        sleep 1
      done
    ) &
  fi
  local waited=0
  for _ in $(seq 1 $(( TIMEOUT * 5 ))); do
    if grep -qaF "$MARK_ENDE" "$ser" 2>/dev/null; then erreicht=1; break; fi
    if ! kill -0 "$pid" 2>/dev/null; then break; fi
    if [[ $waited -eq 200 && ! -s "$ser" ]]; then
      echo "  FEHLER: $ser bleibt leer — der Gast meldet nichts (Firmware?)."
      break
    fi
    sleep 0.2; waited=$(( waited + 1 ))
  done
  sleep 1  # Rest-Protokoll nachlaufen lassen
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  [[ $erreicht -eq 1 ]]
}

# ---- Boot 1: Lockvogel wird gelegt, der Lesegang trifft, die Uhr mißt --------
echo "== Boot 1 (Köderfeld-Beweis auf Tastendruck K) =="
if ! koeder_boot boot1 taste; then
  sag "FEHLER: Boot 1 erreichte den Journal-Report nicht (Kipp/Haengen?)."
  FEHLER=1
else
  S1="$ARBEIT/serial-boot1.log"
  grep -qaF "$MARK_PANIK" "$S1" && { sag "FEHLER: Boot 1 meldete [PANIC]."; FEHLER=1; }
  grep -qa "Mappe: in Dienst" "$S1" \
    || { sag "FEHLER: die Mappe kam auf Boot 1 nicht in Dienst."; FEHLER=1; }
  # §13-Tor 5: kein Lockvogel ohne Kennung — das Legen steht im Journal.
  grep -qaF "Koederfeld: gelegt — $KOEDER" "$S1" \
    || { sag "FEHLER: der Lockvogel wurde auf Boot 1 nicht gelegt (oder nicht gemeldet)."; FEHLER=1; }
  # Abnahme: der legitime Pfad bremst nicht — vor und nach den Treffern.
  [[ $(grep -ac "$NUTZER" "$S1") -ge 2 ]] \
    || { sag "FEHLER: die Gegenprobe des legitimen Nutzers fehlt (Bootschaft nur einmal?)."; FEHLER=1; }
  grep -qa "kein legitimer Pfad bremst" "$S1" \
    || { sag "FEHLER: Gegenprobe meldet keine ungehemmte Normal-Sitzung."; FEHLER=1; }
  grep -qa "kein Kollateralschaden" "$S1" \
    || { sag "FEHLER: nach den Treffern leidet ein legitimer Pfad (Kollateralschaden)."; FEHLER=1; }
  # S-6: der Lesegang trifft und die Tarpit bremst stufig (50 → 100 → 200 ms).
  grep -qaF "Koederfeld: Treffer 1 — $ROLLE traf $KOEDER, Hemmung 50 ms" "$S1" \
    || { sag "FEHLER: der erste Treffer bremste nicht mit 50 ms."; FEHLER=1; }
  grep -qa "Hemmung 100 ms" "$S1" \
    || { sag "FEHLER: die Hemmung verdoppelte sich nicht (100 ms fehlen)."; FEHLER=1; }
  grep -qa "Hemmung 200 ms" "$S1" \
    || { sag "FEHLER: die Hemmung verdoppelte sich nicht (200 ms fehlen)."; FEHLER=1; }
  grep -qa "Uhr mass\|Sekunden-Takt" "$S1" \
    || { sag "FEHLER: die Bremsung wurde nicht gegen die Uhr gehalten (weder gemessen noch Sekunden-Takt benannt)."; FEHLER=1; }
  # §13-Tor 4: Köder sind harmlos — erkennbare Attrappe, keine Sperre.
  grep -qa "Inhalt ist erkennbare Attrappe (true)" "$S1" \
    || { sag "FEHLER: der Köder-Inhalt ist nicht als Attrappe erkennbar."; FEHLER=1; }
  grep -qa "Tarpit bremst, sie spaerrt nicht" "$S1" \
    || { sag "FEHLER: der Leser wurde nach dem Treffer nicht weiterschreiben duerfen."; FEHLER=1; }
  # §13-Tor 2: umkehrbar — die Verwaltung entlässt und die Hemmung ist fort.
  grep -qa "Koederfeld: entlassen — $ROLLE Hemmung 200 ms → 0 ms" "$S1" \
    || { sag "FEHLER: die Entlassung hob die Hemmung nicht auf."; FEHLER=1; }
  grep -qaE "Verkettung ok \([^)]*Koederfeld" "$S1" \
    || { sag "FEHLER: das Koederfeld steht nicht als eigene Art im Report (Art-Kurzname fehlt?)."; FEHLER=1; }
  sag "Boot 1: $(grep -a 'Koederfeld: Lesegang' "$S1" | head -1 | cut -c1-96)"
fi

# ---- Boot 2: derselbe Köder auf der Scheibe, aber keine Hemmung im Speicher --
echo "== Boot 2 (Köder beständig, Hemmung flüchtig) =="
if ! koeder_boot boot2 taste; then
  sag "FEHLER: Boot 2 erreichte den Journal-Report nicht."
  FEHLER=1
else
  S2="$ARBEIT/serial-boot2.log"
  grep -qaF "$MARK_PANIK" "$S2" && { sag "FEHLER: Boot 2 meldete [PANIC]."; FEHLER=1; }
  grep -qa "liegt schon auf der Scheibe — kein zweites Auslegen" "$S2" \
    || { sag "FEHLER: der Lockvogel ueberlebte den Neustart nicht (oder wurde doppelt gelegt)."; FEHLER=1; }
  grep -qaF "Koederfeld: Treffer 1 — $ROLLE traf $KOEDER, Hemmung 50 ms" "$S2" \
    || { sag "FEHLER: Boot 2 begann nicht wieder bei der Grundhemmung (Tarpit war nicht fluechtig)."; FEHLER=1; }
  grep -qa "kein legitimer Pfad bremst" "$S2" \
    || { sag "FEHLER: auf Boot 2 bremste die Normal-Sitzung."; FEHLER=1; }
  grep -qa "kein Kollateralschaden" "$S2" \
    || { sag "FEHLER: auf Boot 2 leidet ein legitimer Pfad."; FEHLER=1; }
  grep -qE "Journal: [0-9]+ Eintrag.*Verkettung ok" "$S2" \
    || { sag "FEHLER: Boot-2-Report meldet keine 'Verkettung ok'."; FEHLER=1; }
  sag "Boot 2: $(grep -a 'liegt schon auf der Scheibe' "$S2" | head -1 | cut -c1-96)"
fi

# ---- Stand-Pruefung am Bild (dieselbe Lesebahn wie im Kernel) ---------------
echo "== Stand-Pruefung (State-Partition des Bildes) =="
if STAND=$(timeout 120 "$CARGO_HOME/bin/cargo" run -q --release -p ross-kernel \
    --example mappe_stand -- --bild "$PLATTE" --staat "$STAAT" --liste 2>&1); then
  printf '%s\n' "$STAND" | sed 's/^/  /'
  printf '%s' "$STAND" | grep -q "MAPPE: folgt=" \
    || { sag "FEHLER: die Mappe auf der Scheibe ist nicht lesbar."; FEHLER=1; }
  printf '%s' "$STAND" | grep -q "KOEDERFELD: 1 Lockvogel" \
    || { sag "FEHLER: das Koederfeld zaehlt auf der Scheibe nicht genau einen Lockvogel."; FEHLER=1; }
  printf '%s' "$STAND" | grep -qF "DATEI $KOEDER" \
    || { sag "FEHLER: der Lockvogel steht nicht im Verzeichnis der Scheibe."; FEHLER=1; }
  printf '%s' "$STAND" | grep -q "\[KOEDER\]" \
    || { sag "FEHLER: die Kennzeichnung [KOEDER] fehlt im Bild."; FEHLER=1; }
  printf '%s' "$STAND" | grep -qE "SPERRliste: (leer|keine geschrieben)" \
    || { sag "FEHLER: das Koederfeld hinterliess eine Sperre — es bremst nur."; FEHLER=1; }
  # Kein Akteur des Beweises wurde ausgesperrt: der Nutzer schrieb bis zuletzt.
  printf '%s' "$STAND" | grep -q "nutzer-akte-2.txt" \
    || { sag "FEHLER: die Nutzer-Akten sind nicht mehr auf der Scheibe."; FEHLER=1; }
else
  sag "FEHLER: mappe_stand lief nicht erfolgreich:"
  printf '%s\n' "$STAND" | tail -4 | sed 's/^/    /'
  FEHLER=1
fi

echo
if [[ $FEHLER -eq 0 ]]; then
  echo "KOEDERFELD QEMU: GRÜN — Lockvogel gelegt und getroffen, Tarpit bremste"
  echo "  (50/100/200 ms, Uhr gemessen), kein legitimer Pfad wurde gehemmt, die"
  echo "  Verwaltung entließ, und alles steht im Journal (docs/34 M16-2/S-6)."
else
  echo "KOEDERFELD QEMU: ABWEICHUNG — siehe die FEHLER-Zeilen oben."
fi
exit $FEHLER
