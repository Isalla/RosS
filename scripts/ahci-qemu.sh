#!/usr/bin/env bash
# Ross M18-1 — Ross' eigener SATA-Weg unter QEMU: ich9-ahci-Beweis an einer
# echten Platte.
#
# Was dieser Harness zeigt (docs/36, M18-1-Abnahme), und nur was er zeigt:
#   Bindung   Ross' AHCI-Treiber (Crate rossahci) bindet den ich9-ahci
#             ueber PciIo und die Inventar-Schleuse (Klasse 01h/06h/Progif 01h),
#             faehrt GHC-Reset, Port-Engines und IDENTIFY selbst — die Zeile
#             "Ross' AHCI steht" beweist den Treiber, nicht die Firmware.
#   Beweis    Dieselbe Datei (/login.wav, 12 MiB) liest der Gast einmal ueber
#             den UEFI-BlockIO-Pfad (Firmware-Treiber) und einmal ueber Ross'
#             AHCI durch denselben Btrfs-Stapel — nur ein identischer SHA-256
#             beider Pfade laesst den Treiber durch.
#   Rueckgabe Nach dem Beweis bindet Ross die Firmware wieder an; die
#             Anmeldung laeuft danach ueber den BlockIO-Weg — die Rueckgabe
#             hat nichts kaputtgemacht.
#   Fail-closed Leere Ports und CD-Signaturen nennt der Treiber benannt und
#             faehrt den Beweis nicht; der Boot laeuft weiter.
#
# Nutzung:  scripts/ahci-qemu.sh [--timeout SEK]   (ROSS_KVM=1 wie ueblich)
# Erfolg:   Exit 0 bei vollem Beweis; Exit 1, wenn eine Zeile fehlt.
set -euo pipefail
cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

ROSS="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PREFIX="$ROSS/.tools/qemu"
ARBEIT="$ROSS/.tools/ahci"
export LD_LIBRARY_PATH="$PREFIX/usr/lib/x86_64-linux-gnu"
export RUSTUP_HOME="$ROSS/.tools/rustup"
export CARGO_HOME="$ROSS/.tools/cargo"
unset RUSTUP_TOOLCHAIN

TIMEOUT=480
[[ "${1:-}" == "--timeout" ]] && TIMEOUT="$2"

echo "== Kernel bauen (uefi-Target, .tools-Toolchain) =="
"$CARGO_HOME/bin/cargo" build --release --target x86_64-unknown-uefi \
  -p ross-kernel --features efi 2>&1 | tail -1

echo "== Testplatte bauen (Ross-Layout mit Kontentop, Paketen, login.wav) =="
mkdir -p "$ARBEIT"
python3 "$ROSS/scripts/mkbtrfs.py" --login "$ROSS/scripts/fixtures/login.wav" --pakete \
  "$ARBEIT/btrfs.img" >/dev/null
"$CARGO_HOME/bin/cargo" run --release -q -p rossinstall --example plattenbauer -- \
  "$ARBEIT/ross-disk.img" --groesse 32 --bild "$ARBEIT/btrfs.img" \
  --admin anna/sicher-geheim --nutzer bob/standard/klein-1234

echo "== ESP bauen =="
EFI="$ROSS/target/x86_64-unknown-uefi/release/ross-kernel.efi"
python3 "$ROSS/scripts/mkfat.py" "$ARBEIT/esp.img" "$EFI" EFI/BOOT/BOOTX64.EFI >/dev/null
cp -f "$PREFIX/usr/share/OVMF/OVMF_CODE_4M.fd" "$ARBEIT/"
cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_4M.fd" "$ARBEIT/OVMF_VARS_rw.fd"

QEMU_MASCHINE=(-machine q35)
if [[ "${ROSS_KVM:-0}" == "1" ]]; then
  QEMU_MASCHINE=(-machine q35,accel=kvm -cpu host,+vmx)
fi

# Der AHCI-Aufbau ist der Beweis selbst: die Ross-Platte haengt als ide-hd
# an einem zusaetzlich eingefuegten ich9-ahci-Port — die Firmware sieht sie
# nur als SATA-Laufwerk, Ross spricht denselben Port selbst. Die ESP liegt
# am q35-eigenen SATA-Controller (Standard-`-drive`), wie in allen anderen
# Harnessen; Ross sieht dort eine Platte ohne GPT und wandert weiter.
gast_start() { # $1 Serial-Log, $2.. weitere QEMU-Schalter
  local ser="$1"; shift
  rm -f "$ser" "$ARBEIT/qmp.sock"
  # Frische OVMF-Variablen je Lauf: ein Gast, der in die Shell faellt,
  # schreibt seine Boot-Ordnung sonst ins naechste Protokoll.
  cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_4M.fd" "$ARBEIT/OVMF_VARS_rw.fd"
  "$PREFIX/usr/bin/qemu-system-x86_64" \
    -L "$PREFIX/usr/share/qemu" \
    "${QEMU_MASCHINE[@]}" -m 512 -display none -vga std -no-reboot \
    -qmp "unix:$ARBEIT/qmp.sock,server=on,wait=off" \
    -serial file:"$ser" \
    -drive format=raw,readonly=on,file="$ARBEIT/OVMF_CODE_4M.fd",if=pflash \
    -drive format=raw,file="$ARBEIT/OVMF_VARS_rw.fd",if=pflash \
    -drive format=raw,file="$ARBEIT/esp.img" \
    -audiodev none,id=n0 -device intel-hda -device hda-duplex,audiodev=n0 \
    -net none \
    "$@" \
    >/dev/null 2>"$ARBEIT/qemu.log" &
}

abwarten() { # $1 Log, $2 Muster, $3 Sekunden, $4 Pid — 0 wenn erreicht
  local log="$1" muster="$2" grenze="$3" pid="$4" warte=0
  while [ "$warte" -lt "$grenze" ]; do
    grep -qaF "$muster" "$log" 2>/dev/null && return 0
    kill -0 "$pid" 2>/dev/null || return 2
    sleep 1; warte=$(( warte + 1 ))
  done
  return 1
}

phase() { # $1 Name, $2 Muster, $3 Sekunden, $4 Pid, $5 Log
  local grenze=$(( TIMEOUT > $3 ? $3 : TIMEOUT ))
  if abwarten "$5" "$2" "$grenze" "$4"; then
    echo "  Ross: $1"
  else
    echo "  WARTENZEIT ueberschritten: $1 (Muster: $2)"
  fi
}

FEHLER=0
sag() { printf '  %s\n' "$1"; FEHLER=1; }

# ---------------------------------------------------------------------------
# Lauf 1 — Hauptbeweis: Platte am AHCI-Port, Datei auf beiden Pfaden.
# ---------------------------------------------------------------------------
echo "== Lauf 1: Ross-Platte am ich9-ahci =="
SER="$ARBEIT/serial-lauf1.log"
gast_start "$SER" \
  -drive format=raw,if=none,id=sata0,file="$ARBEIT/ross-disk.img" \
  -device ich9-ahci,id=ahci0 \
  -device ide-hd,drive=sata0,bus=ahci0.0
pid=$!
phase "AHCI-Bindung steht" "Ross' AHCI steht" 300 "$pid" "$SER"
phase "SHA-Beweis geschrieben" "AHCI-Beweis:" 240 "$pid" "$SER"
# An Anmeldung vorbei ueber den zurueckgegebenen BlockIO-Weg: der letzte
# Beweis, dass die Rueckgabe nichts kaputtgemacht hat.
phase "Konsent-Karte wartet" "Antwort j oder n" 240 "$pid" "$SER"
python3 "$ROSS/scripts/qmp-tippen.py" "$ARBEIT/qmp.sock" \
  --pause 400 --wort j || echo "  (Konsent-Taste nicht uebergeben)"
phase "Anschlagtafel offen" "Anschlagtafel offen" 300 "$pid" "$SER"
python3 "$ROSS/scripts/qmp-tippen.py" "$ARBEIT/qmp.sock" \
  --pause 90 --wort anna --ret --wort sicher-geheim --ret \
  || echo "  (Anmeldung nicht getippt)"
phase "Anmeldung angemeldet" "anna (Admin) angemeldet" 240 "$pid" "$SER"
sleep 2
kill "$pid" 2>/dev/null || true
wait "$pid" 2>/dev/null || true

[[ -s "$SER" ]] || { sag "FEHLER: $SER bleibt leer — der Gast meldet nichts."; }
grep -qaF "[PANIC]:" "$SER" && { sag "FEHLER: der Boot meldete [PANIC]."; }

grep -qaF "Firmware-Treiber von Ross' AHCI abgemeldet" "$SER" \
  || sag "FEHLER: OVMFs AhciDxe ging Ross nicht von den Registern."
grep -qaE "AHCI-Controller \([0-9a-f]{4}:[0-9a-f]{4}\): Ross' AHCI steht" "$SER" \
  || sag "FEHLER: der ich9-ahci bindete nicht ueber Ross' eigenen Treiber."
grep -qaF "derselbe SHA-256" "$SER" \
  || sag "FEHLER: BlockIO und Ross' AHCI ergaben keinen identischen SHA-256 derselben Datei."
grep -qaF "SHA-256 verschieden" "$SER" \
  && sag "FEHLER: die beiden Pfade meldeten verschiedene Hashwerte."
grep -qaF "Firmware-Treiber zurueckangebunden" "$SER" \
  || sag "FEHLER: Ross gab den Controller nicht an die Firmware zurueck."
grep -qaF "Login: anna (Admin) angemeldet." "$SER" \
  || sag "FEHLER: die Anmeldung nach der Rueckgabe gelang nicht (BlockIO-Weg defekt?)."

# ---------------------------------------------------------------------------
# Lauf 2 — Fail-closed leerer Port: der eingefuegte AHCI traegt kein
# Laufwerk; die Ross-Platte liegt derweil an virtio-blk (dort findet
# Pfad 1 die Datei). Der q35-eigene SATA-Port traegt die ESP — Ross steht
# dort, findet aber keine GPT und wandert weiter: keine Panik, nur Zeilen.
# ---------------------------------------------------------------------------
echo "== Lauf 2: AHCI-Port leer (fail-closed) =="
SER2="$ARBEIT/serial-lauf2.log"
gast_start "$SER2" \
  -drive format=raw,if=virtio,file="$ARBEIT/ross-disk.img" \
  -device ich9-ahci,id=ahci1
pid=$!
phase "Leerer Port benannt" "gescheitert — KeinGeraet" 300 "$pid" "$SER2"
phase "Beweis benannt entfallen" "Beweis entfaellt" 240 "$pid" "$SER2"
phase "Boot laeuft weiter" "Antwort j oder n" 240 "$pid" "$SER2"
sleep 2
kill "$pid" 2>/dev/null || true
wait "$pid" 2>/dev/null || true

grep -qaF "[PANIC]:" "$SER2" && { sag "FEHLER: Lauf 2 meldete [PANIC]."; }
grep -qaF "gescheitert — KeinGeraet" "$SER2" \
  || sag "FEHLER: der leere AHCI-Port wurde nicht als KeinGeraet benannt."
grep -qaF "derselbe SHA-256" "$SER2" \
  && sag "FEHLER: Lauf 2 behauptete einen SHA-Beweis ohne Scheibe am geprueften Port."

# ---------------------------------------------------------------------------
# Lauf 3 — Fail-closed CD-Signatur: nur ein ide-cd am eingefuegten Port
# (kein Laufwerk). Die Ross-Platte liegt wieder an virtio-blk.
# ---------------------------------------------------------------------------
echo "== Lauf 3: AHCI-Port traegt nur ein CD-Laufwerk (fail-closed) =="
# Zweitkopie der ESP als CD-Rohling: der eingebettete SATA-Port (00:1f.2)
# haelt die echte bootfahige ESP — am eingefuegten ich9-ahci hängt
# ausschliesslich ein ide-cd, das Ross als FremdeSignatur abweisen muss.
cp -f "$ARBEIT/esp.img" "$ARBEIT/esp-cd.iso"
SER3="$ARBEIT/serial-lauf3.log"
gast_start "$SER3" \
  -drive format=raw,if=virtio,file="$ARBEIT/ross-disk.img" \
  -drive format=raw,if=none,id=cd0,readonly=on,file="$ARBEIT/esp-cd.iso" \
  -device ich9-ahci,id=ahci1 \
  -device ide-cd,drive=cd0,bus=ahci1.0
pid=$!
phase "CD-Signatur benannt" "FremdeSignatur(" 300 "$pid" "$SER3"
phase "Beweis benannt entfallen" "Beweis entfaellt" 240 "$pid" "$SER3"
phase "Boot laeuft weiter" "Antwort j oder n" 240 "$pid" "$SER3"
sleep 2
kill "$pid" 2>/dev/null || true
wait "$pid" 2>/dev/null || true

grep -qaF "[PANIC]:" "$SER3" && { sag "FEHLER: Lauf 3 meldete [PANIC]."; }
grep -qaF "FremdeSignatur(" "$SER3" \
  || sag "FEHLER: die CD-Signatur wurde nicht als FremdeSignatur benannt."
grep -qaF "derselbe SHA-256" "$SER3" \
  && sag "FEHLER: Lauf 3 behauptete einen SHA-Beweis mit einem CD-Laufwerk am geprueften Port."

# ---------------------------------------------------------------------------
echo "== Konsolenauszug (Lauf 1) =="
grep -aE 'AHCI|AHBI|Login:' "$SER" | head -n 20 || true

if [[ $FEHLER -eq 0 ]]; then
  echo "AHCI-Beweis: BESTANDEN — BlockIO und Ross' AHCI lesen dieselbe Scheibe, gleicher SHA-256; leere und fremde Ports bleiben benannt."
  exit 0
else
  echo "AHCI-Beweis: FEHLER — siehe Liste oben. Protokolle: $SER, $SER2, $SER3"
  exit 1
fi
