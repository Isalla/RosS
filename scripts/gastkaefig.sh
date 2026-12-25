#!/usr/bin/env bash
# Ross M8-2 — Gast-Kaefig (docs/26).
#
# Beweist den eingebauten Hypervisor-Kaefig UNTER Virtualisierung: RosS laeuft
# als KVM-Gast mit durchgereichtem VMX (nested-KVM) und faehrt selbst seinen
# Demo-Gast — dreimal hintereinander im selben Boot:
#   Sitz 1 gesund   -> Gast malt, Herzschlag wachst      (beweis 1)
#   Sitz 2 kaputt   -> Einstieg im Niemandsland, Gast    (Ausnahme/EPT, benannt)
#                       stirbt; der Wirt ueberlebt sauber
#   Sitz 3 gesund   -> naechster Gast startet wieder      (beweis 1)
# Pruefung JEDES Laufs:
#   1. Kaefig-Urteil:  "Gast-Kaefig: 3/3" — gesund/isoliert/gesund
#   2. keine Panik:    kein [PANIC]: im seriellen Protokoll
#   3. kein Leck:      nach drei vollen VMXON-Sitzen mit je vollem Teardown
#                      faehrt Sitz 3 gesund durch (sonst waere er blockiert)
#
# Ziel ist die Wiederholbarkeit des Kaefigs, nicht die schwere A/B-Bahn. Ein
# Lauf ohne nested-KVM ist kein Flake, sondern eine klare Absage (Exit 2).
#
# Nutzung:  scripts/gastkaefig.sh [N] [--timeout SEK]
#   N         Kaefig-Boote hintereinander (Standard 5)
# Erfolg:   Exit 0 wenn alle Laeufe "3/3" und panic-frei; Exit 1 bei Abweichung.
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
ARBEIT="$PROJEKT/.tmp/ross/m8/gastkaefig"
mkdir -p "$ARBEIT"
BOOT="$ARBEIT"
DISK="$ROSS/.tools/boot/ross-disk.img"   # enthaelt /guest.bin (mkbtrfs webt ihn ein)

# Argumente
N=5
TIMEOUT=45
while [[ $# -gt 0 ]]; do
  case "$1" in
    --timeout) TIMEOUT="$2"; shift 2 ;;
    ''|*[!0-9]*) shift ;;
    *) N="$1"; shift ;;
  esac
done
WAIT="$TIMEOUT"

# nested-KVM ist Pflicht: ohne /dev/kvm rw (und VMX am Wirt) sieht RosS kein
# echtes VMX, der Kaefig-Pfad laeuft nie — das ist keine Abweichung, sondern
# eine Umgebung, in der dieser Beweis nicht gefahren werden kann.
if [[ ! -r /dev/kvm || ! -w /dev/kvm ]]; then
  echo "ABSAGE: /dev/kvm nicht lesbar/schreibbar — nested-KVM nicht verfuegbar."
  echo "        Dieser Beweis braucht echten Hypervisor-Rohr (devki hat ihn)."
  exit 2
fi
if ! grep -qE -m1 '\b(vmx|svm)\b' /proc/cpuinfo; then
  echo "ABSAGE: kein VMX/SVM am Wirt-CPU — nested-KVM nicht moeglich."
  exit 2
fi
[[ -f "$DISK" ]] || { echo "FEHLER: Ross-Platte $DISK fehlt (vorher boot-qemu.sh)."; exit 2; }

# ---- Vorarbeit: Kernel + ESP einmal bauen (die Bilder bleiben liegen) --------
echo "== Kernel bauen (uefi-Target) =="
"$CARGO_HOME/bin/cargo" build --release --target x86_64-unknown-uefi \
  -p ross-kernel --features efi 2>&1 | tail -1
EFI="$ROSS/target/x86_64-unknown-uefi/release/ross-kernel.efi"
[[ -f "$EFI" ]] || { echo "FEHLER: $EFI nicht gefunden"; exit 2; }
python3 "$ROSS/scripts/mkfat.py" "$BOOT/esp.img" "$EFI" EFI/BOOT/BOOTX64.EFI >/dev/null
cp -f "$PREFIX/usr/share/OVMF/OVMF_CODE_4M.fd" "$BOOT/"
cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_4M.fd" "$BOOT/OVMF_VARS_rw.fd"

# Kaefig- und Panik-Marker (aus der echten EFI verifiziert).
MARK_KAEFIG="Gast-Kaefig: 3/3"
MARK_ABW="Gast-Kaefig: Abweichung"

# ---- Ein einzelner Kaefig-Boot: 0=gruen (3/3, kein Panic) -------------------
ein_kaefig() {
  local i="$1" ser="$BOOT/kaefig-$i.log"
  rm -f "$ser"
  timeout $(( WAIT + 20 )) "$PREFIX/usr/bin/qemu-system-x86_64" \
    -L "$PREFIX/usr/share/qemu" -machine q35,accel=kvm -cpu host,+vmx \
    -m 512 -display none -no-reboot -nic none \
    -serial file:"$ser" \
    -drive if=pflash,format=raw,readonly=on,file="$BOOT/OVMF_CODE_4M.fd" \
    -drive if=pflash,format=raw,file="$BOOT/OVMF_VARS_rw.fd" \
    -drive format=raw,file="$BOOT/esp.img" \
    -drive format=raw,file="$DISK",if=virtio >"$BOOT/qemu-$i.err" 2>&1 &
  local pid=$! erreicht=0 abweichung=0
  for _ in $(seq 1 "$(( WAIT * 2 ))"); do
    if grep -qF "$MARK_KAEFIG" "$ser" 2>/dev/null; then erreicht=1; break; fi
    if grep -qF "$MARK_ABW" "$ser" 2>/dev/null; then abweichung=1; break; fi
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.5
  done
  sleep 1  # Rest-Protokoll nachlaufen lassen
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true

  # Bewerten
  if grep -qF '[PANIC]:' "$ser" 2>/dev/null; then
    URTEIL="PANIK"
  elif [[ $erreicht -eq 1 ]]; then
    URTEIL=""
  elif [[ $abweichung -eq 1 ]]; then
    URTEIL="Kaefig-Urteil: Abweichung (kein 3/3)"
  else
    # kein Marker: frueh zu Ende oder Haengen — Grund benennen
    if grep -qF 'VMX-Sonde (M6-1): kein VMX' "$ser" 2>/dev/null; then
      URTEIL="kein VMX (nested-KVM ohne VMX-Durchreichung)"
    elif grep -qF 'VMXON geglueckt' "$ser" 2>/dev/null; then
      URTEIL="Root erreicht, aber kein Kaefig-Urteil (Haengen/Abbruch)"
    else
      URTEIL="kein VMXON (Sonde/Gast-Pfad nicht erreicht)"
    fi
  fi
  [[ -z "$URTEIL" ]]
}

# ---- Kaefig N-mal + Journal --------------------------------------------------
JOURNAL="$ARBEIT/kaefig-journal.md"
{
  echo "# M8-2 Gast-Kaefig — Journal"
  echo
  echo "- Lauf: $(date -u +%FT%TZ) · N=$N · Timeout=${TIMEOUT}s"
  echo "- Kernel-Hash: $(sha256sum "$EFI" | cut -c1-16)"
  echo "- Wirt: $(grep -oE -m1 'model name.*' /proc/cpuinfo | cut -c13-)"
  echo
} > "$JOURNAL"

fehl=0
echo "== Gast-Kaefig (nested-KVM): N=$N =="
for i in $(seq 1 "$N"); do
  if ein_kaefig "$i"; then
    ur=$(grep -aoE 'Gast-Kaefig: gesund1=[a-z]+ isoliert=[a-z]+ gesund2=[a-z]+' "$BOOT/kaefig-$i.log" | head -1)
    printf '  Lauf %2d/%d  GRUEN  %s\n' "$i" "$N" "$ur"
  else
    fehl=$((fehl + 1))
    printf '  Lauf %2d/%d  FEHLER: %s\n' "$i" "$N" "$URTEIL"
    {
      echo "## Ausreisser: Lauf $i"
      echo "- Urteil: $URTEIL"
      echo "- Protokoll: .tmp/ross/m8/gastkaefig/kaefig-$i.log"
      echo
    } >> "$JOURNAL"
  fi
done

echo
if [[ $fehl -eq 0 ]]; then
  echo "== GRUEN: Kaefig $N-mal — gesunder Gast, kaputter isoliert, naechster Gast startet, kein Panic. =="
  exit 0
else
  echo "== JOURNAL: $JOURNAL =="
  echo "== $fehl Lauf/Laeufe mit Befund — siehe Journal. =="
  exit 1
fi
