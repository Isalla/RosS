#!/usr/bin/env bash
# Ross M8-3 — VMX-Sonde unter echtem KVM, beide Flag-Lagen (docs/26).
#
# RosS faehrt seine VMX-Sonde (M6-1) NIE auf gut Glueck: erst CPUID.1:ECX[5],
# dann — und nur mit dieser Fahne — MSR-Ruehrung und VMXON. Dieser Beweis
# faehrt denselben Kernel UNTER realem KVM (nicht TCG) in beiden Lagen:
#   +vmx  -> VMX durchgereicht (nested): Sonde tritt in die Root (VMXON),
#            der Nested-Pfad laeuft ohne Kipp bis zum Ende.
#   -vmx  -> VMX am Gast-CPU maskiert: Sonde sagt sauber "kein VMX", ruehrt
#            KEIN einziges VMX-MSR an (sonst #GP), der Boot laeuft weiter.
# Pruefung JEDES Laufs:
#   1. Flag-Treue:  +vmx erreicht "VMXON geglueckt"; -vmx meldet "kein VMX"
#   2. kein Kipp:   Boot erreicht die feste End-Marke "Anmeldung vertagt"
#   3. keine Panik: kein [PANIC]: im seriellen Protokoll
#
# Ziel ist die Regression: die Sonde darf VMX nur mit Fahne anfassen, und der
# Nested-Pfad darf unter KVM nie den Boot kippen. TCG deckt "kein VMX" schon
# (stabilitaet.sh); dieser Harness haelt fest, was NUR echtes KVM prueft.
#
# Nutzung:  scripts/gastkvm.sh [N] [--timeout SEK]
#   N         Boote je Flag-Lage (Standard 5)
# Erfolg:   Exit 0 wenn beide Lagen N-mal gruen; Exit 1 bei Abweichung.
#   Exit 2  keine Umgebung fuer diesen Beweis (kein /dev/kvm) — keine Panik.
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
ARBEIT="$PROJEKT/.tmp/ross/m8/gastkvm"
mkdir -p "$ARBEIT"
BOOT="$ARBEIT"
DISK="$ROSS/.tools/boot/ross-disk.img"   # Ross-Platte: wie im Kaefig-Betrieb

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

# Echtes KVM ist Pflicht: dieser Harness vergleicht zwei KVM-Flag-Lagen. Ohne
# /dev/kvm faehrt er nichts — das ist keine Abweichung, sondern eine Umgebung,
# in der dieser Beweis nicht gefahren werden kann (TCG deckt M8-1, nicht M8-3).
if [[ ! -r /dev/kvm || ! -w /dev/kvm ]]; then
  echo "ABSAGE: /dev/kvm nicht lesbar/schreibbar — echtes KVM nicht verfuegbar."
  echo "        Dieser Beweis braucht echten Hypervisor-Rohr (devki hat ihn)."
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

# Marker (aus der echten EFI verifiziert).
MARK_ENDE="Anmeldung vertagt"      # Boot laeuft bis zum spaeten Login-Schritt
MARK_VMXON="VMXON geglueckt"       # Root erreicht — nur mit Fahne erlaubt
MARK_NOVMX="kein VMX am CPU"       # Fahne null — keine MSR-Ruehrung

# ---- Ein einzelner KVM-Boot; $1 = vmx_an|vmx_aus, $2 = Laufnummer -----------
# Erfolg (Exit 0): erwarteter Flag-Marker + End-Marke + keine Panik.
ein_kvm() {
  local lage="$1" i="$2" ser="$BOOT/kvm-$lage-$i.log" cpu erwart
  if [[ "$lage" == "vmx_an" ]]; then
    cpu="+vmx"; erwart="$MARK_VMXON"
  else
    cpu="-vmx"; erwart="$MARK_NOVMX"
  fi
  rm -f "$ser"
  timeout $(( WAIT + 20 )) "$PREFIX/usr/bin/qemu-system-x86_64" \
    -L "$PREFIX/usr/share/qemu" -machine q35,accel=kvm -cpu "host,$cpu" \
    -m 512 -display none -no-reboot -nic none \
    -serial file:"$ser" \
    -drive if=pflash,format=raw,readonly=on,file="$BOOT/OVMF_CODE_4M.fd" \
    -drive if=pflash,format=raw,file="$BOOT/OVMF_VARS_rw.fd" \
    -drive format=raw,file="$BOOT/esp.img" \
    -drive format=raw,file="$DISK",if=virtio >"$BOOT/qemu-$lage-$i.err" 2>&1 &
  local pid=$! erreicht=0
  for _ in $(seq 1 "$(( WAIT * 2 ))"); do
    if grep -qaF "$MARK_ENDE" "$ser" 2>/dev/null; then erreicht=1; break; fi
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.5
  done
  sleep 1  # Rest-Protokoll nachlaufen lassen
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true

  # Bewerten: Panik > Flag-Treue > End-Marke.
  if grep -qaF '[PANIC]:' "$ser" 2>/dev/null; then
    URTEIL="PANIK"
  elif ! grep -qaF "$erwart" "$ser" 2>/dev/null; then
    # Falsches Verhalten fuer diese Flag-Lage benennen.
    if [[ "$lage" == "vmx_an" ]]; then
      URTEIL="+vmx: VMXON nicht erreicht (Fahne durchgereicht, aber Root nicht betreten)"
    else
      if grep -qaF "$MARK_VMXON" "$ser" 2>/dev/null; then
        URTEIL="-vmx: VMXON trotz maskierter Fahne — Sonde ruehrt VMX ohne Fahne an!"
      else
        URTEIL="-vmx: kein klares 'kein VMX'-Urteil der Sonde"
      fi
    fi
  elif [[ $erreicht -eq 0 ]]; then
    URTEIL="Boot erreichte die End-Marke nicht (Kipp/Haengen nach der Sonde)"
  else
    URTEIL=""
  fi
  [[ -z "$URTEIL" ]]
}

# ---- Beide Lagen N-mal + Journal --------------------------------------------
JOURNAL="$ARBEIT/kvm-journal.md"
{
  echo "# M8-3 VMX-Sonde unter KVM — Journal"
  echo
  echo "- Lauf: $(date -u +%FT%TZ) · N=$N je Lage · Timeout=${TIMEOUT}s"
  echo "- Kernel-Hash: $(sha256sum "$EFI" | cut -c1-16)"
  echo "- nested: $(cat /sys/module/kvm_intel/parameters/nested 2>/dev/null || echo '?')"
  echo
} > "$JOURNAL"

fehl=0
echo "== VMX-Sonde unter KVM: N=$N je Lage (vmx_an / vmx_aus) =="
for lage in vmx_an vmx_aus; do
  case "$lage" in
    vmx_an)  sag="+vmx  (VMX sichtbar)" ;;
    vmx_aus) sag="-vmx  (VMX maskiert)" ;;
  esac
  for i in $(seq 1 "$N"); do
    if ein_kvm "$lage" "$i"; then
      printf '  %-22s Lauf %2d/%d  GRUEN\n' "$sag" "$i" "$N"
    else
      fehl=$((fehl + 1))
      printf '  %-22s Lauf %2d/%d  FEHLER: %s\n' "$sag" "$i" "$N" "$URTEIL"
      {
        echo "## Ausreisser: $lage Lauf $i"
        echo "- Urteil: $URTEIL"
        echo "- Protokoll: .tmp/ross/m8/gastkvm/kvm-$lage-$i.log"
        echo
      } >> "$JOURNAL"
    fi
  done
done

echo
if [[ $fehl -eq 0 ]]; then
  echo "== GRUEN: beide KVM-Lagen $N-mal — mit Fahne Root erreicht, ohne Fahne kein MSR-Griff, nie ein Kipp. =="
  exit 0
else
  echo "== JOURNAL: $JOURNAL =="
  echo "== $fehl Lauf/Laeufe mit Befund — siehe Journal. =="
  exit 1
fi
