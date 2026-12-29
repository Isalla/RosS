#!/usr/bin/env bash
# Ross M17-2 — der Gerätetausch-Beweis unter QEMU: der Slot entscheidet nicht, die Bindung.
#
# Was dieser Harness zeigt (docs/35, M17-2-Abnahme), und nur was er zeigt:
#   Vertauschung  Zwei Netze — e1000 (8086:100e) und virtio-net (1af4:1000) —
#      laufen in zwei Bootes mit vertauschten PCI-Slots (03 <-> 08). Beide
#      zeigen Klasse 02h/00h und binden daher in beiden Läufen als 'netz':
#      dieselbe Bindung erkennt beide Geräte, gleichgültig wo sie stecken.
#   Fähigkeit     Ross' gebauter Netz-Code ist e1000-Erkenntnis. Für virtio-net
#      bleibt die Fähigkeits-Absage — benannt im Log (S-3), nie ein Blindgriff
#      in fremde Register. Kein einziger Treiber-Griff gilt einem Gerät ohne
#      Fähigkeits-Zeile.
#   Zuordnung     Die Menge der Zuordnungen (Kennung -> Treiber oder „ohne")
#      ist über beide Läufe identisch, obwohl die Slots wandern. Das Inventar
#      ist die einzige Bootsentscheidung — die Treiber-Schleifen deuten nichts
#      mehr selbst (§17).
#   Boot          Nach der Schau läuft der normale Boot bis zum Journal-Report
#      durch; das Inventar bricht den Boot nicht.
#
# Nutzung:  scripts/tausch-qemu.sh [--timeout SEK]
# Erfolg:   Exit 0 wenn Tausch und Zuordnung grün sind; Exit 1 bei Abweichung;
#           Exit 2 wenn die Umgebung fehlt — keine Panik.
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
ARBEIT="$PROJEKT/.tmp/ross/m17/tausch"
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

echo "== ESP und Blindplatte bauen =="
python3 "$ROSS/scripts/mkfat.py" "$ARBEIT/esp.img" "$EFI" EFI/BOOT/BOOTX64.EFI >/dev/null
truncate -s 16M "$ARBEIT/nvme.img"
cp -f "$PREFIX/usr/share/OVMF/OVMF_CODE_4M.fd" "$ARBEIT/"

FEHLER=0
sag() { printf '  %s\n' "$1"; FEHLER=1; }

# Ein Boot mit festgenagelten Slots: $2 = e1000-Adresse, $3 = virtio-Adresse.
# Ein vereinzeltes Verhungern des Boots (QEMU/Umwelt) ist kein Beweis — ein
# echter Rückschlag wiederholt sich, darum darf jeder Lauf einmal anlaufen.
bootlauf() {
  local name="$1" e1k="$2" vio="$3"
  local versuch ser
  for versuch in 1 2; do
    if boot_versuch "$name" "$e1k" "$vio" "$versuch"; then return 0; fi
    [[ $versuch -eq 1 ]] && echo "  Hinweis: Boot '$name' Versuch 1 unvollständig — Versuch 2 läuft an."
  done
  sag "FEHLER: Boot '$name' erreichte auch im zweiten Versuch nicht den Journal-Report — Panik oder Verhungern, siehe $name-serial.log."
  return 1
}

boot_versuch() {
  local name="$1" e1k="$2" vio="$3" versuch="$4"
  local ser="$ARBEIT/$name-serial.log"
  rm -f "$ser" "$ARBEIT/$name-qemu.log"
  cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_4M.fd" "$ARBEIT/$name-vars.fd"
  echo "== Boot '$name' (Versuch $versuch): e1000@${e1k} virtio-net@${vio} =="
  "$PREFIX/usr/bin/qemu-system-x86_64" \
    -L "$PREFIX/usr/share/qemu" \
    -machine q35,accel=kvm -cpu host,+vmx \
    -m 512 -display none -vga std -no-reboot \
    -serial file:"$ser" \
    -drive if=pflash,format=raw,readonly=on,file="$ARBEIT/OVMF_CODE_4M.fd" \
    -drive if=pflash,format=raw,file="$ARBEIT/$name-vars.fd" \
    -drive format=raw,file="$ARBEIT/esp.img" \
    -drive if=none,id=nvm,format=raw,file="$ARBEIT/nvme.img" \
    -device nvme,serial=ross,drive=nvm,addr=0x02,romfile= \
    -netdev user,id=n0 -device e1000,netdev=n0,addr="$e1k",romfile= \
    -netdev user,id=n1 -device virtio-net-pci,netdev=n1,addr="$vio",romfile= \
    -device ich9-usb-ehci1,id=usb,addr=0x04,romfile= \
    -device ich9-usb-uhci1,masterbus=usb.0,firstport=0,addr=0x05,romfile= \
    -device secondary-vga,addr=0x06,romfile= \
    -audiodev none,id=n0 -device intel-hda,addr=0x07,romfile= -device hda-duplex,audiodev=n0 \
    >/dev/null 2>"$ARBEIT/$name-qemu.log" &
  local pid=$! erreicht=0 waited=0
  for _ in $(seq 1 $(( TIMEOUT * 5 ))); do
    grep -qaF "Verkettung ok" "$ser" 2>/dev/null && { erreicht=1; break; }
    kill -0 "$pid" 2>/dev/null || break
    if [[ $waited -eq 200 && ! -s "$ser" ]]; then
      echo "  Hinweis: $ser bleibt leer — der Gast meldet nichts (Firmware?)."
      break
    fi
    sleep 0.2; waited=$(( waited + 1 ))
  done
  sleep 1  # Rest-Protokoll nachlaufen lassen
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  [[ $erreicht -eq 1 ]] || return 1
  ! grep -qaF "[PANIC]:" "$ser"
}

# Die Zuordnungs-Menge: Kennung -> Treiber (oder „ohne"), ohne Slot-Angabe —
# denn genau die Slot-Freiheit ist ja der Beweis.
zuordnung() {
  grep -aE '^  [0-9a-f]{2}:[0-9a-f]{2}\.[0-9a-f] ' "$1" | awk '
    {
      paar = ""
      for (i = 1; i <= NF; i++) if ($i ~ /^[0-9a-f]{4}:[0-9a-f]{4}$/) paar = $i
      if (match($0, /Treiber '\''[a-z]+'\''/)) t = substr($0, RSTART + 9, RLENGTH - 10)
      else t = "(ohne)"
      print paar, t
    }' | sort
}

# ---- Lauf A: e1000 in Slot 03, virtio-net in Slot 08 ------------------------
bootlauf tausch-a 0x03 0x08
SER="$ARBEIT/tausch-a-serial.log"
grep -qaE '^  00:03\.0 8086:100e .*Treiber '\''netz'\''' "$SER" \
  || sag "FEHLER: Lauf A — e1000 an 00:03.0 bindete nicht als 'netz'."
grep -qaE '^  00:08\.0 1af4:1000 .*Treiber '\''netz'\''' "$SER" \
  || sag "FEHLER: Lauf A — virtio-net an 00:08.0 bindete nicht als 'netz'."
zuordnung "$SER" > "$ARBEIT/zuo-a.txt"

# ---- Lauf B: vertauscht — virtio-net in Slot 03, e1000 in Slot 08 -----------
bootlauf tausch-b 0x08 0x03
SER="$ARBEIT/tausch-b-serial.log"
grep -qaE '^  00:03\.0 1af4:1000 .*Treiber '\''netz'\''' "$SER" \
  || sag "FEHLER: Lauf B — virtio-net an 00:03.0 bindete nicht als 'netz'."
grep -qaE '^  00:08\.0 8086:100e .*Treiber '\''netz'\''' "$SER" \
  || sag "FEHLER: Lauf B — e1000 an 00:08.0 bindete nicht als 'netz'."
zuordnung "$SER" > "$ARBEIT/zuo-b.txt"

# ---- Beide Läufe: Bindung erkennt beide, die Fähigkeit scheidet --------------
for lauf in tausch-a tausch-b; do
  SER="$ARBEIT/$lauf-serial.log"
  grep -qaE '^pci: [0-9]+ PciIo-Handles gelesen, 0 verworfen\.[[:space:]]*$' "$SER" \
    || sag "FEHLER: $lauf — der PciIo-Walk verwarf Handles oder meldete nicht."
  grep -qaE '^Inventar: [0-9]+ Geraete, [0-9]+ gebunden — .*netz 2' "$SER" \
    || sag "FEHLER: $lauf — die Zusammenfassung zählt nicht zwei 'netz'-Geräte."
  grep -qaF "1af4:1000 am Ort" "$SER" && grep -qaF "kann diesen Chip nicht treiben" "$SER" \
    || sag "FEHLER: $lauf — die Fähigkeits-Absage für virtio-net fehlt (S-3: kein Fehlweg schweigt)."
  grep -qaF "Netz (8086:100e): eigener Treiber steht" "$SER" \
    || sag "FEHLER: $lauf — der e1000 wurde nicht gefahren, obwohl gebaut und fähig."
  grep -qaF "Netz (1af4" "$SER" \
    && sag "FEHLER: $lauf — der Netz-Treiber griff in virtio-net — blind, ohne Fähigkeits-Zeile!"
done

# ---- Zuordnungs-Invarianz: vertauschte Slots, dieselbe Zuordnung -------------
if ! diff -q "$ARBEIT/zuo-a.txt" "$ARBEIT/zuo-b.txt" >/dev/null; then
  sag "FEHLER: die Zuordnung wandert mit dem Slot — sie darf nur der Bindung folgen."
  diff "$ARBEIT/zuo-a.txt" "$ARBEIT/zuo-b.txt" | sed 's/^/      /'
fi

echo
echo "== Zuordnung (Kennung -> Treiber), beide Läufe =="
sed 's/^/  /' "$ARBEIT/zuo-a.txt"
echo

if [[ $FEHLER -eq 0 ]]; then
  echo "GERAETE-TAUSCH QEMU: GRÜN — e1000 und virtio-net binden in beiden"
  echo "  Slot-Lagen als 'netz' (dieselbe Bindung), der gebaute Treiber fährt"
  echo "  nur den e1000, für virtio-net steht die Absage benannt im Log, und"
  echo "  die Zuordnungs-Menge ist über beide Läufe identisch (docs/35 M17-2)."
else
  echo "GERAETE-TAUSCH QEMU: ABWEICHUNG — siehe die FEHLER-Zeilen oben."
fi
exit $FEHLER
