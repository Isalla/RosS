#!/usr/bin/env bash
# Ross M14-2 — Ereignisjournal am echten Medium: Boot-Beweis unter echtem KVM.
#
# Was dieser Harness zeigt (docs/32, M14-2-Abnahme), und nur was er zeigt:
#   V1  Ein Depot mit einem ABSICHTLICH falsch signierten Paket (mkupdate.py
#       --falsch: richtiger Verleger-Schluessel, fremder Signatur-Same) wird von
#       der Ausführungspforte abgewiesen — der Grund ist eine echte
#       Signaturentwarnung, keine Laengen- oder Endungsdeutung (§17). Seit
#       M15-2 ist dieser Fund eine Vertrauenssache: er steht als
#       „Start aus fremder Quelle” im Journal (Art::FremdeQuelle, docs/33).
#   V7  Der Ross-Demo-Gast laeuft unter echtem KVM (vmx durchgereicht) und
#       beruehrt das Geraetefenster — jede EPT-Verletzung ist ein Fund.
#   Kette  Der Boot-Report nennt beide Fund-Arten (EPT, fremde Quelle) und
#       die Verkettung ist ok.
#   Scheibe  Der Stand sichert auf die NVMe-State-Partition mit Ruecklesung;
#       ein ZWEITER Boot auf demselben, unveraendert liegengebliebenen Bild
#       findet den Vorlaeufer und setzt die Folge fort (seq waechst).
#
# Bewusst schlank: nur eine NVMe-Ross-Platte (Layout + State + Depot + Gast)
# und eine ESP. Kein Desktop-Tastenspiel, kein Zweitkopf — der Journal-Pfad
# laeuft trotzdem bis zum Report am Boot-Ende. Die volle Anschlagtafel mit all
# ihren Zeilen faehrt weiterhin scripts/boot-qemu.sh (M14-3, wenn die Tafel um
# die Journal-Zeilen waechst).
#
# Nutzung:  scripts/journal-qemu.sh [--timeout SEK]
# Erfolg:   Exit 0 wenn beide Boote gruen; Exit 1 bei Abweichung; Exit 2 wenn
#           die Umgebung fehlt (kein /dev/kvm, keine Werkzeuge) — keine Panik.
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
ARBEIT="$PROJEKT/.tmp/ross/m14/journal"
mkdir -p "$ARBEIT"

TIMEOUT=90
[[ "${1:-}" == "--timeout" ]] && TIMEOUT="$2"

# Echtes KVM ist Pflicht: V7 (EPT-Fund) entsteht nur, wenn VMX durchgereicht
# wird und der Demo-Gast laeuft. Ohne /dev/kvm faehrt dieser Harness nichts.
if [[ ! -r /dev/kvm || ! -w /dev/kvm ]]; then
  echo "ABSAGE: /dev/kvm nicht lesbar/schreibbar — echtes KVM nicht verfuegbar."
  echo "        V7 (EPT-Fund) braucht durchgereichtes VMX (devki hat beides)."
  exit 2
fi

echo "== Kernel bauen (uefi-Target, .tools-Toolchain) =="
"$CARGO_HOME/bin/cargo" build --release --target x86_64-unknown-uefi \
  -p ross-kernel --features efi 2>&1 | tail -1
EFI="$ROSS/target/x86_64-unknown-uefi/release/ross-kernel.efi"
[[ -f "$EFI" ]] || { echo "FEHLER: $EFI nicht gefunden"; exit 2; }

echo "== Ross-Platte bauen (Layout + State + falsch signiertes Depot + Gast) =="
python3 "$ROSS/scripts/mkbtrfs.py" "$ARBEIT/btrfs.img" >/dev/null
# Das Depot traegt ein strukturell einwandfreies, aber mit einem FREMDEN Samen
# signiertes Paket: die Pruefkette weist es wegen der Signatur ab (V1, §17).
python3 "$ROSS/scripts/mkupdate.py" --in "$ARBEIT/btrfs.img" \
  --out "$ARBEIT/depot-falsch.bin" --falsch >/dev/null
[[ -f "$ARBEIT/depot-falsch.bin" ]] || { echo "FEHLER: Depot fehlt"; exit 2; }
"$CARGO_HOME/bin/cargo" run --release -q -p rossblk --example mkgpt -- \
  "$ARBEIT/journal-nvme.img" --btrfs "$ARBEIT/btrfs.img" \
  --depot "$ARBEIT/depot-falsch.bin" >/dev/null 2>&1 \
  || { echo "FEHLER: mkgpt baute die Platte nicht"; exit 2; }
python3 "$ROSS/scripts/mkfat.py" "$ARBEIT/esp.img" "$EFI" EFI/BOOT/BOOTX64.EFI >/dev/null
cp -f "$PREFIX/usr/share/OVMF/OVMF_CODE_4M.fd" "$ARBEIT/"
cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_4M.fd" "$ARBEIT/OVMF_VARS_rw.fd"

# Marker aus dem Kernel (Journal-Modul in efi_main).
MARK_BERICHT="Verkettung"       # der Report am Boot-Ende (letzte Journal-Zeile)
MARK_PANIK="[PANIC]:"

# ---- Ein Journal-Boot auf dem gleichbleibenden Bild --------------------------
# $1 = Laufname (serial-<name>.log). Ross haelt am Boot-Ende (kein Reboot);
# der Harness wartet auf den Report, dann wird QEMU beendet. Das NVMe-Bild
# bleibt unveraendert liegen — der naechste Boot setzt genau dort fort.
journal_boot() {
  local name="$1"
  local ser="$ARBEIT/serial-$name.log"
  rm -f "$ser"
  "$PREFIX/usr/bin/qemu-system-x86_64" \
    -L "$PREFIX/usr/share/qemu" \
    -machine q35,accel=kvm -cpu host,+vmx \
    -m 512 -display none -vga std -no-reboot -nic none \
    -serial file:"$ser" \
    -drive if=pflash,format=raw,readonly=on,file="$ARBEIT/OVMF_CODE_4M.fd" \
    -drive if=pflash,format=raw,file="$ARBEIT/OVMF_VARS_rw.fd" \
    -drive format=raw,file="$ARBEIT/esp.img" \
    -drive format=raw,file="$ARBEIT/journal-nvme.img",if=none,id=nvm0 \
    -device nvme,drive=nvm0,serial=ROSSJOURNAL \
    -audiodev none,id=n0 -device intel-hda -device hda-duplex,audiodev=n0 >/dev/null 2>&1 &
  local pid=$! erreicht=0 waited=0
  for _ in $(seq 1 $(( TIMEOUT * 2 ))); do
    if grep -qaF "$MARK_BERICHT" "$ser" 2>/dev/null; then erreicht=1; break; fi
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.5; waited=$(( waited + 1 ))
  done
  sleep 1  # Rest-Protokoll nachlaufen lassen
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  [[ $erreicht -eq 1 ]]
}

# seq-Wert aus einer Journal-Zeile ziehen ("seq N").
seq_aus() { grep -oaE "seq [0-9]+" "$1" 2>/dev/null | grep -oE "[0-9]+" | tail -1; }

FEHLER=0
sag() { printf '  %s\n' "$1"; }

# ---- Boot 1: Funde entstehen, Kette steht, Stand sichert auf die Scheibe ----
echo "== Boot 1 (Journal entsteht und sichert auf NVMe) =="
if ! journal_boot boot1; then
  sag "FEHLER: Boot 1 erreichte den Journal-Report nicht (Kipp/Haengen?)."
  FEHLER=1
else
  S1="$ARBEIT/serial-boot1.log"
  grep -qaF "$MARK_PANIK" "$S1" && { sag "FEHLER: Boot 1 meldete [PANIC]."; FEHLER=1; }
  # V3 (M15-2): ein Depot aus fremder Quelle wird von der Ausführungspforte
  # abgewiesen — „Signaturschluessel nicht auf der Tafel”, gemeldet als
  # fremde Quelle (vorher V1-Signaturkanal; docs/33).
  grep -qa "Paket: Depot abgewiesen" "$S1" \
    || { sag "FEHLER: V3 fehlt — kein Depot wegen fehlender Beglaubigung abgewiesen."; FEHLER=1; }
  # V7: der Demo-Gast lief und antwortete (mindestens ein Gast-Ausstieg).
  grep -qa "Ross meldet Gast-" "$S1" \
    || { sag "FEHLER: V7 fehlt — kein Gast-Ausstieg (VMX nicht durchgereicht?)."; FEHLER=1; }
  # Report: beide Fund-Arten und die Kette ist ok.
  grep -qE "Journal: [0-9]+ Eintrag.*Verkettung ok .*EPT.*fremde Quelle" "$S1" \
    || grep -qE "Journal: [0-9]+ Eintrag.*Verkettung ok .*fremde Quelle.*EPT" "$S1" \
    || { sag "FEHLER: Report nennt nicht beide Fund-Arten (EPT, fremde Quelle) mit 'Verkettung ok': $(grep -aE 'Journal: [0-9]+ Eintrag' "$S1" | tail -1)"; FEHLER=1; }
  # Ruecklesung auf der Scheibe bestaetigt.
  grep -qa "Rücklesung ok" "$S1" \
    || grep -qa "Ruecklesung ok" "$S1" \
    || { sag "FEHLER: Boot 1 sicherte nicht mit Ruecklesung auf die Scheibe."; FEHLER=1; }
  SEQ1=$(seq_aus "$S1")
  [[ -n "$SEQ1" ]] || { sag "FEHLER: kein seq-Wert im Boot-1-Protokoll."; FEHLER=1; }
  sag "Boot 1: seq=${SEQ1:-?}  Funde: $(grep -oE 'Verkettung [a-zä]+ \([^)]*\)' "$S1" | tail -1)"
fi

# ---- Boot 2: derselbe liegengebliebene Stand — Vorlaeufer + seq waechst ----
echo "== Boot 2 (derselbe Stand — Persistenz ueber den Neustart) =="
if ! journal_boot boot2; then
  sag "FEHLER: Boot 2 erreichte den Journal-Report nicht."
  FEHLER=1
else
  S2="$ARBEIT/serial-boot2.log"
  grep -qaF "$MARK_PANIK" "$S2" && { sag "FEHLER: Boot 2 meldete [PANIC]."; FEHLER=1; }
  # Der Vorlaeufer wurde von der Scheibe geladen (Persistenz — kein frisches RAM).
  grep -qa "Vorläufer von der Scheibe" "$S2" \
    || grep -qa "Vorlaeufer von der Scheibe" "$S2" \
    || { sag "FEHLER: Boot 2 lud keinen Vorlaeufer — Persistenz fehlt."; FEHLER=1; }
  grep -qE "Journal: [0-9]+ Eintrag.*Verkettung ok" "$S2" \
    || { sag "FEHLER: Boot-2-Report meldet keine 'Verkettung ok'."; FEHLER=1; }
  SEQ2=$(seq_aus "$S2")
  [[ -n "$SEQ2" ]] || { sag "FEHLER: kein seq-Wert im Boot-2-Protokoll."; FEHLER=1; }
  if [[ -n "$SEQ1" && -n "$SEQ2" ]] && (( SEQ2 > SEQ1 )); then
    sag "Boot 2: seq=${SEQ2} > Boot 1 seq=${SEQ1} — Folge setzt fort."
  else
    sag "FEHLER: seq waechst nicht ueber den Neustart (Boot2=${SEQ2:-?} Boot1=${SEQ1:-?})."
    FEHLER=1
  fi
fi

echo
if [[ $FEHLER -eq 0 ]]; then
  echo "== GRUEN: Journal fuehrt V1 (als fremde Quelle, M15-2) + V7, Verkettung ok, NVMe-Ruecklesung;"
  echo "   Boot 2 findet den Vorlaeufer und setzt seq fort — Persistenz bewiesen. =="
  exit 0
else
  echo "== ABWEICHUNG — Protokolle: $ARBEIT/serial-boot1.log, serial-boot2.log =="
  exit 1
fi
