#!/usr/bin/env bash
# Ross M16-1 — der Änderungswächter am echten Medium: Sturm-Beweis unter QEMU.
#
# Was dieser Harness zeigt (docs/34 §13, M16-1-Abnahme), und nur was er zeigt:
#   SturM  Boot 1: Ross' Mappe (M16-0) wird auf der State-Partition angelegt.
#      Auf Tastendruck `M` feuert ein Ross-Skript hundert Schreibvorgänge;
#      der Wächter reißt bei Kappe + 1 ab und nennt den Akteur beim Namen
#      (docs/23 S-2). Absagen schreiben nichts (S-5): die Mappe zählt nur,
#      was wirklich ergangen ist.
#   Sperre Die umkehrbare Auto-Sperre steht danach auf der Modulsperrliste —
#      Rücklesung bestätigt — und überlebt den Neustart: Boot 2 vorbelegt,
#      kein Schreibvorgang des gesperrten Akteurs geht durch, die Beute
#      bleibt lesbar (Abwehr ist Sperre, nicht Vernichtung).
#   Journal Jeder Fund ist ein benannter Journaleintrag (S-3); die Kette
#      bleibt ok, der Boot kippt nie.
#   Bild  Nach den Läufen prüft `mappe_stand` dasselbe Bild auf dem Host mit
#      derselben fail-closed-Lesebahn: Sperrliste nennt den Akteur, die
#      Mappe ist lesbar, jede Datei hat Prüflauf-bestätigte Daten (§17).
#
# Schweigen ist kein Befehl: ohne Tastendruck unterbleibt der Beweis (S-5) —
# Boot 2 ohne Taste fährt durch und meldet genau das.
#
# Nutzung:  scripts/sturm-qemu.sh [--timeout SEK]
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
ARBEIT="$PROJEKT/.tmp/ross/m16/sturm"
mkdir -p "$ARBEIT"

TIMEOUT=150
[[ "${1:-}" == "--timeout" ]] && TIMEOUT="$2"

# Echtes KVM wie im Journal-Harness: der volle Boot (Demo-Gast, VMX-Sonde)
# muss durchlaufen, damit der Sturm-Beweis am Ende desselben Pfades steht.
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
PLATTE="$ARBEIT/sturm-nvme.img"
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
SKRIPT="ross-skript.sturm"

FEHLER=0
sag() { printf '  %s\n' "$1"; }

# ---- Ein Sturm-Boot auf dem gleichbleibenden Bild ----------------------------
# $1 = Laufname; $2 = "taste" ⇒ `M` per QMP, sobald die Frage steht (S-5:
# eine echte Taste, nie ein Rat). Ross haelt am Boot-Ende; der Harness
# wartet auf den Report und beendet QEMU. Das NVMe-Bild bleibt liegen.
sturm_boot() {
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
  local pid=$! erreicht=0 fruehtod=0
  for _ in $(seq 1 50); do
    [[ -S "$ARBEIT/qmp.sock" ]] && break
    kill -0 "$pid" 2>/dev/null || { fruehtod=1; break; }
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
        python3 "$ROSS/scripts/qmp-shot.py" "$ARBEIT/qmp.sock" --sendkey m && break
        echo "(Taste-Versuch $versuch per QMP nicht uebergeben)"
        sleep 1
      done
    ) &
  fi
  local waited=0
  for _ in $(seq 1 $(( TIMEOUT * 5 ))); do
    if grep -qaF "$MARK_ENDE" "$ser" 2>/dev/null; then erreicht=1; break; fi
    if ! kill -0 "$pid" 2>/dev/null; then fruehtod=1; break; fi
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

# ---- Boot 1: frische Mappe, Sturm auf Befehl, Auto-Sperre auf die Scheibe ---
echo "== Boot 1 (Sturm-Beweis auf Tastendruck M) =="
if ! sturm_boot boot1 taste; then
  sag "FEHLER: Boot 1 erreichte den Journal-Report nicht (Kipp/Haengen?)."
  FEHLER=1
else
  S1="$ARBEIT/serial-boot1.log"
  grep -qaF "$MARK_PANIK" "$S1" && { sag "FEHLER: Boot 1 meldete [PANIC]."; FEHLER=1; }
  grep -qa "Mappe: in Dienst" "$S1" \
    || { sag "FEHLER: die Mappe kam auf Boot 1 nicht in Dienst."; FEHLER=1; }
  # S-2: der Sturm wird gerufen und der Akteur genannt.
  grep -qa "STURM" "$S1" && grep -qa "$SKRIPT" "$S1" \
    || { sag "FEHLER: kein Sturm mit Akteur-Nennung (docs/23 S-2 fehlt)."; FEHLER=1; }
  # S-5: Absagen schreiben nichts — die Zeile nennt die Zahl der Abweisungen.
  grep -qa "abgesagt und nicht geschrieben" "$S1" \
    || { sag "FEHLER: Boot 1 meldet nicht, was abgesagt und nicht geschrieben wurde."; FEHLER=1; }
  grep -qa "Auto-Sperre auf der Sperrliste (Ruecklesung bestaetigt)" "$S1" \
    || { sag "FEHLER: die Auto-Sperre wurde nicht mit Ruecklesung bestaetigt."; FEHLER=1; }
  grep -qa "erneut abgesagt" "$S1" \
    || { sag "FEHLER: nach der Sperre ging wieder ein Schreibvorgang durch."; FEHLER=1; }
  # §9/§13-Tor 3: Abwehr ist Sperre, nicht Vernichtung — die Beute bleibt lesbar.
  grep -qa "erste Beute beute-0000.rp" "$S1" && grep -qa "lesbar" "$S1" \
    || { sag "FEHLER: die Beute ist nach der Abwehr nicht mehr lesbar."; FEHLER=1; }
  # S-3: der Fund steht im Journal, die Kette bleibt ok.
  grep -qE "Journal: [0-9]+ Eintrag.*Verkettung ok" "$S1" \
    || { sag "FEHLER: Boot-1-Report meldet keine 'Verkettung ok'."; FEHLER=1; }
  sag "Boot 1: $(grep -a 'STURM' "$S1" | head -1 | cut -c1-96)"
fi

# ---- Boot 2: dieselbe Scheibe — die Sperre wirkt weiter ----------------------
# Wieder Taste `M`: diesmal reißt der Wächter beim ERSTEN Schreibvorgang ab,
# weil die Sperre von Boot 1 auf der Scheibe liegt. Ohne Taste wäre Stillschweigen
# richtig (S-5) — der Beweis fragt, das Medium antwortet.
echo "== Boot 2 (Sperre von der Scheibe — Vorbelegung wirkt) =="
if ! sturm_boot boot2 taste; then
  sag "FEHLER: Boot 2 erreichte den Journal-Report nicht."
  FEHLER=1
else
  S2="$ARBEIT/serial-boot2.log"
  grep -qaF "$MARK_PANIK" "$S2" && { sag "FEHLER: Boot 2 meldete [PANIC]."; FEHLER=1; }
  grep -qa "Sperrliste von der Scheibe" "$S2" \
    || { sag "FEHLER: Boot 2 belegte den Waechter nicht aus der Sperrliste vor."; FEHLER=1; }
  grep -qa "Sperre wirkt weiter" "$S2" \
    || { sag "FEHLER: die Sperre ueberlebte den Neustart nicht wirksam."; FEHLER=1; }
  grep -qa "0 Schreibvorgang/Schreibvorgaenge ergangen" "$S2" \
    || { sag "FEHLER: auf Boot 2 ging ein Schreibvorgang des gesperrten Akteurs durch."; FEHLER=1; }
  grep -qa "erneut abgesagt" "$S2" \
    || { sag "FEHLER: nach der Vorbelegung ging wieder ein Schreibvorgang durch."; FEHLER=1; }
  grep -qa "erste Beute beute-0000.rp" "$S2" \
    || { sag "FEHLER: die Beute von Boot 1 ist auf Boot 2 nicht mehr lesbar."; FEHLER=1; }
  # Die Boot-2-Sperrenzeile der Platte nennt denselben Namen (Persistenz).
  grep -qa "$SKRIPT" "$S2" \
    || { sag "FEHLER: Boot 2 nennt den gesperrten Akteur nirgends."; FEHLER=1; }
  grep -qE "Journal: [0-9]+ Eintrag.*Verkettung ok" "$S2" \
    || { sag "FEHLER: Boot-2-Report meldet keine 'Verkettung ok'."; FEHLER=1; }
  sag "Boot 2: $(grep -a 'Sperre wirkt weiter' "$S2" | head -1 | cut -c1-96)"
fi

# ---- Stand-Pruefung am Bild (dieselbe Lesebahn wie im Kernel) ---------------
echo "== Stand-Pruefung (State-Partition des Bildes) =="
if STAND=$(timeout 120 "$CARGO_HOME/bin/cargo" run -q --release -p ross-kernel \
    --example mappe_stand -- --bild "$PLATTE" --staat "$STAAT" \
    --liste --akteur "$SKRIPT" 2>&1); then
  printf '%s\n' "$STAND" | sed 's/^/  /'
  printf '%s' "$STAND" | grep -q "SPERRliste: 1 Name(s): $SKRIPT" \
    || { sag "FEHLER: die Sperrliste auf der Scheibe nennt den Akteur nicht."; FEHLER=1; }
  printf '%s' "$STAND" | grep -q "AKTEUR $SKRIPT: gesperrt" \
    || { sag "FEHLER: mappe_stand meldet den Akteur nicht als gesperrt."; FEHLER=1; }
  printf '%s' "$STAND" | grep -q "MAPPE: folgt=" \
    || { sag "FEHLER: die Mappe auf der Scheibe ist nicht lesbar."; FEHLER=1; }
  printf '%s' "$STAND" | grep -q "LESEPROBE beute-0000.rp" \
    || { sag "FEHLER: keine gelesene Beutendatei mit Prueflauf."; FEHLER=1; }
  # Kein Eintrag nach der Sperre: der gesperrte Akteur hat nie geschrieben.
  if printf '%s' "$STAND" | grep -q "nach-sperre.rp"; then
    sag "FEHLER: nach-sperre.rp liegt auf der Scheibe — die Sperre hat nicht gehalten."
    FEHLER=1
  fi
else
  sag "FEHLER: mappe_stand lief nicht erfolgreich:"
  printf '%s\n' "$STAND" | tail -4 | sed 's/^/    /'
  FEHLER=1
fi

echo
if [[ $FEHLER -eq 0 ]]; then
  echo "== GRUEN: Der Wächter ruft den Sturm und nennt den Akteur ($SKRIPT);"
  echo "   die umkehrbare Sperre liegt auf der Scheibe und wirkt in Boot 2 —"
  echo "   kein Schreibvorgang geht durch, die Beute bleibt lesbar, Kette ok. =="
  exit 0
else
  echo "== ABWEICHUNG — Protokolle: $ARBEIT/serial-boot1.log, serial-boot2.log =="
  exit 1
fi
