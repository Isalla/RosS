#!/usr/bin/env bash
# Ross M0: bootet ross-kernel.efi in der projekt-lokalen QEMU+OVMF-Umgebung
# (.tools/qemu, nur entpackt — nichts systemweit installiert).
#
# Nutzung:  scripts/boot-qemu.sh [--timeout SEK]
# Erfolg:   Banner-Zeile in .tools/boot/serial.log
set -euo pipefail

ROSS="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PREFIX="$ROSS/.tools/qemu"
BOOT="$ROSS/.tools/boot"
export LD_LIBRARY_PATH="$PREFIX/usr/lib/x86_64-linux-gnu"
export RUSTUP_HOME="$ROSS/.tools/rustup"
export CARGO_HOME="$ROSS/.tools/cargo"
unset RUSTUP_TOOLCHAIN

TIMEOUT=40
[[ "${1:-}" == "--timeout" ]] && TIMEOUT="$2"

echo "== Kernel bauen (uefi-Target, .tools-Toolchain) =="
"$PREFIX/../cargo/bin/cargo" build --release --target x86_64-unknown-uefi \
  -p ross-kernel --features efi 2>&1 | tail -1

echo "== ESP-Image bauen =="
mkdir -p "$BOOT"
EFI="$ROSS/target/x86_64-unknown-uefi/release/ross-kernel.efi"
python3 "$ROSS/scripts/mkfat.py" "$BOOT/esp.img" "$EFI" EFI/BOOT/BOOTX64.EFI
cp -f "$PREFIX/usr/share/OVMF/OVMF_CODE_4M.fd" "$BOOT/"
cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_4M.fd" "$BOOT/OVMF_VARS_rw.fd"

echo "== QEMU-Start (Timeout ${TIMEOUT}s) =="
set +e
timeout --signal=KILL "$TIMEOUT" "$PREFIX/usr/bin/qemu-system-x86_64" \
  -L "$PREFIX/usr/share/qemu" \
  -machine q35 -m 256 -display none -vga none -no-reboot -net none \
  -serial file:"$BOOT/serial.log" \
  -drive if=pflash,format=raw,readonly=on,file="$BOOT/OVMF_CODE_4M.fd" \
  -drive if=pflash,format=raw,file="$BOOT/OVMF_VARS_rw.fd" \
  -drive format=raw,file="$BOOT/esp.img"
rc=$?
set -e
# Timeout (= Kernel laeuft noch, M0 gewuenscht) ist Erfolg, alles andere nicht
if [[ $rc -ne 124 && $rc -ne 137 ]]; then
  echo "QEMU exit $rc — FEHLER"; tail -20 "$BOOT/serial.log" 2>/dev/null; exit $rc
fi

echo "== Serielle Ausgabe =="
cat "$BOOT/serial.log" 2>/dev/null || echo "(leer!)"
if grep -q "Long Mode erreicht" "$BOOT/serial.log" 2>/dev/null; then
  echo ">>> M0 ERFOLG: Ross-Kernel bootet unter UEFI <<<"
else
  echo ">>> Banner nicht gefunden — Kernel wurde nicht gestartet <<<"
  exit 1
fi
