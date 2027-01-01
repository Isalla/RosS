#!/usr/bin/env bash
# Ross M18-2 — Ross' eigene USB-Tastatur unter QEMU: xHCI-Beweis am Login.
#
# Was dieser Harness zeigt (docs/36, M18-2-Abnahme), und nur was er zeigt:
#   Bindung  Ross' eigener xHCI-Treiber (Crate rossusb) bindet den
#      qemu-xhci-Controller (1b36:000d) ueber PciIo und die Schleuse,
#      faehrt HCRST, Ringe und Port-Reset selbst und nimmt die HID-Tastatur
#      im Boot-Protokoll in Betrieb — die Zeile "Ross' xHCI steht" beweist
#      die Bindung, nicht die Firmware.
#   Eingabe  Gebundene USB-Tastatur ist maßgeblich: jeder Anschlag meldet
#      eine benannte Logzeile ueber Ross' xHCI — im Namenfeld mit Zeichen,
#      im Kennwortfeld maskiert (nur der Anschlag, nie das Zeichen).
#      ConIn wird waehrend der Bindung nicht gelesen; endet der Pfad,
#      nennt ihn die Konsole und faellt auf den Fallback — der Harness
#      verlangt das Ausbleiben dieses Endes.
#   Geheimnis Das getippte Kennwort darf im Protokoll nirgends stehen.
#   Ziel     Anmeldung als anna (Admin) gelingt ausschliesslich ueber den
#      eigenen Treiberpfad: "Login: anna (Admin) angemeldet."
#
# Nutzung:  scripts/usbhid-qemu.sh [--timeout SEK]   (ROSS_KVM=1 wie ueblich)
# Erfolg:   Exit 0 bei vollem Beweis; Exit 1, wenn eine Zeile fehlt.
set -euo pipefail
cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

ROSS="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PREFIX="$ROSS/.tools/qemu"
ARBEIT="$ROSS/.tools/usbhid"
export LD_LIBRARY_PATH="$PREFIX/usr/lib/x86_64-linux-gnu"
export RUSTUP_HOME="$ROSS/.tools/rustup"
export CARGO_HOME="$ROSS/.tools/cargo"
unset RUSTUP_TOOLCHAIN

TIMEOUT=480
[[ "${1:-}" == "--timeout" ]] && TIMEOUT="$2"

echo "== Kernel bauen (uefi-Target, .tools-Toolchain) =="
"$CARGO_HOME/bin/cargo" build --release --target x86_64-unknown-uefi \
  -p ross-kernel --features efi 2>&1 | tail -1

echo "== Testplatte bauen (Ross-Layout mit Kontentop, Paketen, login.wav) =="
mkdir -p "$ARBEIT"
python3 "$ROSS/scripts/mkbtrfs.py" --login "$ROSS/scripts/fixtures/login.wav" --pakete \
  "$ARBEIT/btrfs.img" >/dev/null
"$CARGO_HOME/bin/cargo" run --release -q -p rossinstall --example plattenbauer -- \
  "$ARBEIT/login-disk.img" --groesse 32 --bild "$ARBEIT/btrfs.img" \
  --admin anna/sicher-geheim --nutzer bob/standard/klein-1234

echo "== ESP bauen =="
EFI="$ROSS/target/x86_64-unknown-uefi/release/ross-kernel.efi"
python3 "$ROSS/scripts/mkfat.py" "$ARBEIT/esp.img" "$EFI" EFI/BOOT/BOOTX64.EFI
cp -f "$PREFIX/usr/share/OVMF/OVMF_CODE_4M.fd" "$ARBEIT/"
cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_4M.fd" "$ARBEIT/OVMF_VARS_rw.fd"
rm -f "$ARBEIT/serial.log" "$ARBEIT/qemu.log" "$ARBEIT/qmp.sock"

SER="$ARBEIT/serial.log"
QMP="unix:$ARBEIT/qmp.sock,server=on,wait=off"

# Maschinenbasis wie ueblich: ohne Schalter TCG, mit ROSS_KVM=1 echtes KVM.
QEMU_MASCHINE=(-machine q35)
if [[ "${ROSS_KVM:-0}" == "1" ]]; then
  QEMU_MASCHINE=(-machine q35,accel=kvm -cpu host,+vmx)
fi

# Der USB-Aufbau ist der Beweis selbst: ein qemu-xhci traegt die usb-Tastatur,
# kein i8042-Geraet wird angehaengt. Was Ross tippt, sieht er nur ueber
# Ross' eigenen Treiber — die Firmware hat den Controller mit HCRST
# verloren; dass ihr ConIn-Pfad schweigt, ist Absicht (docs/36).
echo "== Boot mit qemu-xhci + usb-kbd =="
"$PREFIX/usr/bin/qemu-system-x86_64" \
  -L "$PREFIX/usr/share/qemu" \
  "${QEMU_MASCHINE[@]}" -m 512 -display none -vga std -no-reboot \
  -qmp "$QMP" \
  -serial file:"$SER" \
  -drive if=pflash,format=raw,readonly=on,file="$ARBEIT/OVMF_CODE_4M.fd" \
  -drive if=pflash,format=raw,file="$ARBEIT/OVMF_VARS_rw.fd" \
  -drive format=raw,file="$ARBEIT/esp.img" \
  -drive format=raw,file="$ARBEIT/login-disk.img",if=virtio \
  -audiodev none,id=n0 -device intel-hda -device hda-duplex,audiodev=n0 \
  -netdev user,id=lan0 -device e1000,netdev=lan0,romfile= \
  -device qemu-xhci,id=xhci -device usb-kbd,bus=xhci.0,port=1 \
  ${ROSS_QEMU_EXTRA:-} \
  >/dev/null 2>"$ARBEIT/qemu.log" &
pid=$!

# Kausale Phasen — erst die Zeile sehen, dann tippen (10-ms-Poll, 60-ms-Takt).
abwarten() { # $1 Muster, $2 Sekunden — 0 wenn erreicht
  local muster="$1" grenze="$2" warte=0
  while [ "$warte" -lt "$grenze" ]; do
    grep -qaF "$muster" "$SER" 2>/dev/null && return 0
    kill -0 "$pid" 2>/dev/null || return 2
    sleep 1; warte=$(( warte + 1 ))
  done
  return 1
}

phase() { # $1 Name, $2 Muster, $3 Sekunden — Erfolgsmeldung oder Abbruch
  if abwarten "$2" "$3"; then
    echo "  Ross: $1"
  else
    echo "  WARTENZEIT ueberschritten: $1 (Muster: $2)"
  fi
}

phase "Ross' xHCI steht (Bindung)" "Ross' xHCI steht" 260
phase "Konsent-Karte wartet" "Antwort j oder n" 120
python3 "$ROSS/scripts/qmp-tippen.py" "$ARBEIT/qmp.sock" \
  --serial "$SER" --pro-anschlag "ueber Ross' xHCI" --wort j || \
  echo "  (Konsent-Taste nicht uebergeben)"
phase "Anschlagtafel offen" "Anschlagtafel offen" 300
python3 "$ROSS/scripts/qmp-tippen.py" "$ARBEIT/qmp.sock" \
  --serial "$SER" --pro-anschlag "ueber Ross' xHCI" \
  --wort anna --ret --wort sicher-geheim --ret || \
  echo "  (Anmeldung nicht getippt)"
phase "Anmeldung angemeldet" "anna (Admin) angemeldet" 150

sleep 2 # Rest-Protokoll nachlaufen lassen
kill "$pid" 2>/dev/null || true
wait "$pid" 2>/dev/null || true

FEHLER=0
sag() { printf '  %s\n' "$1"; FEHLER=1; }

[[ -s "$SER" ]] || { sag "FEHLER: $SER bleibt leer — der Gast meldet nichts."; exit 1; }
grep -qaF "[PANIC]:" "$SER" && { sag "FEHLER: der Boot meldete [PANIC]."; FEHLER=1; }

# ---- Bindung: Ross' eigener Treiber, nicht die Firmware ----------------------
grep -qaE "USB-Tastatur \(1b36:000d\): Ross' xHCI steht" "$SER" \
  || sag "FEHLER: der qemu-xhci (1b36:000d) bindete nicht ueber Ross' eigenen Treiber."
grep -qaF "Ross' Pfad endet" "$SER" \
  && sag "FEHLER: Ross' USB-Pfad endete unterwegs (ConIn-Fallback angesprungen)."

# ---- Eingabe: benannte Logzeile je Anschlag, Kennwort maskiert ---------------
SICHTBAR=$(grep -ac "ueber Ross' xHCI (Usage" "$SER" || true)
MASKIERT=$(grep -ac "Anschlag ueber Ross' xHCI (maskiert)" "$SER" || true)
[ "${SICHTBAR:-0}" -ge 4 ] \
  || sag "FEHLER: nur ${SICHTBAR:-0} benannte Anschlaege im Namenfeld (erwartet: 'anna')."
[ "${MASKIERT:-0}" -ge 12 ] \
  || sag "FEHLER: nur ${MASKIERT:-0} maskierte Anschlaege im Kennwortfeld (erwartet: >=13)."

# ---- Geheimnis: das Kennwort steht in keinem Protokoll ------------------------
grep -qaF "sicher-geheim" "$SER" \
  && sag "FEHLER: das Kennwort ist im Protokoll gelandet."

# ---- Ziel: Anmeldung ueber den eigenen Pfad ----------------------------------
grep -qaF "Login: anna (Admin) angemeldet." "$SER" \
  || sag "FEHLER: die Anmeldung ueber Ross' xHCI gelang nicht."

echo "== Konsolenauszug =="
grep -aE 'USB(:|-|‑)?(Tastatur|-Suche)?:|Paket: Konsent|Login:' "$SER" | head -n 24

if [[ $FEHLER -eq 0 ]]; then
  echo "USB-HID-Beweis: BESTANDEN — $SICHTBAR sichtbare und $MASKIERT maskierte Anschlaege ueber Ross' xHCI."
  exit 0
else
  echo "USB-HID-Beweis: FEHLER — siehe Liste oben. Protokoll: $SER"
  exit 1
fi
