#!/usr/bin/env bash
# Ross M0: bootet ross-kernel.efi in der projekt-lokalen QEMU+OVMF-Umgebung
# (.tools/qemu, nur entpackt — nichts systemweit installiert).
#
# Nutzung:  scripts/boot-qemu.sh [--timeout SEK]
# Erfolg:   Banner-Zeile in .tools/boot/serial.log UND Bildschirm-Banner als
#           .tools/boot/screen.png (QEMU-Monitor-Screendump, keine GUI nötig).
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
BOOTWAIT=$(( TIMEOUT > 15 ? TIMEOUT - 10 : 10 ))

echo "== Kernel bauen (uefi-Target, .tools-Toolchain) =="
"$CARGO_HOME/bin/cargo" build --release --target x86_64-unknown-uefi \
  -p ross-kernel --features efi 2>&1 | tail -1

echo "== Ross-Testplatte bauen (GPT mit Root A/B + Scratch) =="
mkdir -p "$BOOT"
python3 "$ROSS/scripts/mkbtrfs.py" "$BOOT/btrfs.img" >/dev/null
"$CARGO_HOME/bin/cargo" run --release -q -p rossblk --example mkgpt -- "$BOOT/ross-disk.img" --btrfs "$BOOT/btrfs.img"

echo "== Fremd-Testplatte bauen (ESP + Windows/NTFS + WinRE + Linux/ext) =="
"$CARGO_HOME/bin/cargo" run --release -q -p rossblk --example mkgpt -- "$BOOT/fremd-disk.img" --fremd

echo "== NVMe-Testplatte bauen (Ross-Layout auf NVMe-Medium) =="
"$CARGO_HOME/bin/cargo" run --release -q -p rossblk --example mkgpt -- "$BOOT/nvme-disk.img" --btrfs "$BOOT/btrfs.img"

echo "== ESP-Image bauen =="
mkdir -p "$BOOT"
EFI="$ROSS/target/x86_64-unknown-uefi/release/ross-kernel.efi"
python3 "$ROSS/scripts/mkfat.py" "$BOOT/esp.img" "$EFI" EFI/BOOT/BOOTX64.EFI
cp -f "$PREFIX/usr/share/OVMF/OVMF_CODE_4M.fd" "$BOOT/"
cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_4M.fd" "$BOOT/OVMF_VARS_rw.fd"
rm -f "$BOOT/serial.log" "$BOOT/qmp.sock" "$BOOT/screen.ppm" "$BOOT/screen.png"

echo "== QEMU-Start (Screenshot nach ${BOOTWAIT}s, dann stoppen) =="
# -qmp (nicht -monitor): echter JSON-Protokoll-Sockel, den qmp-shot.py versteht.
"$PREFIX/usr/bin/qemu-system-x86_64" \
  -L "$PREFIX/usr/share/qemu" \
  -machine q35 -m 256 -display none -vga std -no-reboot -net none \
  -qmp "unix:$BOOT/qmp.sock,server=on,wait=off" \
  -serial file:"$BOOT/serial.log" \
  -drive if=pflash,format=raw,readonly=on,file="$BOOT/OVMF_CODE_4M.fd" \
  -drive if=pflash,format=raw,file="$BOOT/OVMF_VARS_rw.fd" \
  -drive format=raw,file="$BOOT/esp.img" \
  -drive format=raw,if=virtio,file="$BOOT/ross-disk.img" \
  -drive format=raw,if=virtio,file="$BOOT/fremd-disk.img" \
  -drive if=none,id=nvm0,format=raw,file="$BOOT/nvme-disk.img" \
  -device nvme,serial=ROSSNVME01,drive=nvm0 \
  ${ROSS_QEMU_EXTRA:-} &  # optionale Zusatz-argumente, z. B. -trace ...
QPID=$!
sleep "$BOOTWAIT"
# Screenshot ist Beiwerk — ein Fehler hier darf den Boot-Nachweis nicht kippen.
python3 "$ROSS/scripts/qmp-shot.py" "$BOOT/qmp.sock" "$BOOT/screen.ppm" "$BOOT/screen.png" \
  || echo "(Screenshot fehlgeschlagen — Boot-Prüfung läuft trotzdem)"
# Kernel laeuft in Endlosschleife (M0), also QEMU gezielt beenden: QMP quit, dann Signale.
python3 "$ROSS/scripts/qmp-shot.py" "$BOOT/qmp.sock" --quit 2>/dev/null || true
kill "$QPID" 2>/dev/null || true
for _ in 1 2 3 4 5; do kill -0 "$QPID" 2>/dev/null || break; sleep 1; done
kill -9 "$QPID" 2>/dev/null || true
wait "$QPID" 2>/dev/null || true

echo "== Serielle Ausgabe =="
cat "$BOOT/serial.log" 2>/dev/null || echo "(leer!)"
if grep -q "Long Mode erreicht" "$BOOT/serial.log" 2>/dev/null \
  && grep -q "Modul-Mechanismus: Selbsttest OK" "$BOOT/serial.log" 2>/dev/null \
  && grep -q "Speicher/GPT: Selbsttest OK (gpt+slot-plan+read-only-root+zram+scratch+btrfs)" "$BOOT/serial.log" 2>/dev/null \
  && grep -q "Ross-Layout" "$BOOT/serial.log" 2>/dev/null \
  && grep -q "MS basic data (Windows) — NTFS" "$BOOT/serial.log" 2>/dev/null \
  && grep -q "Linux-Daten (ext/xfs/btrfs ...) — ext2/3/4" "$BOOT/serial.log" 2>/dev/null \
  && grep -q "Inhalt: FAT" "$BOOT/serial.log" 2>/dev/null \
  && grep -q "eigener Treiber steht" "$BOOT/serial.log" 2>/dev/null \
  && grep -q "NVMe (eigen):.*Ross-Layout" "$BOOT/serial.log" 2>/dev/null \
  && grep -q "Btrfs-Root (Slot A)" "$BOOT/serial.log" 2>/dev/null \
  && grep -q "Schreibpfad OK" "$BOOT/serial.log" 2>/dev/null; then
  echo ">>> M0 ERFOLG: Ross-Kernel bootet unter UEFI, Selbsttests gruen, Ross-Testplatte + Fremd-Platte (Windows/Linux) erkannt, NVMe per eigenem Treiber gelesen und geschrieben, Btrfs-Root gemountet (Bildschirm: $BOOT/screen.png) <<<"
else
  echo ">>> Banner oder Selbsttest nicht gefunden — Kernel nicht korrekt gestartet <<<"
  exit 1
fi
