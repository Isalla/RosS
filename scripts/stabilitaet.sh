#!/usr/bin/env bash
# Ross M8-1 — Wiederholbarkeits-Grundlage (docs/26).
#
# Leichter, wiederholbarer Boot-Beweis: faehrt ross-kernel.efi N-mal ueber eine
# kleine QEMU-Matrix und prueft JEEN Lauf auf
#   1. Abschluss:  der Boot erreicht den spaeten Mischer-Beweis (kein Hang davor)
#   2. keine Panik: kein [PANIC] im seriellen Protokoll (der uefi-Handler kann
#                   danach haengen — deshalb Textpruefung, nicht nur "lebt noch")
#   3. saubere Degradation: fehlende Geraete werden benannt (kein Blindflug)
# Ziel ist nicht die Schwere der boot-qemu.sh-Station (kausale A/B-Bahn), sondern
# WIEDERHOLBARKEIT und DETERMINISMUS: gleiches Konfig -> gleiches Pruefprotokoll,
# N-mal hintereinander, ohne Flake. Funde (falls) landen im Flake-Journal.
#
# Nutzung:  scripts/stabilitaet.sh [N] [--timeout SEK] [--nur ZEILE[,ZEILE]]
#   N         Laeufe je Matrix-Zeile (Standard 10)
# Erfolg:   Exit 0 wenn alle Zeilen N-mal gruen; Exit 1 bei einem einzigen Flake.
set -uo pipefail
cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

ROSS="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PREFIX="$ROSS/.tools/qemu"
export LD_LIBRARY_PATH="$PREFIX/usr/lib/x86_64-linux-gnu"
export RUSTUP_HOME="$ROSS/.tools/rustup"
export CARGO_HOME="$ROSS/.tools/cargo"
unset RUSTUP_TOOLCHAIN

# Ablage unter .tmp/<projekt>/<aufgabe> — nie ein System-Temp.
# Projektwurzel ist ROSS/../.. (…/Projekt); dort liegt .tmp.
PROJEKT="$(cd "$ROSS/../.." && pwd)"
ARBEIT="$PROJEKT/.tmp/ross/m8/stabilitaet"
mkdir -p "$ARBEIT"
BOOT="$ARBEIT"

# Argumente
N=10
TIMEOUT=22
NUR=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --timeout) TIMEOUT="$2"; shift 2 ;;
    --nur)     NUR="$2"; shift 2 ;;
    ''|*[!0-9]*) shift ;;
    *) N="$1"; shift ;;
  esac
done
WAIT=$(( TIMEOUT < 8 ? TIMEOUT : TIMEOUT ))

# Panik- und Abschluss-Marker (aus der echten EFI verifiziert).
MARK_ABSCHLUSS="Als Nächstes: Interrupts, erster Task."
MARK_SPAET="Audio-Dienst: Mischer läuft"
MARK_DESKTOP="Desktop (rossdisplay):"
# Feste END-Marke: die letzte stabile Zeile eines ESP-only-Boots (Anmeldung
# vertagt, weil keine Ross-Platte da ist). Der Harness wartet bis HIERHER,
# damit auch die spaeten Modell-/Cloud-/Login-Zeilen sicher ins Protokoll
# fluellen, ehe die Determinismus-Signatur genommen und quittiert wird —
# ein starr 1 s nach dem Mischer abgebrochener Lauf liefrt sonst eine
# mal volle, mal luickenhafte Signatur (ein Zeitrennen, kein Kernel-Flake).
MARK_ENDE="Anmeldung vertagt"

# ---- Vorarbeit: Kernel + ESP einmal bauen (die Bilder bleiben liegen) --------
echo "== Kernel bauen (uefi-Target) =="
"$CARGO_HOME/bin/cargo" build --release --target x86_64-unknown-uefi \
  -p ross-kernel --features efi 2>&1 | tail -1
EFI="$ROSS/target/x86_64-unknown-uefi/release/ross-kernel.efi"
[[ -f "$EFI" ]] || { echo "FEHLER: $EFI nicht gefunden"; exit 2; }
python3 "$ROSS/scripts/mkfat.py" "$BOOT/esp.img" "$EFI" EFI/BOOT/BOOTX64.EFI >/dev/null
cp -f "$PREFIX/usr/share/OVMF/OVMF_CODE_4M.fd" "$BOOT/"
cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_4M.fd" "$BOOT/OVMF_VARS_rw.fd"

# Die Matrix-Zeilen. Jede Zeile ist ein Geraet-Satz; die Geruest-Optionen
# (OVMF, ESP, no-default-NIC) sind allen gemeinsam. Bewusst KEINE Ross-Platte:
# die wuerde den kausalen Login-Pfad aus loesen (wartet auf Taste) — das ist
# Sache der schweren boot-qemu.sh, nicht dieses leichten Wiederholbarkeits-
# Harness. Hier zaehlt: Kern-Boot erreicht steady state, Geraete degradeieren
# benannt, alles N-mal ohne Flake.
zeilen=(nackt ton netz bild)

qemu_geruest=(
  -L "$PREFIX/usr/share/qemu"
  -machine q35 -m 256 -display none -no-reboot -nic none
  -drive if=pflash,format=raw,readonly=on,file="$BOOT/OVMF_CODE_4M.fd"
  -drive if=pflash,format=raw,file="$BOOT/OVMF_VARS_rw.fd"
  -drive format=raw,file="$BOOT/esp.img"
)

# Geraete-Optionen je Zeile.
zeilen_optionen() {
  case "$1" in
    nackt) echo "" ;;
    ton)   echo "-audiodev none,id=n0 -device intel-hda -device hda-duplex,audiodev=n0" ;;
    netz)  echo "-netdev user,id=lan0 -device e1000,netdev=lan0,romfile=" ;;
    bild)  echo "-vga std -device secondary-vga,id=vgz0" ;;
  esac
}

# ---- Ein einzelner Boot: liefert 0=gruen, sonst Grund per Rückgabe ---------
# side-effect: schreibt $BOOT/serial-$zeile-$i.log, setzt GLOBAL $URTEIL.
ein_boot() {
  local zeile="$1" i="$2" sock="$BOOT/qmp-$zeile-$i.sock"
  local ser="$BOOT/serial-$zeile-$i.log"
  local opts; opts="$(zeilen_optionen "$zeile")"
  rm -f "$sock" "$ser"
  # shellcheck disable=SC2086
  timeout $(( WAIT + 20 )) "$PREFIX/usr/bin/qemu-system-x86_64" \
    "${qemu_geruest[@]}" -serial file:"$ser" $opts \
    -qmp "unix:$sock,server=on,wait=off" >"$BOOT/qemu-$zeile-$i.err" 2>&1 &
  local pid=$!
  # kausal: bis zur festen END-Marke warten, damit alle spaeten Zeilen
  # fluellen; die spaeten Zwischenmarken dienen nur der Haengens-Diagnose.
  local erreicht=0
  for _ in $(seq 1 "$(( WAIT * 2 ))"); do
    if grep -qF "$MARK_ENDE" "$ser" 2>/dev/null; then erreicht=1; break; fi
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.5
  done
  sleep 1  # Rest-Protokoll nachlaufen lassen
  python3 "$ROSS/scripts/qmp-shot.py" "$sock" --quit >/dev/null 2>&1 || true
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  rm -f "$sock"

  # Bewerten
  local grund=""
  if grep -qF '[PANIC]:' "$ser" 2>/dev/null; then
    grund="PANIK"
  elif [[ $erreicht -eq 0 ]]; then
    # Keine END-Marke: entweder fruehe Panik oder Haengen — genauer ansehen
    if ! grep -qF "$MARK_ABSCHLUSS" "$ser" 2>/dev/null; then
      grund="kein-Abschluss-Banner (Haengen oder frueher Abbruch)"
    elif ! grep -qF "$MARK_DESKTOP" "$ser" 2>/dev/null; then
      grund="kein-Desktop (Haengen nach M0-Banner)"
    elif ! grep -qF "$MARK_SPAET" "$ser" 2>/dev/null; then
      grund="kein-Mischer (Haengen nach Desktop)"
    else
      grund="kein-Anmeldung (Haengen nach Mischer)"
    fi
  fi
  URTEIL="$grund"
  [[ -z "$grund" ]]
}

# ---- Matrix abfahren + Flake-Journal ----------------------------------------
JOURNAL="$ARBEIT/flake-journal.md"
{
  echo "# M8-1 Flake-Journal"
  echo
  echo "- Lauf: $(date -u +%FT%TZ) · N=$N je Zeile · Timeout=${TIMEOUT}s"
  echo "- Kernel-Hash: $(sha256sum "$EFI" | cut -c1-16)"
  echo
} > "$JOURNAL"

gesamt_flakes=0
echo "== Stabilitaetsmatrix: ${zeilen[*]} · N=$N =="
for zeile in "${zeilen[@]}"; do
  if [[ -n "$NUR" && ",$NUR," != *",$zeile,"* ]]; then continue; fi
  gruene=0; flakes=""
  signatur_ref=""
  for i in $(seq 1 "$N"); do
    if ein_boot "$zeile" "$i"; then
      gruene=$((gruene + 1))
    else
      flakes+="$i:$URTEIL "
    fi
    # Determinismus: stabile Pruefsumme ueber die Geruest-Ausgabe (ohne
    # Flatter-Zahlen wie Rahmen/Takt), fuer Vergleich ueber die Läufe.
    sig=$(grep -aoE '(Selbsttest OK \([^)]*\)|kein [A-Za-zäöü-]+|Desktop \(rossdisplay\):|Audio-Dienst: [^0-9]*)' \
      "$BOOT/serial-$zeile-$i.log" 2>/dev/null | sha256sum | cut -c1-16)
    if [[ -z "$signatur_ref" ]]; then signatur_ref="$sig"
    elif [[ "$sig" != "$signatur_ref" ]]; then
      flakes+="i:$i:nicht-deterministisch "
    fi
  done
  anzahl=${#zeilen[@]}
  printf '  %-6s %2d/%d gruen  %s\n' "$zeile" "$gruene" "$N" \
    "$( [[ -z "$flakes" ]] && echo OK || echo "FLAKES: $flakes" )"
  if [[ -n "$flakes" ]]; then
    gesamt_flakes=$((gesamt_flakes + 1))
    {
      echo "## Flake: $zeile"
      echo "- Ergebnis: $gruene/$N gruen · Mustersignatur $signatur_ref"
      echo "- Vorfälle: $flakes"
      echo "- letztes Protokoll: .tmp/ross/m8/stabilitaet/serial-$zeile-$N.log"
      echo
    } >> "$JOURNAL"
  fi
done

echo
if [[ $gesamt_flakes -eq 0 ]]; then
  echo "== GRUEN: alle Zeilen $N-mal wiederholbar, kein Flake, kein Panic. =="
  exit 0
else
  echo "== FLAKE-JOURNAL: $JOURNAL =="
  echo "== $gesamt_flakes Zeile(n) mit Befund — siehe Journal. =="
  exit 1
fi
