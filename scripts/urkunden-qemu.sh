#!/usr/bin/env bash
# Ross M21-2-C — die Gegenprüfung: echtes Siegel allein öffnet kein Fremd-Paket.
#
# Was dieser Harness zeigt (docs/39, M21-2-C), und nur was er zeigt:
#   1  WEHR: Kandidat seq 2 liegt, niemand antwortet. Das Fremd-Paket bleibt an
#      der ERSTEN Stufe hängen: sein Schluessel gilt nicht (M21-2-B unverändert).
#   2  OHNE BEILAGE: ein Tastendruck 'T' wechselt auf seq 2 — der Fremdanker
#      gilt, die Kette lässt das Paket durch. Aber es liegt kein Urkunden-
#      Bündel: die ZÄHLUNG nimmt das Angebot zurück, der Grund steht benannt
#      im Journal (S-3, roh auf der Scheibe nachgewiesen).
#   3  MIT BEILAGE: derselbe Wechsel, aber ein gültiges Bündel liegt in /Pakete
#      (ein Prüfer, Zweck `pruefung` auf der neuen Tafel, gebunden an den
#      Paket-DIGEST) — das Fremd-Paket bleibt im Vorat. Die Verlagspakete
#      (update-Anker) brauchen keine Urkunde: die Pflicht richtet sich nach
#      dem Zweck des Autors, der Verlag prüft nie sich selbst.
#   4  FREMDER PRÜFER: ein Bündel von einem Schluessel, der nicht auf der
#      Tafel steht, zählt nicht; die Absage nennt die Urkunde und den Grund.
#
# Wie tafel-qemu.sh unter echtem KVM; die Bilder bleiben unter .tmp.
# Nutzung: scripts/urkunden-qemu.sh [--timeout SEKUNDEN]
set -uo pipefail

ROSS="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROSS"
PREFIX="$ROSS/.tools/qemu"
export LD_LIBRARY_PATH="$PREFIX/usr/lib/x86_64-linux-gnu"
export RUSTUP_HOME="$ROSS/.tools/rustup"
export CARGO_HOME="$ROSS/.tools/cargo"
export PATH="$CARGO_HOME/bin:$PATH"
unset RUSTUP_TOOLCHAIN

# Arbeits- und Temp-Ordner unter .tmp/<projekt>/<aufgabe> — nie ein System-Temp.
PROJEKT="$(cd "$ROSS/../.." && pwd)"
export TMPDIR="$PROJEKT/.tmp/ross/m21"
mkdir -p "$TMPDIR"
ARBEIT="$TMPDIR/gegenpruefung"
mkdir -p "$ARBEIT"

TIMEOUT=180
[[ "${1:-}" == "--timeout" ]] && TIMEOUT="$2"

# State-Partition auf dem mkgpt-Bild: Journal ab +3, Tafel-Stand +36, Boden +68.
STAAT=24582
KANDIDAT_LBA=2048

if [[ ! -r /dev/kvm || ! -w /dev/kvm ]]; then
  echo "ABSAGE: /dev/kvm nicht lesbar/schreibbar — echtes KVM nicht verfuegbar."
  exit 2
fi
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

echo "== Fremd-Paket-Bytes (deterministisch wie mkbtrfs --fremdpaket) =="
# Derselbe Aufruf, dieselben Bytes: das Buendel bindet den DIGEST der
# Paket-Bytes, nie einen Dateinamen (§17).
python3 - "$ROSS" "$ARBEIT" <<'PY'
import hashlib, os, sys

sys.path.insert(0, os.path.join(sys.argv[1], "scripts"))
import mkpaket  # noqa: E402

SAMEN = hashlib.sha256(b"Ross M21 Fremdanker Probe").digest()
bytes_ = mkpaket.modul_rpp("fremd.schub", "1.0.0", 7, "optional", samen=SAMEN)
with open(os.path.join(sys.argv[2], "fremd.rpp"), "wb") as f:
    f.write(bytes_)
print("  fremd.rpp: {} Byte, Digest {}".format(len(bytes_), hashlib.sha256(bytes_).hexdigest()[:16]))
PY

echo "== Buendel bauen (Host-Beispiel urkunden_bauen — zweite Implementierung) =="
"$CARGO_HOME/bin/cargo" run -q --release -p rossanker --example urkunden_bauen -- \
  --paket "$ARBEIT/fremd.rpp" --out "$ARBEIT/urkunden-gueltig.rpk" --zweck modul \
  --pruefer-text "Ross M21 Prueferanker Probe" >/dev/null \
  || { echo "FEHLER: gueltiges Buendel nicht gebaut"; exit 2; }
"$CARGO_HOME/bin/cargo" run -q --release -p rossanker --example urkunden_bauen -- \
  --paket "$ARBEIT/fremd.rpp" --out "$ARBEIT/urkunden-fremd.rpk" --zweck modul \
  --pruefer-text "Ross M21 Fremder Prüfer" >/dev/null \
  || { echo "FEHLER: Fremd-Buendel nicht gebaut"; exit 2; }

echo "== Kandidat seq 2 (Verlag update, Fremd modul, Pruefer pruefung) =="
"$CARGO_HOME/bin/cargo" run -q --release -p rossanker --example tafel_bauen -- \
  --seq 2 --n 1 --gegen "$ROSS/rossanker/fixtures/starttafel.bin" \
  --out "$ARBEIT/kandidat.bin" --rahmen "$ARBEIT/kandidat.rahm" \
  --anker-text "Ross Verlagsschluessel M13":update \
  --anker-text "Ross M21 Fremdanker Probe":modul \
  --anker-text "Ross M21 Prueferanker Probe":pruefung \
  --anker-text "Ross M21 Tafelverwaltung Platzhalter":tafel \
  || { echo "FEHLER: Kandidat nicht gebaut"; exit 2; }

echo "== Medien bauen (drei Platten: leer / gueltiges Buendel / Fremd-Buendel) =="
rm -f "$ARBEIT"/*.img "$ARBEIT"/serial-*.log "$ARBEIT"/qmp.sock "$ARBEIT"/*.ppm "$ARBEIT"/*.png
baue_platte() { # $1 = Zielbild, Rest = mkbtrfs-Flaggen
  local ziel="$1"; shift
  python3 "$ROSS/scripts/mkbtrfs.py" "$@" "$ARBEIT/btrfs-bild.img" >/dev/null
  python3 "$ROSS/scripts/mkupdate.py" --in "$ARBEIT/btrfs-bild.img" \
    --out "$ARBEIT/depot-falsch.bin" --falsch >/dev/null
  "$CARGO_HOME/bin/cargo" run --release -q -p rossblk --example mkgpt -- \
    "$ziel" --btrfs "$ARBEIT/btrfs-bild.img" --depot "$ARBEIT/depot-falsch.bin" \
    >/dev/null 2>&1 || { echo "FEHLER: mkgpt baute $ziel nicht"; exit 2; }
}
baue_platte "$ARBEIT/platte-leer.img" --fremdpaket
baue_platte "$ARBEIT/platte-gueltig.img" --pakete --fremdpaket \
  --buendel "$ARBEIT/urkunden-gueltig.rpk"
baue_platte "$ARBEIT/platte-fremd.img" --fremdpaket \
  --buendel "$ARBEIT/urkunden-fremd.rpk"

# Wechselmedium (Kandidat bei LBA 2048, nackt) und ESP — wie tafel-qemu.sh.
truncate -s 16M "$ARBEIT/wechsel.img"
dd if="$ARBEIT/kandidat.rahm" of="$ARBEIT/wechsel.img" bs=512 \
  seek="$KANDIDAT_LBA" conv=notrunc status=none
python3 "$ROSS/scripts/mkfat.py" "$ARBEIT/esp.img" "$EFI" EFI/BOOT/BOOTX64.EFI >/dev/null
cp -f "$PREFIX/usr/share/OVMF/OVMF_CODE_4M.fd" "$ARBEIT/"
cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_rw.fd" "$ARBEIT/OVMF_VARS_rw.fd" 2>/dev/null ||
  cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_4M.fd" "$ARBEIT/OVMF_VARS_rw.fd"

# Kernel-Marker (journal-, nvme- und pakete-Modul in efi_main). Der Fund-Name
# ist der Ablage-Pfad — die Sonde nennt ihn, wo sie ihn gelesen hat (§18).
MARK_FRAGE="Anker-Tafel: Kandidat seq"
MARK_WEHR="Anker-Tafel: keine Taste"
MARK_WECHSEL="Anker-Tafel: gewechselt"
MARK_PAKET="Paket: Vorrat gebaut"
MARK_KETTE="/Pakete/fremd.schub.rpp abgewiesen — Signaturschluessel nicht auf der Tafel"
MARK_OHNE="Gegenpruefung: /Pakete/fremd.schub.rpp — keine gueltige Pruefer-Urkunde gefunden"
MARK_FREMDE="Gegenpruefung: /Pakete/fremd.schub.rpp — Urkunde 1: Schluessel nicht auf der Tafel"
MARK_GEGEN="Gegenpruefung:"
MARK_PANIK="[PANIK]:"
# Ende eines Laufs ist die Journal-Sicherung: sie liegt am Boot-Ende und beweist
# nebenbei, dass die Meldungen (S-3) den Boot überdauert haben.
MARK_ENDE="Journal: auf Scheibe gesichert"

# ---- Ein Boot: $1 = Laufname, $2 = Platte, $3 = "taste" wenn 'T' gegeben wird
urkunden_boot() {
  local name="$1" platte="$2" geschmack="${3:-}"
  local ser="$ARBEIT/serial-$name.log"
  cp -f "$platte" "$ARBEIT/platte.img"   # jeder Boot beginnt auf einem frischen Bild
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
    -drive format=raw,file="$ARBEIT/platte.img",if=none,id=nvm0 \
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
  sleep 1  # Rest-Protokoll nachlaufen lassen
  # Bildschirm-Beweis (nicht hart: ohne Grafikkarte gibt es kein Bild).
  python3 "$ROSS/scripts/qmp-shot.py" "$ARBEIT/qmp.sock" "$ARBEIT/$name.ppm" \
    "$ARBEIT/$name.png" >/dev/null 2>&1 || true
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

# Grundlast der Abweisungen: das bewusst falsche Depot im Bild (`mkupdate.py
# --falsch`) weist die Kette immer ab — es zahlt in jede Summe mit.
GRUNDLAST=1

# Der Vorat-Bericht: "Paket: Vorrat gebaut — N Paket(e), M abgewiesen."
vorrat() { # $1 = Protokoll; setzt VORRAT und ABWIESEN
  local zeile
  zeile=$(grep -aF "$MARK_PAKET" "$1" | tail -1)
  VORRAT=$(printf '%s' "$zeile" | grep -oE '[0-9]+ Paket' | grep -oE '[0-9]+')
  ABWIESEN=$(printf '%s' "$zeile" | grep -oE '[0-9]+ abgewiesen' | grep -oE '[0-9]+')
}

FEHLER=0
sag() { printf '  %s\n' "$1"; }

# ---- Lauf 1: niemand antwortet — die Kette bleibt die erste Stufe ------------
echo "== Lauf 1 (Wehr: kein Befehl, der Schluessel des Fremden gilt nicht) =="
if ! urkunden_boot wehr "$ARBEIT/platte-leer.img"; then
  sag "FEHLER: Lauf 1 erreichte die Journal-Sicherung nicht."; FEHLER=1
else
  S="$ARBEIT/serial-wehr.log"
  grep -qaF "$MARK_PANIK" "$S" && { sag "FEHLER: Lauf 1 meldete [PANIK]."; FEHLER=1; }
  grep -qaF "$MARK_WEHR" "$S" || { sag "FEHLER: die Pforte wehrte nicht ab."; FEHLER=1; }
  grep -qaF "$MARK_KETTE" "$S" \
    || { sag "FEHLER: die Ketten-Absage fehlt (M21-2-B veraendert?)."; FEHLER=1; }
  if grep -qaF "$MARK_GEGEN" "$S"; then
    sag "FEHLER: Lauf 1 zaehlt Urkunden, wo die Kette schon absagt."
    FEHLER=1
  fi
  vorrat "$S"
  if [[ "${VORRAT:-x}" == "0" && "${ABWIESEN:-x}" == "$(( GRUNDLAST + 1 ))" ]]; then
    sag "Wehr OK: die erste Stufe (Kette) weist benannt ab — Zählung wirkte nicht."
  else
    sag "FEHLER: Lauf 1 Vorat = ${VORRAT:-?}/${ABWIESEN:-?}, erwartet 0/$(( GRUNDLAST + 1 ))."
    sag "$(grep -aF "$MARK_PAKET" "$S" | tail -1)"
    FEHLER=1
  fi
fi

# ---- Lauf 2: Wechsel, aber KEIN Buendel — die Zaehlung nimmt das Angebot -----
echo "== Lauf 2 (Taste 'T' — seq 2; ohne Beilage nimmt die Zaehlung) =="
if ! urkunden_boot ohne "$ARBEIT/platte-leer.img" taste; then
  sag "FEHLER: Lauf 2 erreichte die Journal-Sicherung nicht."; FEHLER=1
else
  S="$ARBEIT/serial-ohne.log"
  grep -qaF "$MARK_PANIK" "$S" && { sag "FEHLER: Lauf 2 meldete [PANIK]."; FEHLER=1; }
  grep -qaF "$MARK_WECHSEL" "$S" || { sag "FEHLER: der Wechsel blieb aus."; FEHLER=1; }
  grep -qaF "$MARK_OHNE" "$S" || { sag "FEHLER: die benannte Zählungs-Absage fehlt."; FEHLER=1; }
  vorrat "$S"
  if [[ "${VORRAT:-x}" == "0" && "${ABWIESEN:-x}" == "$(( GRUNDLAST + 1 ))" ]]; then
    sag "Angebot zurueckgenommen: echtes Siegel ohne Gegenpruefung oeffnet nichts."
  else
    sag "FEHLER: Lauf 2 Vorat = ${VORRAT:-?}/${ABWIESEN:-?}, erwartet 0/$(( GRUNDLAST + 1 ))."
    sag "$(grep -aE 'Paket:|Gegenpruefung:' "$S" | tail -6)"
    FEHLER=1
  fi
  # S-3: der Grund steht im Journal — roh auf der State-Partition nachgewiesen.
  # Nicht `grep -q` in der Pipeline: Vorzeit-Exit sendet SIGPIPE an dd und
  # pipefail machte die Leitung falsch-negativ; `-c` liest bis EOF.
  ZT=$(dd if="$ARBEIT/platte.img" bs=512 skip="$STAAT" count=700 status=none \
       | grep -ac "Gegenpruefung nicht erreicht")
  if [[ "$ZT" -gt 0 ]]; then
    sag "Journal: die Zählungs-Absage steht benannt auf der Scheibe (S-3)."
  else
    sag "FEHLER: die Zählungs-Absage steht nicht im persistierten Journal."
    FEHLER=1
  fi
fi

# ---- Lauf 3: gueltiges Buendel — Fremd-Paket bleibt, Verlagspakete frei ------
echo "== Lauf 3 (Taste 'T'; gueltiges Buendel — Fremd-Paket bleibt im Vorat) =="
if ! urkunden_boot gueltig "$ARBEIT/platte-gueltig.img" taste; then
  sag "FEHLER: Lauf 3 erreichte die Journal-Sicherung nicht."; FEHLER=1
else
  S="$ARBEIT/serial-gueltig.log"
  grep -qaF "$MARK_PANIK" "$S" && { sag "FEHLER: Lauf 3 meldete [PANIK]."; FEHLER=1; }
  grep -qaF "$MARK_WECHSEL" "$S" || { sag "FEHLER: der Wechsel blieb aus."; FEHLER=1; }
  if grep -qaF "$MARK_GEGEN" "$S"; then
    sag "FEHLER: Lauf 3 weist trotz gueltiger Urkunde ab."
    FEHLER=1
  fi
  vorrat "$S"
  if [[ "${VORRAT:-x}" == "3" && "${ABWIESEN:-x}" == "$GRUNDLAST" ]]; then
    sag "Gegenpruefung erbracht: ein unabhaengiger Pruefer genuegt der Schwelle;"
    sag "die zwei Verlags-Pakete (update-Anker) brauchten keine Urkunde."
  else
    sag "FEHLER: Lauf 3 Vorat = ${VORRAT:-?}/${ABWIESEN:-?}, erwartet 3/0."
    sag "$(grep -aE 'Paket:|Gegenpruefung:' "$S" | tail -6)"
    FEHLER=1
  fi
fi

# ---- Lauf 4: Buendel von fremdem Schluessel — gezaehlt wird nicht ------------
echo "== Lauf 4 (Taste 'T'; Fremd-Pruefer zaehlt nicht, Grund benannt) =="
if ! urkunden_boot fremd "$ARBEIT/platte-fremd.img" taste; then
  sag "FEHLER: Lauf 4 erreichte die Journal-Sicherung nicht."; FEHLER=1
else
  S="$ARBEIT/serial-fremd.log"
  grep -qaF "$MARK_PANIK" "$S" && { sag "FEHLER: Lauf 4 meldete [PANIK]."; FEHLER=1; }
  grep -qaF "$MARK_FREMDE" "$S" \
    || { sag "FEHLER: die benannte Fremd-Urkunden-Absage fehlt."; FEHLER=1; }
  vorrat "$S"
  if [[ "${VORRAT:-x}" == "0" && "${ABWIESEN:-x}" == "$(( GRUNDLAST + 1 ))" ]]; then
    sag "Nur was die Tafel deckt, zaehlt: ein fremder Prueferschluessel wirkt nicht."
  else
    sag "FEHLER: Lauf 4 Vorat = ${VORRAT:-?}/${ABWIESEN:-?}, erwartet 0/$(( GRUNDLAST + 1 ))."
    sag "$(grep -aE 'Paket:|Gegenpruefung:' "$S" | tail -6)"
    FEHLER=1
  fi
fi

echo
if [[ $FEHLER -eq 0 ]]; then
  echo "M21-2-C GEGENPRUEFUNG GRUEN: Kette unveraendert, Zaehlung an der zweiten"
  echo "Stufe, Buendel bindet an Bytes (Digest), Grund benannt im Journal."
  exit 0
else
  echo "M21-2-C GEGENPRUEFUNG ROT — Protokolle unter $ARBEIT"
  exit 1
fi
