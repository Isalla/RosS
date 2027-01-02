#!/usr/bin/env bash
# Ross M22-2 — der 82599ES am echten Silizium: Ross' zweiter Netz-Kern
# (`rossnet::neun_zehn`) am durchgereichten Port (docs/41).
#
# Was dieser Harness zeigt, und nur was er zeigt:
#   Bindung     Der durchgereichte 82599ES erscheint im Inventar als Geraet
#               8086:10fb und bindet als 'netz' — dieselbe Bindung wie beim
#               e1000, die Faehigkeits-Zeile entscheidet ueber das Treiber-Hand.
#   Naht        Ross erreicht BAR0 ueber PciIo, faehrt den Reset am echten
#               Silizium und liest die Visitenkarte aus `RAL(0)/RAH(0)` — die
#               MAC-Zeile stammt aus dem Blech, nicht aus dem Mock.
#   Link-Oder-Absage  Steht kein Glas-Partner am Port, nennt der Kern das
#               benannt ("kein Link — benannte Absage") und der Boot laeuft
#               weiter. Ein Blindgriff in die Pakete eines Mediums ohne Link
#               ist kein Beweis (§17).
#   Keine Panik Jeder Fehlerpfad nennt sich; der Boot kippt nie.
#
# Nicht hier: Paket-Austausch ueber die Bahn (M22-3), Dienst darauf (M22-4).
#
# Umgebung: verschachtelte Durchreichung braucht echtes KVM und eine
# IOMMU-Gruppe — der Port muss am Treiber `vfio-pci` haengen. Der Harness
# bindet nichts selbst um (das waere ein Eingriff ins System); er nennt den
# Vorbereitungs-Schritt und sagt sonst benannt ab.
#
# Nutzung:  scripts/glasfaser-qemu.sh [--timeout SEK]
#           ROSS_82599=0000:06:10.0  — Port erzwungen (Default: Suche)
# Erfolg:   Exit 0 bei vollem Beweis; Exit 1, wenn eine Zeile fehlt;
#           Exit 2, wenn die Umgebung fehlt — keine Panik.
set -uo pipefail
cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

ROSS="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PREFIX="$ROSS/.tools/qemu"
ARBEIT="$ROSS/.tools/glasfaser"
export LD_LIBRARY_PATH="$PREFIX/usr/lib/x86_64-linux-gnu"
export RUSTUP_HOME="$ROSS/.tools/rustup"
export CARGO_HOME="$ROSS/.tools/cargo"
unset RUSTUP_TOOLCHAIN

TIMEOUT=480
if [[ "${1:-}" == "--timeout" && -n "${2:-}" ]]; then TIMEOUT="$2"; fi

# ---------------------------------------------------------------------------
# Umgebungs-Pforte — alles Fail-closed, jede Absage benannt.
# ---------------------------------------------------------------------------
# KVM ist Wunsch, nicht Bedingung: Durchreichung faehrt auch unter TCG
# (langsamer, gleiche Beweiskraft — die Register stehen im Blech).
ACCEL="kvm"
CPU="host"
if [[ ! -r /dev/kvm || ! -w /dev/kvm ]]; then
  ACCEL="tcg"
  CPU="max"
  echo "HINWEIS: /dev/kvm nicht zugaenglich — der Lauf faehrt mit TCG."
fi

# Der Port: entweder genannt (ROSS_82599) oder gesucht — und nur brauchbar,
# wenn er am Treiber vfio-pci haengt. Ein Port am Gast-eigenen `ixgbe` ist
# belegt; ein Port ohne IOMMU-Gruppe ist nicht durchreichbar. Die Suche
# laeuft im Hauptlauf, damit die Funde erhalten bleiben (in einer
# Teilmenge einer Befehlsersetzung gingen sie verloren).
PORT=""
TREIBER=""
gruppe=""
d=""
if [[ -n "${ROSS_82599:-}" ]]; then
  d="/sys/bus/pci/devices/$ROSS_82599"
  if [[ ! -d "$d" && -d "/sys/bus/pci/devices/0000:$ROSS_82599" ]]; then
    d="/sys/bus/pci/devices/0000:$ROSS_82599"
  fi
  if [[ ! -d "$d" ]]; then
    echo "ABSAGE: ROSS_82599=$ROSS_82599 — kein solches PCI-Geraet."
    exit 2
  fi
fi
for gerat in /sys/bus/pci/devices/0000:*; do
  if [[ -n "$d" ]]; then
    [[ "$gerat" == "$d" ]] || continue
  fi
  [[ -r "$gerat/vendor" && -r "$gerat/device" ]] || continue
  hersteller="$(tr -d '\n' < "$gerat/vendor")"
  produkt="$(tr -d '\n' < "$gerat/device")"
  [[ "$hersteller" == "0x8086" && "$produkt" == "0x10fb" ]] || continue
  PORT="${gerat#/sys/bus/pci/devices/}"
  [[ -e "$gerat/driver" ]] && TREIBER="$(basename "$(readlink -f "$gerat/driver")")"
  [[ -e "$gerat/iommu_group" ]] && gruppe="$(basename "$(readlink -f "$gerat/iommu_group")")"
  break
done
if [[ -n "$d" && -z "$PORT" ]]; then
  echo "ABSAGE: ROSS_82599=$ROSS_82599 ist kein 82599ES (8086:10fb) — kein Blindgriff."
  exit 2
fi

if [[ -z "$PORT" ]]; then
  echo "ABSAGE: kein 82599ES (8086:10fb) in diesem System — Durchreichung fehlt."
  echo "  Der Harness erfindet keinen Port; ohne Blech gilt docs/41: Beweise am"
  echo "  datenblatt-treuen Mock (Host), Silizium-Abnahme spaeter."
  exit 2
fi

if [[ "${TREIBER:-}" != "vfio-pci" ]]; then
  echo "ABSAGE: Port $PORT haengt am Treiber '${TREIBER:-keiner}', nicht an vfio-pci."
  echo "  Vorbereitung (ausdruecklich nicht automatisiert — root, unterbricht"
  echo "  die Netzwerkverbindung des Gastes nur, wenn es DIESER Port ist):"
  echo "    sudo modprobe vfio-pci"
  echo "    echo $PORT | sudo tee /sys/bus/pci/devices/$PORT/driver/unbind"
  echo "    echo 8086 10fb | sudo tee /sys/bus/pci/drivers/vfio-pci/new_id"
  if [[ -z "$gruppe" ]]; then
    echo "  Außerdem fehlt dem Port eine IOMMU-Gruppe — ohne IOMMU ist keine"
    echo "  Durchreichung moeglich (vfio-pci ohne IOMMU ist hier nicht gebaut)."
    echo "  Im Build-Gast hilft nur ein vIOMMU der aeussern Maschine, z. B."
    echo "  -device intel-iommu,intremap=on,caching-mode=on, dann Neustart."
    exit 2
  fi
  echo "    (Gruppe $gruppe — Geraete derselben Gruppe muessen mit umgezogen werden)"
  exit 2
fi

if [[ -z "$gruppe" || ! -r "/dev/vfio/$gruppe" ]]; then
  echo "ABSAGE: IOMMU-Gruppe ${gruppe:-unbekannt} ist nicht lesbar — vfio-Zugang fehlt."
  exit 2
fi

echo "== Port $PORT haengt an vfio-pci (IOMMU-Gruppe $gruppe) =="

echo "== Kernel bauen (uefi-Target, .tools-Toolchain) =="
"$CARGO_HOME/bin/cargo" build --release --target x86_64-unknown-uefi \
  -p ross-kernel --features efi 2>&1 | tail -1
EFI="$ROSS/target/x86_64-unknown-uefi/release/ross-kernel.efi"
[[ -f "$EFI" ]] || { echo "FEHLER: $EFI nicht gefunden"; exit 2; }

echo "== ESP bauen =="
mkdir -p "$ARBEIT"
python3 "$ROSS/scripts/mkfat.py" "$ARBEIT/esp.img" "$EFI" EFI/BOOT/BOOTX64.EFI >/dev/null
cp -f "$PREFIX/usr/share/OVMF/OVMF_CODE_4M.fd" "$ARBEIT/"

FEHLER=0
sag() { printf '  %s\n' "$1"; FEHLER=1; }

SER="$ARBEIT/serial.log"
rm -f "$SER" "$ARBEIT/qemu.log"
cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_4M.fd" "$ARBEIT/vars.fd"
echo "== Boot: 82599ES am echten Silizium (vfio-pci $PORT) =="
"$PREFIX/usr/bin/qemu-system-x86_64" \
  -L "$PREFIX/usr/share/qemu" \
  -machine "q35,accel=$ACCEL" -cpu "$CPU" \
  -m 512 -display none -vga std -no-reboot \
  -serial file:"$SER" \
  -drive if=pflash,format=raw,readonly=on,file="$ARBEIT/OVMF_CODE_4M.fd" \
  -drive if=pflash,format=raw,file="$ARBEIT/vars.fd" \
  -drive format=raw,file="$ARBEIT/esp.img" \
  -device vfio-pci,host="$PORT",romfile= \
  -net none \
  >/dev/null 2>"$ARBEIT/qemu.log" &
pid=$!

# Der Boot reicht bis zum Journal-Report; QEMU schreibt die Seriell-Datei
# gepuffert, also wird nach der Frist ausgewertet, nicht im Lauf.
waited=0
while [[ $waited -lt $TIMEOUT ]]; do
  kill -0 "$pid" 2>/dev/null || break
  grep -qaF "Verkettung ok" "$SER" 2>/dev/null && break
  sleep 2; waited=$(( waited + 2 ))
done
kill "$pid" 2>/dev/null || true
wait "$pid" 2>/dev/null || true
sleep 1

[[ -s "$SER" ]] || { echo "ABSAGE: $SER bleibt leer — der Gast meldet nichts (vfio-Aufschlag?)."; tail -5 "$ARBEIT/qemu.log"; exit 2; }
# Der Boot-reportet sich selbst; fehlt er, ist das eine Abweichung, kein Schweigen.
if grep -qaF "[PANIC]:" "$SER"; then sag "FEHLER: der Boot meldete [PANIC]."; fi
grep -qaF "Verkettung ok" "$SER" \
  || sag "FEHLER: der Boot erreichte den Journal-Report nicht — siehe $SER."

# --- Beweiskette -------------------------------------------------------------
grep -qaE '^  [0-9a-f:.]+ 8086:10fb .*Treiber '\''netz'\''' "$SER" \
  || sag "FEHLER: der 82599ES bindete nicht als 'netz' (docs/41 M22-1-Zeile?)."
grep -qaF "Netz (8086:10fb): 82599-Kern steht" "$SER" \
  || sag "FEHLER: Ross' zweiter Kern erreichte das Blech nicht — keine Visitenkarte."
grep -qaE 'MAC [0-9a-f]{2}(:[0-9a-f]{2}){5} aus RAL, Reset quittiert' "$SER" \
  || sag "FEHLER: MAC nicht aus RAL(0)/RAH(0) gelesen oder Reset nicht quittiert."
# Link steht oder ist benannt — beides erlaubt, Schweigen nicht.
grep -qaE "Netz \(8086:10fb\): (Link oben|kein Link — benannte Absage)" "$SER" \
  || sag "FEHLER: der Link-Stand bleibt unbenannt (weder Link noch Absage)."
grep -qaF "Netz (8086:10fb): Werke gestellt." "$SER" \
  || sag "FEHLER: der Kern stellte seine Werke nicht zurück (abschalten ohne Meldung?)."
# Der e1000-Kern darf dem 82599 nie zu Leibe rücken (§17).
grep -qaF "Netz (8086:10fb): eigener Treiber steht — MAC" "$SER" \
  && sag "FEHLER: der e1000-Kern griff in den 82599 — falscher Kern am Blech!"
# Dienst-Bahnen (M4) sagen benannt ab, statt blind zu senden (M22-4). Wo sie
# gar nicht aufrufen (kein Modell auf den Scheiben), ist keine Zeile recht —
# verboten ist nur eine Dienst-Zeile am 82599 ohne die Absage.
if grep -aE '(KI-Dienst|Cloud) \(8086:10fb\)' "$SER" | tr -d '\r' \
     | grep -avF "Absage benannt" | grep -q .; then
  sag "FEHLER: eine Dienst-Bahn griff am 82599 ohne benannte Absage (§17, M22-4)."
  grep -aE '(KI-Dienst|Cloud) \(8086:10fb\)' "$SER" | tr -d '\r' | head -4 | sed 's/^/      /'
fi

echo "== Konsolenauszug =="
grep -aE '8086:10fb|Inventar: ' "$SER" | tr -d '\r' | head -n 20 || true

if [[ $FEHLER -eq 0 ]]; then
  echo "GLASFASER-BLECH: GRÜN — der 82599ES bindet als 'netz', Ross' zweiter Kern"
  echo "  erreicht BAR0, der Reset ist quittiert und die MAC steht aus RAL am"
  echo "  echten Silizium; der Link-Stand ist benannt, die Dienst-Bahn sagt"
  echo "  benannt ab (docs/41 M22-2). Paket-Austausch folgt mit M22-3."
else
  echo "GLASFASER-BLECH: ABWEICHUNG — siehe die FEHLER-Zeilen oben. Protokoll: $SER"
fi
exit $FEHLER
