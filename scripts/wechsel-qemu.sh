#!/usr/bin/env bash
# Ross M15-3 — der Wechselbeweis der Widerrufung: Rotierte Anker-Tafeln treten
# am echten Medium in Kraft, und ein widerrufener Anker startet nichts Neues
# mehr — weder das Modul noch das Depot (docs/33, V3: „fruhere Freigaben
# gelten fur neue Starts nicht mehr").
#
# Was dieser Harness zeigt, und nur was er zeigt:
#   1  VOR DER SPERRUNG: Wechsel per echtem Tastendruck 'T' auf seq 2 (Verlag,
#      Fremd-Anker, Pruefer, Verwaltung). Das Fremd-Paket in /Pakete bleibt mit
#      gaeltiger Pruefer-Urkunde im Vorrat — der Anker gilt, die Pforte laesst.
#      Kein „Anker widerrufen” steht im Journal (die Soll-Lage vor der Sperre).
#   2  WIDERRUF TRITT EIN: naechster Wechsel (Taste 'T') auf seq 3, die denselben
#      Fremd-Anker mit Sperrflag traegt (Builder: --sperre). Dasselbe Paket, das
#      eben noch im Vorrat stand, wird jetzt an der Ausführungspforte abgewiesen
#      — mit dem wahren Grund „Anker widerrufen” (nicht „Schluessel nicht auf
#      der Tafel”, S-3), und der Fund steht als „Start aus fremder Quelle” im
#      Journal. Die gueltige Pruefer-Urkunde nutzt dem widerrufenen Autor nichts.
#   3  VERSIEGELUNG: seq 4 widerruft zusaetzlich den Verlagsanker. Der naechste
#      Boot fragt, wechselt auf Befehl — danach ruht die Paketverwaltung
#      (fail-closed: kein buergender Anker mehr), und das A/B-Depot des Verlags,
#      das bis eben angelegt wurde, wird vor dem Anti-Rollback absagt:
#      „A/B-Depot: Anker widerrufen — Paket ignoriert.” Slot B bleibt
#      byte-weise unveraendert (S-5: die Absage schreibt nichts).
#
# Wie tafel-qemu.sh unter echtem KVM; das Hauptbild bleibt zwischen den Booten
# erhalten (der Tafel-Stand soll ja ueberleben). Nutzung:
# scripts/wechsel-qemu.sh [--timeout SEK]. Erfolg: Exit 0 wenn alle drei
# Laeufe gruen; 1 bei Abweichung; 2 wenn die Umgebung fehlt.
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
ARBEIT="$PROJEKT/.tmp/ross/m15/wechsel"
mkdir -p "$ARBEIT"

TIMEOUT=180
[[ "${1:-}" == "--timeout" ]] && TIMEOUT="$2"

# Partitionen des mkgpt-Bildes (LBAs): State ab 24582 (Tafel-Stand +36,
# Boden +68), root-B 12294..24581, Depot ab 43014 (4 MiB = 8192 LBAs).
STAAT=24582
KANDIDAT_LBA=2048
ROOTB_ANFANG=12294
ROOTB_ENDE=24581
DEPOT_ANFANG=43014
# Die Backup-GPT (Header + Eintraege) liegt bei mkgpt auf den letzten 33 LBAs
# (51173..51205) — sie liegt damit im Depot-Feld. Wer das Depot neu beschreibt,
# laesst sie unberuehrt, sonst gilt die Platte als „keine Ross-GPT”.
DEPOT_LBAS=$(( 51173 - DEPOT_ANFANG ))

if [[ ! -r /dev/kvm || ! -w /dev/kvm ]]; then
  echo "ABSAGE: /dev/kvm nicht lesbar/schreibbar — echtes KVM nicht verfuegbar."
  exit 2
fi

# Fail-closed gegen Bild-Sperren: QEMU sperrt seine Bilder; ein Altlauf wuerde
# jeden Boot still abstuerzen lassen. Lieber benennen und absagen.
ALT_LAEUFE=$(pgrep -f "qemu-system[-]x86_64.*$ARBEIT" || true)
if [[ -n "$ALT_LAEUFE" ]]; then
  echo "ABSAGE: laufende QEMU halten Bilder aus $ARBEIT (PIDs: $ALT_LAEUFE)."
  exit 2
fi

echo "== Kernel bauen (uefi-Target, .tools-Toolchain) =="
"$CARGO_HOME/bin/cargo" build --release --target x86_64-unknown-uefi \
  -p ross-kernel --features efi 2>&1 | tail -1
EFI="$ROSS/target/x86_64-unknown-uefi/release/ross-kernel.efi"
[[ -f "$EFI" ]] || { echo "FEHLER: $EFI nicht gefunden"; exit 2; }

S_VERLAG="Ross Verlagsschluessel M13"
S_FREMD="Ross M21 Fremdanker Probe"
S_PRUEFER="Ross M21 Prueferanker Probe"
S_VERW="Ross M21 Tafelverwaltung Platzhalter"

echo "== Kandidaten bauen (seq 2 beitretend, seq 3 Fremd-Anker widerrufend, =="
echo "==   seq 4 dazu den Verlagsanker — jeder gegen den Vorgaenger)       =="
"$CARGO_HOME/bin/cargo" run -q --release -p rossanker --example tafel_bauen -- \
  --seq 2 --n 1 --gegen "$ROSS/rossanker/fixtures/starttafel.bin" \
  --out "$ARBEIT/seq2.bin" --rahmen "$ARBEIT/seq2.rahm" \
  --anker-text "$S_VERLAG":update \
  --anker-text "$S_FREMD":modul \
  --anker-text "$S_PRUEFER":pruefung \
  --anker-text "$S_VERW":tafel \
  || { echo "FEHLER: seq 2 nicht gebaut"; exit 2; }
"$CARGO_HOME/bin/cargo" run -q --release -p rossanker --example tafel_bauen -- \
  --seq 3 --n 1 --gegen "$ARBEIT/seq2.bin" \
  --out "$ARBEIT/seq3.bin" --rahmen "$ARBEIT/seq3.rahm" \
  --anker-text "$S_VERLAG":update \
  --anker-text "$S_FREMD":modul \
  --sperre "$S_FREMD" \
  --anker-text "$S_PRUEFER":pruefung \
  --anker-text "$S_VERW":tafel \
  || { echo "FEHLER: seq 3 nicht gebaut"; exit 2; }
"$CARGO_HOME/bin/cargo" run -q --release -p rossanker --example tafel_bauen -- \
  --seq 4 --n 1 --gegen "$ARBEIT/seq3.bin" \
  --out "$ARBEIT/seq4.bin" --rahmen "$ARBEIT/seq4.rahm" \
  --anker-text "$S_VERLAG":update \
  --sperre "$S_VERLAG" \
  --anker-text "$S_FREMD":modul \
  --sperre "$S_FREMD" \
  --anker-text "$S_PRUEFER":pruefung \
  --anker-text "$S_VERW":tafel \
  || { echo "FEHLER: seq 4 nicht gebaut"; exit 2; }

echo "== Fremd-Paket + gueltiges Buendel (Pruefer auf seq 2 getreten) =="
python3 - "$ROSS" "$ARBEIT" <<'PY'
import hashlib, os, sys

sys.path.insert(0, os.path.join(sys.argv[1], "scripts"))
import mkpaket  # noqa: E402

SAMEN = hashlib.sha256(b"Ross M21 Fremdanker Probe").digest()
bytes_ = mkpaket.modul_rpp("fremd.schub", "1.0.0", 7, "optional", samen=SAMEN)
with open(os.path.join(sys.argv[2], "fremd.rpp"), "wb") as f:
    f.write(bytes_)
PY
"$CARGO_HOME/bin/cargo" run -q --release -p rossanker --example urkunden_bauen -- \
  --paket "$ARBEIT/fremd.rpp" --out "$ARBEIT/urkunden-gueltig.rpk" --zweck modul \
  --pruefer-text "$S_PRUEFER" >/dev/null \
  || { echo "FEHLER: Buendel nicht gebaut"; exit 2; }

echo "== Medien bauen (Ross-Platte + ESP; das Wechselmedium wird je Lauf getauscht) =="
rm -f "$ARBEIT"/serial-*.log "$ARBEIT/qmp.sock" "$ARBEIT"/*.img
python3 "$ROSS/scripts/mkbtrfs.py" --fremdpaket --buendel "$ARBEIT/urkunden-gueltig.rpk" \
  "$ARBEIT/btrfs.img" >/dev/null
python3 "$ROSS/scripts/mkupdate.py" --in "$ARBEIT/btrfs.img" \
  --out "$ARBEIT/depot-falsch.bin" --falsch >/dev/null
python3 "$ROSS/scripts/mkupdate.py" --in "$ARBEIT/btrfs.img" \
  --out "$ARBEIT/depot-echt.bin" >/dev/null
"$CARGO_HOME/bin/cargo" run --release -q -p rossblk --example mkgpt -- \
  "$ARBEIT/ross-nvme.img" --btrfs "$ARBEIT/btrfs.img" \
  --depot "$ARBEIT/depot-falsch.bin" >/dev/null 2>&1 \
  || { echo "FEHLER: mkgpt baute die Platte nicht"; exit 2; }
python3 "$ROSS/scripts/mkfat.py" "$ARBEIT/esp.img" "$EFI" EFI/BOOT/BOOTX64.EFI >/dev/null
cp -f "$PREFIX/usr/share/OVMF/OVMF_CODE_4M.fd" "$ARBEIT/"
cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_rw.fd" "$ARBEIT/OVMF_VARS_rw.fd" 2>/dev/null ||
  cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_4M.fd" "$ARBEIT/OVMF_VARS_rw.fd"

PLATTE="$ARBEIT/ross-nvme.img"

# Kernel-Marker (journal-, nvme- und pakete-Modul in efi_main).
MARK_FRAGE="Anker-Tafel: Kandidat seq"
MARK_WECHSEL="Anker-Tafel: gewechselt"
MARK_PAKET="Paket: Vorrat gebaut"
MARK_RUHE="Tafel ohne gültige update-/modul-Anker"
MARK_PANIK="[PANIK]:"
# Ende eines Laufs ist die Journal-Sicherung: sie liegt am Boot-Ende und
# beweist nebenbei, dass die Meldungen (S-3) den Boot ueberdauert haben.
MARK_ENDE="Journal: auf Scheibe gesichert"
# Der Grund der Ausführungspforte am widerrufenen Anker (pforte.rs, grund()).
MARK_WIDERRUF="abgewiesen — Anker widerrufen"

# Das Wechselmedium neu: nur der Kandidaten-Rahmen des laufs liegt bei LBA 2048.
wechsel_medium() { # $1 = Rahmen-Datei
  truncate -s 16M "$ARBEIT/wechsel.img"
  dd if="$1" of="$ARBEIT/wechsel.img" bs=512 \
    seek="$KANDIDAT_LBA" conv=notrunc status=none
}

# Pruefsumme des root-B-Gebiets — Schreibbeweis der Absage (S-5).
rootb_pruefsumme() {
  python3 - "$1" "$ROOTB_ANFANG" "$ROOTB_ENDE" <<'PY'
import hashlib, sys
with open(sys.argv[1], "rb") as f:
    f.seek(int(sys.argv[2]) * 512)
    print(hashlib.sha256(f.read((int(sys.argv[3]) - int(sys.argv[2]) + 1) * 512)).hexdigest())
PY
}

# ---- Ein Wechsel-Boot: QEMU mit zwei NVMe-Platten + QMP-Taste ----------------
wechsel_boot() {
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
    -drive format=raw,file="$ARBEIT/wechsel.img",if=none,id=nvm1 \
    -device nvme,drive=nvm1,serial=ROSSJOURNL2 \
    -audiodev none,id=n0 -device intel-hda -device hda-duplex,audiodev=n0 \
    >/dev/null 2>"$ARBEIT/qemu-$name.log" &
  local pid=$! erreicht=0 getan=0 fruehtod=0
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
  # Taste erst, wenn die Frage steht — echter Tastendruck, kein Rat (S-5).
  if [[ "$geschmack" == "taste" ]]; then
    (
      until grep -qaF "$MARK_FRAGE" "$ser" 2>/dev/null; do sleep 0.2; done
      for versuch in 1 2 3; do
        python3 "$ROSS/scripts/qmp-shot.py" "$ARBEIT/qmp.sock" --sendkey t && break
        echo "(Taste-Versuch $versuch per QMP nicht uebergeben)"
        sleep 1
      done
    ) &
    getan=$!
  fi
  local waited=0
  for _ in $(seq 1 $(( TIMEOUT * 5 ))); do
    if grep -qaF "$MARK_ENDE" "$ser" 2>/dev/null; then erreicht=1; break; fi
    if ! kill -0 "$pid" 2>/dev/null; then fruehtod=1; break; fi
    if [[ $waited -eq 150 && ! -s "$ser" ]]; then
      echo "  FEHLER: $ser bleibt leer — der Gast meldet nichts (Firmware?)."
      break
    fi
    sleep 0.2; waited=$(( waited + 1 ))
  done
  sleep 1
  if [[ $erreicht -eq 0 && $fruehtod -eq 1 ]]; then
    echo "  FEHLER: QEMU starb vor der Journal-Sicherung — stderr:"
    tail -3 "$ARBEIT/qemu-$name.log" | sed 's/^/    /'
    echo "  (Protokoll: $ser)"
  fi
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  [[ -n "$geschmack" ]] && { kill "$getan" 2>/dev/null || true; wait "$getan" 2>/dev/null || true; }
  for _ in $(seq 1 50); do
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.2
  done
  [[ $erreicht -eq 1 ]]
}

vorrat() { # $1 = Protokoll; setzt VORRAT und ABWIESEN
  local zeile
  zeile=$(grep -aF "$MARK_PAKET" "$1" | tail -1)
  VORRAT=$(printf '%s' "$zeile" | grep -oE '[0-9]+ Paket' | grep -oE '[0-9]+')
  ABWIESEN=$(printf '%s' "$zeile" | grep -oE '[0-9]+ abgewiesen' | grep -oE '[0-9]+')
}

# Rohcheck im Journal auf der Scheibe (Rohe Textsuche, wie tafel-qemu.sh).
journal_dd() {
  dd if="$PLATTE" bs=512 skip=$(( STAAT + 3 )) count=32 status=none \
    | grep -ac "$1" || true
}

FEHLER=0
sag() { printf '  %s\n' "$1"; }

# ---- Lauf 1: vor der Sperung — der Fremd-Anker gilt, das Paket bleibt --------
echo "== Lauf 1 (Wechsel auf seq 2 — Fremd-Paket mit Urkunde im Vorrat) =="
wechsel_medium "$ARBEIT/seq2.rahm"
if ! wechsel_boot beitritt taste; then
  sag "FEHLER: Lauf 1 erreichte die Journal-Sicherung nicht."
  FEHLER=1
else
  S="$ARBEIT/serial-beitritt.log"
  grep -qaF "$MARK_PANIK" "$S" && { sag "FEHLER: Lauf 1 meldete [PANIK]."; FEHLER=1; }
  grep -qa "Kandidat seq 1 -> 2" "$S" \
    || { sag "FEHLER: die Pforte fragte nicht seq 1 -> 2."; FEHLER=1; }
  grep -qa "$MARK_WECHSEL" "$S" || { sag "FEHLER: der Wechsel auf seq 2 wurde nicht gemeldet."; FEHLER=1; }
  grep -qa "gesichert" "$S" || { sag "FEHLER: Wechsel ohne Ruecklesung bestaetigt."; FEHLER=1; }
  if grep -qa "Paket: /Pakete/fremd.schub.rpp — fremd.schub" "$S" \
     && ! grep -qa "Gegenpruefung: /Pakete/fremd.schub.rpp" "$S"; then
    sag "Vor der Sperung gilt der Anker: das Fremd-Paket steht mit gueltiger"
    sag "Pruefer-Urkunde im Vorrat — Gegenpruefung und Pforte lassen es durch."
  else
    sag "FEHLER: Lauf 1 haelt das Fremd-Paket nicht im Vorrat:"
    sag "  $(grep -a 'fremd.schub' "$S" | tail -1)"
    FEHLER=1
  fi
  if [[ "$(journal_dd 'Anker widerrufen')" == "0" ]]; then
    sag "Journal: noch kein Widerruf vermerkt (Soll-Lage vor seq 3)."
  else
    sag "FEHLER: vor seq 3 steht bereits ein Widerruf im Journal."
    FEHLER=1
  fi
fi

# ---- Lauf 2: Widerruf am Fremd-Anker — dasselbe Paket wird abgewiesen --------
echo "== Lauf 2 (Wechsel auf seq 3 — Fremd-Anker widerrufen, Paket absagt)  =="
wechsel_medium "$ARBEIT/seq3.rahm"
if ! wechsel_boot widerruf taste; then
  sag "FEHLER: Lauf 2 erreichte die Journal-Sicherung nicht."
  FEHLER=1
else
  S="$ARBEIT/serial-widerruf.log"
  grep -qaF "$MARK_PANIK" "$S" && { sag "FEHLER: Lauf 2 meldete [PANIK]."; FEHLER=1; }
  grep -qa "Kandidat seq 2 -> 3" "$S" \
    || { sag "FEHLER: die Pforte fragte nicht seq 2 -> 3: $(grep -a 'Kandidat' "$S" | tail -1)"; FEHLER=1; }
  grep -qa "Stand von der Scheibe — seq 2" "$S" \
    || { sag "FEHLER: Lauf 2 begann nicht auf der gesicherten Tafel seq 2."; FEHLER=1; }
  grep -qa "$MARK_WECHSEL" "$S" || { sag "FEHLER: der Wechsel auf seq 3 wurde nicht gemeldet."; FEHLER=1; }
  if grep -qa "$MARK_WIDERRUF" "$S"; then
    sag "Widerruf getreten: das Paket, das eben noch im Vorrat stand, weist die"
    sag "Pforte mit dem wahren Grund ab — „Anker widerrufen”, nicht „nicht auf der Tafel”."
  else
    sag "FEHLER: Lauf 2 weist das Fremd-Paket nicht mit dem Widerruf ab:"
    sag "  $(grep -a 'fremd.schub' "$S" | tail -1)"
    FEHLER=1
  fi
  vorrat "$S"
  [[ "${VORRAT:-x}" == "0" ]] \
    || { sag "FEHLER: widerrufenes Paket im Vorrat (${VORRAT:-?})."; FEHLER=1; }
  FUND=$(journal_dd 'Anker widerrufen')
  FUND_ART=$(journal_dd 'Start aus fremder Quelle')
  if [[ "$FUND" -ge 1 && "$FUND_ART" -ge 1 ]]; then
    sag "Journal-Rohcheck: Widerruf und Fund stehen auf der Scheibe (S-3)."
  else
    sag "FEHLER: Widerruf/Fund nicht im Journal (Grund: ${FUND:-0}, Art: ${FUND_ART:-0})."
    FEHLER=1
  fi
fi

# ---- Lauf 3: Versiegelung — widerrufener Verlagsanker entzieht dem Depot ----
echo "== Lauf 3 (Wechsel auf seq 4 — Verlagsanker widerrufen, Depot absagt) =="
# Echtes Depot einspielen (bislang lag das bewusst falsche in der Partition):
# ohne notrunc wuerde dd das Bild kappen, die Backup-GPT bleibt ohnehin verschont.
dd if=/dev/zero of="$PLATTE" bs=512 seek="$DEPOT_ANFANG" count="$DEPOT_LBAS" \
  conv=notrunc status=none
dd if="$ARBEIT/depot-echt.bin" of="$PLATTE" bs=512 seek="$DEPOT_ANFANG" \
  conv=notrunc status=none
ROOTB_VOR=$(rootb_pruefsumme "$PLATTE")
wechsel_medium "$ARBEIT/seq4.rahm"
if ! wechsel_boot siegel taste; then
  sag "FEHLER: Lauf 3 erreichte die Journal-Sicherung nicht."
  FEHLER=1
else
  S="$ARBEIT/serial-siegel.log"
  grep -qaF "$MARK_PANIK" "$S" && { sag "FEHLER: Lauf 3 meldete [PANIK]."; FEHLER=1; }
  grep -qa "Kandidat seq 3 -> 4" "$S" \
    || { sag "FEHLER: die Pforte fragte nicht seq 3 -> 4: $(grep -a 'Kandidat' "$S" | tail -1)"; FEHLER=1; }
  grep -qa "Stand von der Scheibe — seq 3" "$S" \
    || { sag "FEHLER: Lauf 3 begann nicht auf der gesicherten Tafel seq 3."; FEHLER=1; }
  grep -qa "$MARK_WECHSEL" "$S" || { sag "FEHLER: der Wechsel auf seq 4 wurde nicht gemeldet."; FEHLER=1; }
  grep -qa "$MARK_RUHE" "$S" \
    || { sag "FEHLER: ohne buergende Anker ruht die Verwaltung nicht (fail-closed?)."; FEHLER=1; }
  if grep -qa "A/B-Depot: Anker widerrufen" "$S"; then
    sag "Versiegelung: das Depot desselben Verlags — bis eben angelegt — wird"
    sag "an der Pforte abgewiesen, vor dem Anti-Rollback: der Slot bleibt unberuehrt."
  else
    sag "FEHLER: das Depot wurde nicht mit dem Widerruf abgewiesen:"
    sag "  $(grep -a 'A/B-Depot' "$S" | tail -1)"
    FEHLER=1
  fi
  if [[ "$(rootb_pruefsumme "$PLATTE")" == "$ROOTB_VOR" ]]; then
    sag "Slot B byte-weise unveraendert — die Absage hat nichts geschrieben (S-5)."
  else
    sag "FEHLER: Slot B wurde trotz Absage beschrieben — S-5 verletzt."
    FEHLER=1
  fi
  DEPOT_FUND=$(journal_dd 'A/B-Depot abgewiesen — Anker widerrufen')
  if [[ "$DEPOT_FUND" -ge 1 ]]; then
    sag "Journal-Rohcheck: auch die Depot-Absage steht als Fund auf der Scheibe."
  else
    sag "FEHLER: die Depot-Absage fehlt im Journal."
    FEHLER=1
  fi
fi

# ---- Stand-Pruefung am Bild (dieselbe Lesebahn wie im Kernel) ---------------
echo "== Stand-Pruefung (State-Partition des Bildes — seq 4, beide Widerrufe) =="
if STAND=$(timeout 120 "$CARGO_HOME/bin/cargo" run -q --release -p ross-kernel \
    --example tafel_stand -- --bild "$PLATTE" --staat "$STAAT" \
    --tafel 36 --boden 68 --journal 2>&1); then
  printf '%s\n' "$STAND" | sed 's/^/  /'
  printf '%s' "$STAND" | grep -q "STAND: seq 4" \
    || { sag "FEHLER: der Stand auf der Scheibe ist nicht seq 4."; FEHLER=1; }
  printf '%s' "$STAND" | grep -q "BODEN: gemerkt seq 4" \
    || { sag "FEHLER: der Anti-Rollback-Boden kennt seq 4 nicht."; FEHLER=1; }
  printf '%s' "$STAND" | grep -q "c69508695a0356d382837dfb207199e3b9a3330fb941a23d6fa6d6e03108bc2c" \
    || { sag "FEHLER: der widerrufene Fremd-Anker steht nicht mehr auf der Tafel im Bild."; FEHLER=1; }
  printf '%s' "$STAND" | grep -qa "Anker-Tafel: gewechselt" \
    || { sag "FEHLER: die Wechsel stehen nicht im Journal (S-3)."; FEHLER=1; }
  [[ $FEHLER -eq 0 ]] && sag "Stand, Boden und Journal-Saetze am Bild bestaetigt."
else
  sag "FEHLER: Stand-Leser verwirft das Bild: $(printf '%s\n' "$STAND" | tail -1)"
  FEHLER=1
fi

if [[ $FEHLER -eq 0 ]]; then
  echo "GESCHAFFT: Widerruf tritt mit dem Wechsel in Kraft — Modul und Depot"
  echo "starten nicht mehr, nichts Unbefehltes wurde geschrieben (docs/33, M15-3)."
fi
exit $FEHLER
