#!/usr/bin/env bash
# Ross M21-2-B — die Wechsel-Pforte: persistierte Anker-Tafel, Wechsel nur auf
# Befehl, und der Beitritt eines Fremd-Ankers am echten Medium.
#
# Was dieser Harness zeigt (docs/39, M21-2-B), und nur was er zeigt:
#   1  WEHR: Ein Kandidat (ROSSAFK1 bei LBA 2048) liegt auf dem Wechselmedium,
#      die Pforte fragt — niemand antwortet. Es bleibt bei der eingebetteten
#      Starttafel (seq 1); das Wechselmedium wird nicht beschrieben (S-5).
#      Das Fremd-Paket in /Pakete wird abgewiesen: sein Schluessel gilt nicht.
#   2  BEFEHL: ein echter Tastendruck 'T' über QMP vollzieht den Wechsel auf
#      seq 2 (Quorum gegen die ALTE Tafel), gesichert auf der State-Partition
#      und gemerkt im Anti-Rollback-Boden. Beim Fremd-Paket wandert der
#      Absage-Grund eine Stufe vor: erst „Schluessel nicht auf der Tafel”
#      (Verleger-Stufe der Ausführungspforte, seq 1), nach dem Wechsel „keine
#      gueltige Pruefer-Urkunde” (Zähl-Stufe M21-2-C — ein Buendel haelt
#      dieser Harness vor, das zeigt urkunden-qemu.sh). Der Grund-Wandel
#      beweist: der neue Anker gilt. In Lauf 1 steht der Pforten-Fund zusätzlich
#      als „Start aus fremder Quelle” im Journal (M15-2, V3, S-3).
#   3  STAND: der nächste Boot lädt die Tafel von der Scheibe (seq 2), ohne
#      Taste, ohne Neuen Wurzel-Wechsel. Der liegengebliebene Kandidat seq 2
#      wird als Wiederholung abgelehnt (Rollschutz).
#   4  RÜCKBAU: ist der Stand weg, obwohl der Boden seq 2 merkt, gilt
#      fail-closed: niemand beglaubigt, kein stiller Rückfall auf die
#      Starttafel, und die Pforte handelt nicht mehr (Rescue-Weg).
#
# Wie akte-qemu.sh unter echtem KVM; die Bilder bleiben zwischen den Booten
# erhalten (der Stand soll ja überleben). Nutzung: scripts/tafel-qemu.sh
# [--timeout SEK]. Erfolg: Exit 0 wenn alle vier Läufe grün; 1 bei Abweichung;
# 2 wenn die Umgebung fehlt.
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
ARBEIT="$PROJEKT/.tmp/ross/m21/pforte"
mkdir -p "$ARBEIT"

TIMEOUT=180
[[ "${1:-}" == "--timeout" ]] && TIMEOUT="$2"

# Die State-Partition beginnt auf dem mkgpt-Bild bei LBA 24582; der Tafel-Stand
# liegt bei +36 (direkt hinter dem Journal), der Boden bei +68.
STAAT=24582
TAFEL_LBA=$(( STAAT + 36 ))
BODEN_LBA=$(( STAAT + 68 ))
KANDIDAT_LBA=2048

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

echo "== Kandidat bauen (Wechsel seq 2 gegen die eingebrannte Starttafel) =="
# Der Kandidat tritt dem Fremd-Anker ("Ross M21 Fremdanker Probe", Zweck
# modul) bei; der Verwaltungs-Anker unterschreibt, der Verlags-Anker bleibt
# als update-Anker. Derselbe Schluessel, mit dem scripts/mkbtrfs.py
# --fremdpaket das Fremd-Paket signiert.
"$CARGO_HOME/bin/cargo" run -q --release -p rossanker --example tafel_bauen -- \
  --seq 2 --n 1 --gegen "$ROSS/rossanker/fixtures/starttafel.bin" \
  --out "$ARBEIT/kandidat.bin" --rahmen "$ARBEIT/kandidat.rahm" \
  --anker-text "Ross Verlagsschluessel M13":update \
  --anker-text "Ross M21 Fremdanker Probe":modul \
  --anker-text "Ross M21 Tafelverwaltung Platzhalter":tafel \
  || { echo "FEHLER: Kandidat nicht gebaut"; exit 2; }

echo "== Medien bauen (Ross-Platte + Wechselmedium mit Kandidat + ESP) =="
rm -rf "$ARBEIT"/*.img "$ARBEIT"/serial-*.log "$ARBEIT"/qmp.sock
python3 "$ROSS/scripts/mkbtrfs.py" --fremdpaket "$ARBEIT/btrfs.img" >/dev/null
python3 "$ROSS/scripts/mkupdate.py" --in "$ARBEIT/btrfs.img" \
  --out "$ARBEIT/depot-falsch.bin" --falsch >/dev/null
"$CARGO_HOME/bin/cargo" run --release -q -p rossblk --example mkgpt -- \
  "$ARBEIT/journal-nvme.img" --btrfs "$ARBEIT/btrfs.img" \
  --depot "$ARBEIT/depot-falsch.bin" >/dev/null 2>&1 \
  || { echo "FEHLER: mkgpt baute die Platte nicht"; exit 2; }
# Wechselmedium: nacktes Nullbild, der Kandidat-Rahmen liegt bei LBA 2048 —
# nackt, ohne Dateisystem (der Kernel liest ihn ueber BlockIO).
truncate -s 16M "$ARBEIT/wechsel.img"
dd if="$ARBEIT/kandidat.rahm" of="$ARBEIT/wechsel.img" bs=512 \
  seek="$KANDIDAT_LBA" conv=notrunc status=none
python3 "$ROSS/scripts/mkfat.py" "$ARBEIT/esp.img" "$EFI" EFI/BOOT/BOOTX64.EFI >/dev/null
cp -f "$PREFIX/usr/share/OVMF/OVMF_CODE_4M.fd" "$ARBEIT/"
cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_rw.fd" "$ARBEIT/OVMF_VARS_rw.fd" 2>/dev/null ||
  cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_4M.fd" "$ARBEIT/OVMF_VARS_rw.fd"

# Kernel-Marker (journal- und nvme-Modul in efi_main).
MARK_FRAGE="Anker-Tafel: Kandidat seq"
MARK_WEHR="Anker-Tafel: keine Taste"
MARK_WECHSEL="Anker-Tafel: gewechselt"
MARK_STAND="Anker-Tafel: Stand von der Scheibe"
MARK_LOS="niemand beglaubigt (fail-closed)"
MARK_RESCUE="Wechsel nicht möglich (Rescue)"
MARK_ROLLE="gilt nicht — Wechsel abgelehnt"
MARK_PAKET="Paket: Vorrat gebaut"
MARK_PANIK="[PANIK]:"
# Ende eines Laufs ist die Journal-Sicherung: sie liegt am Boot-Ende und beweist
# nebenbei, dass die Meldungen (S-3) den Boot überdauert haben.
MARK_ENDE="Journal: auf Scheibe gesichert"
MARK_RUHE="Paketverwaltung ruht (fail-closed)"
PLATTE="$ARBEIT/journal-nvme.img"

# Der Rahmen steht im Bild — Pruefsumme des Gebiets ab LBA 2048 (Wehr-Beweis).
rahmen_pruefsumme() {
  python3 - "$1" "$KANDIDAT_LBA" <<'PY'
import hashlib, sys
with open(sys.argv[1], "rb") as f:
    f.seek(int(sys.argv[2]) * 512)
    print(hashlib.sha256(f.read(4096)).hexdigest())
PY
}

# ---- Ein Pforten-Boot: QEMU mit zwei NVMe-Platten + QMP-Taste ----------------
# $1 = Laufname, $2 = "taste" wenn per QMP 't' gegeben werden soll. Ende ist die
# Journal-Sicherung am Boot-Ende — sie liegt nach Pforte und Paket-Sonde.
tafel_boot() {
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
  # Taste erst, wenn die Frage steht — echter Tastendruck, kein Rat, und
  # mit Wiederholung, denn die Pforte hoert mehrere Sekunden lang.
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
    # Bleibt der Serienausgang ganz leer, stimmt mit dem Start etwas nicht
    # (Firmware fehlt, Bild gesperrt) — nicht drei Minuten lang warten.
    if [[ $waited -eq 150 && ! -s "$ser" ]]; then
      echo "  FEHLER: $ser bleibt leer — der Gast meldet nichts (Firmware?)."
      break
    fi
    sleep 0.2; waited=$(( waited + 1 ))
  done
  sleep 1  # Rest-Protokoll nachlaufen lassen
  if [[ $erreicht -eq 0 && $fruehtod -eq 1 ]]; then
    echo "  FEHLER: QEMU starb vor der Journal-Sicherung — stderr:"
    tail -3 "$ARBEIT/qemu-$name.log" | sed 's/^/    /'
    echo "  (Protokoll: $ser)"
  fi
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  [[ -n "$geschmack" ]] && { kill "$getan" 2>/dev/null || true; wait "$getan" 2>/dev/null || true; }
  # Bildsperren gibt QEMU erst mit sicherem Exit frei — kurz nachsetzen.
  for _ in $(seq 1 50); do
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.2
  done
  [[ $erreicht -eq 1 ]]
}

# Der Paket-Bericht: "Paket: Vorrat gebaut — N Paket(e), M abgewiesen."
# Der Grund der Zaehlung (M21-2-C): Schluessel gilt, Gegenpruefung fehlt.
MARK_GEGEN="Gegenpruefung: /Pakete/fremd.schub.rpp — keine gueltige Pruefer-Urkunde gefunden"

vorrat() { # $1 = Protokoll; setzt VORRAT und ABWIESEN
  local zeile
  zeile=$(grep -aF "$MARK_PAKET" "$1" | tail -1)
  VORRAT=$(printf '%s' "$zeile" | grep -oE '[0-9]+ Paket' | grep -oE '[0-9]+')
  ABWIESEN=$(printf '%s' "$zeile" | grep -oE '[0-9]+ abgewiesen' | grep -oE '[0-9]+')
}

FEHLER=0
sag() { printf '  %s\n' "$1"; }

# ---- Lauf 1: Kandidat liegt, niemand antwortet — Wehr -----------------------
echo "== Lauf 1 (Wehr: Kandidat liegt bereit, keine Taste) =="
RAHMEN_VOR=$(rahmen_pruefsumme "$ARBEIT/wechsel.img")
if ! tafel_boot wehr; then
  sag "FEHLER: Lauf 1 erreichte die Journal-Sicherung nicht."
  FEHLER=1
else
  S="$ARBEIT/serial-wehr.log"
  grep -qaF "$MARK_PANIK" "$S" && { sag "FEHLER: Lauf 1 meldete [PANIK]."; FEHLER=1; }
  grep -qa "$MARK_FRAGE" "$S" || { sag "FEHLER: die Pforte fragte nicht."; FEHLER=1; }
  grep -qa "$MARK_WEHR" "$S" || { sag "FEHLER: die Wehr meldete nicht."; FEHLER=1; }
  if [[ "$(rahmen_pruefsumme "$ARBEIT/wechsel.img")" == "$RAHMEN_VOR" ]]; then
    sag "Wehr OK: ohne Befehl bleibt das Wechselmedium unbeschrieben."
  else
    sag "FEHLER: Wechselmedium OHNE Befehl beschrieben — S-5 verletzt."
    FEHLER=1
  fi
  if grep -qa "fremd.schub.rpp abgewiesen — Signaturschluessel nicht auf der Tafel" "$S"; then
    sag "Wurzel seq 1: Fremd-Paket abgewiesen — Grund benannt (Schluessel nicht auf der Tafel)."
  else
    sag "FEHLER: Lauf 1 weist das Fremd-Paket nicht benannt ab: $(grep -a 'fremd.schub' "$S" | tail -1)"
    FEHLER=1
  fi
  vorrat "$S"
  [[ "${VORRAT:-x}" == "0" ]] || { sag "FEHLER: Lauf 1 nimmt etwas an (${VORRAT:-?})."; FEHLER=1; }
  # M15-2 (V3, docs/33): die Absage der Ausführungspforte ist ein Fund aus
  # fremder Quelle — sie steht als Journal-Satz auf der Scheibe. Der Text
  # „Start aus fremder Quelle” wird ausschließlich von melde_fremde_quelle
  # geschrieben (Art::FremdeQuelle); der Grundtext stammt aus der Pforte.
  # Der Rohcheck beweist: der V3-Fund überlebt den Boot (S-3).
  FUND=$(dd if="$PLATTE" bs=512 skip=$(( STAAT + 3 )) count=32 status=none \
    | grep -ac 'Start aus fremder Quelle' || true)
  FUND_GRUND=$(dd if="$PLATTE" bs=512 skip=$(( STAAT + 3 )) count=32 status=none \
    | grep -ac 'fremd.schub.rpp abgewiesen — Signaturschluessel nicht auf der Tafel' || true)
  if [[ "$FUND" -ge 1 && "$FUND_GRUND" -ge 1 ]]; then
    sag "Journal-Rohcheck: der V3-Fund steht im Journal — fremde Quelle, Grund benannt (S-3)."
  else
    sag "FEHLER: der V3-Fund steht nicht im Journal (Funde: ${FUND:-0}, Grund: ${FUND_GRUND:-0})."
    FEHLER=1
  fi
fi

# ---- Lauf 2: echter Tastendruck 'T' — Wechsel wird vollzogen ----------------
echo "== Lauf 2 (Befehl: Taste T — Wechsel auf seq 2) =="
if ! tafel_boot wechsel taste; then
  sag "FEHLER: Lauf 2 erreichte die Journal-Sicherung nicht (Taste kam nicht an?)."
  FEHLER=1
else
  S="$ARBEIT/serial-wechsel.log"
  grep -qaF "$MARK_PANIK" "$S" && { sag "FEHLER: Lauf 2 meldete [PANIK]."; FEHLER=1; }
  grep -qa "$MARK_WECHSEL" "$S" || { sag "FEHLER: der Wechsel wurde nicht gemeldet."; FEHLER=1; }
  grep -qa "gesichert" "$S" || { sag "FEHLER: Wechsel ohne Ruecklesung bestaetigt."; FEHLER=1; }
  if grep -qa "fremd.schub.rpp abgewiesen" "$S"; then
    sag "FEHLER: die Signatur-Stufe weist nach dem Wechsel noch ab — Anker nicht getreten."
    FEHLER=1
  elif grep -qaF "$MARK_GEGEN" "$S"; then
    vorrat "$S"
    if [[ "${VORRAT:-x}" == "0" ]]; then
      sag "Anker getreten: der Absage-Grund wandert von der Signatur- zur"
      sag "Zaehlung-Stufe (Gegenpruefung fehlt — urkunden-qemu.sh haelt sie bereit)."
    else
      sag "FEHLER: ohne Buendel duerfte nichts im Vorrat stehen (Vorrat ${VORRAT:-?})."
      FEHLER=1
    fi
  else
    sag "FEHLER: kein Grund-Wandel am Fremd-Paket — Wechsel wirkungslos?"
    sag "$(grep -a 'fremd.schub' "$S" | tail -1)"
    FEHLER=1
  fi
fi

# ---- Stand-Pruefung am Bild (dieselbe Lesebahn wie im Kernel) --------------
echo "== Stand-Pruefung (State-Partition des Bildes) =="
if STAND=$(timeout 120 "$CARGO_HOME/bin/cargo" run -q --release -p ross-kernel \
    --example tafel_stand -- --bild "$PLATTE" --staat "$STAAT" \
    --tafel 36 --boden 68 --journal 2>&1); then
  printf '%s\n' "$STAND" | sed 's/^/  /'
  printf '%s' "$STAND" | grep -q "STAND: seq 2" \
    || { sag "FEHLER: der Stand auf der Scheibe ist nicht seq 2."; FEHLER=1; }
  printf '%s' "$STAND" | grep -q "BODEN: gemerkt seq 2" \
    || { sag "FEHLER: der Anti-Rollback-Boden fehlt."; FEHLER=1; }
  printf '%s' "$STAND" | grep -q "c69508695a0356d382837dfb207199e3b9a3330fb941a23d6fa6d6e03108bc2c" \
    || { sag "FEHLER: der Fremd-Anker steht nicht auf der Tafel im Bild."; FEHLER=1; }
  printf '%s' "$STAND" | grep -qa "Anker-Tafel: gewechselt" \
    || { sag "FEHLER: der Wechsel steht nicht im Journal (S-3)."; FEHLER=1; }
  [[ $FEHLER -eq 0 ]] && sag "Stand, Boden und Journal-Satz am Bild bestaetigt."
else
  sag "FEHLER: Stand-Leser verwirft das Bild: $(printf '%s\n' "$STAND" | tail -1)"
  FEHLER=1
fi

# ---- Lauf 3: Stand von der Scheibe, Wiederholung abgelehnet ----------------
echo "== Lauf 3 (Stand: seq 2 ohne Taste; Kandidat seq 2 ist Wiederholung) =="
if ! tafel_boot stand; then
  sag "FEHLER: Lauf 3 erreichte die Journal-Sicherung nicht."
  FEHLER=1
else
  S="$ARBEIT/serial-stand.log"
  grep -qaF "$MARK_PANIK" "$S" && { sag "FEHLER: Lauf 3 meldete [PANIK]."; FEHLER=1; }
  grep -qa "$MARK_STAND" "$S" || { sag "FEHLER: der Stand wurde nicht geladen."; FEHLER=1; }
  grep -qa "$MARK_STAND — seq 2" "$S" \
    || { sag "FEHLER: Stand-Laeden meldet nicht seq 2."; FEHLER=1; }
  grep -qa "$MARK_WECHSEL" "$S" && { sag "FEHLER: Wechsel ohne Befehl vollzogen."; FEHLER=1; }
  grep -qa "$MARK_ROLLE" "$S" \
    || { sag "FEHLER: die Wiederholung des Kandidaten wurde nicht abgelehnt."; FEHLER=1; }
  if grep -qa "fremd.schub.rpp abgewiesen" "$S"; then
    sag "FEHLER: der geladene Stand gilt nicht — Signatur-Stufe weist noch ab."
    FEHLER=1
  elif grep -qaF "$MARK_GEGEN" "$S"; then
    vorrat "$S"
    if [[ "${VORRAT:-x}" == "0" ]]; then
      sag "Stand wirkt: Grund bleibt die Zaehlung (seq 2 ohne Taste, Anker gilt)."
    else
      sag "FEHLER: ohne Buendel duerfte nichts im Vorrat stehen (Vorrat ${VORRAT:-?})."
      FEHLER=1
    fi
  else
    sag "FEHLER: geladener Stand ändert nichts am Paket-Urteil."
    sag "$(grep -a 'fremd.schub' "$S" | tail -1)"
    FEHLER=1
  fi
fi

# ---- Lauf 4: Stand weg, Boden merkt seq 2 — fail-closed ---------------------
echo "== Lauf 4 (Rueckbau: Stand geloescht, Boden merkt seq 2) =="
RUECK="$ARBEIT/rueckbau-nvme.img"
cp -f "$PLATTE" "$RUECK"
PLATTE="$RUECK"
python3 - "$RUECK" "$TAFEL_LBA" <<'PY'
import sys
with open(sys.argv[1], "r+b") as f:
    f.seek(int(sys.argv[2]) * 512)
    f.write(bytes(512))
PY
if ! tafel_boot rueckbau; then
  sag "FEHLER: Lauf 4 erreichte die Journal-Sicherung nicht."
  FEHLER=1
else
  S="$ARBEIT/serial-rueckbau.log"
  grep -qaF "$MARK_PANIK" "$S" && { sag "FEHLER: Lauf 4 meldete [PANIK]."; FEHLER=1; }
  grep -qa "$MARK_LOS" "$S" \
    || { sag "FEHLER: Lauf 4 beglaubigt stillschweigend etwas."; FEHLER=1; }
  grep -qa "$MARK_RESCUE" "$S" \
    || { sag "FEHLER: die Pforte handelt trotz wurzelloser Wurzel."; FEHLER=1; }
  grep -qa "Starttafel bleibt" "$S" && { sag "FEHLER: stiller Rueckfall auf die Starttafel."; FEHLER=1; }
  grep -qa "$MARK_STAND" "$S" && { sag "FEHLER: ein gelöschter Stand gilt als geladen."; FEHLER=1; }
  grep -qa "$MARK_RUHE" "$S" \
    || { sag "FEHLER: die Verwaltung arbeitet trotz wurzelloser Wurzel weiter."; FEHLER=1; }
  grep -qa "fremd.schub.rpp — " "$S" \
    && { sag "FEHLER: ohne Wurzel wird ein Angebot durchgewinkt."; FEHLER=1; }
  grep -qa "$MARK_PAKET" "$S" \
    && { sag "FEHLER: Vorrats-Bericht ohne gültige Wurzel."; FEHLER=1; }
  sag "Wurzellos: die Verwaltung ruht — kein Angebot wird beglaubigt."
fi
PLATTE="$ARBEIT/journal-nvme.img"

echo
if [[ $FEHLER -eq 0 ]]; then
  echo "== GRUEN: die Pforte fragt und wechselt nur auf echten Tastendruck (S-5);"
  echo "   der Stand ueberlebt den Boot, der Boden wehrt den Rueckbau ab, der"
  echo "   Fremd-Anker tritt nur auf Befehl bei — und derselbe Wechsel steht im"
  echo "   Journal (S-3). =="
  exit 0
else
  echo "== ABWEICHUNG — Protokolle: $ARBEIT/serial-*.log =="
  exit 1
fi
