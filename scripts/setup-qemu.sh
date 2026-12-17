#!/usr/bin/env bash
# Ross M0: QEMU + OVMF in .tools/qemu bereitstellen, OHNE Systeminstallation.
#
# Weg: Debian-Pakete nur herunterladen (apt-get download) und mit dpkg -x ins
# Projektpraefix entpacken. Es wird nichts mit dpkg -i / apt installiert.
# Benotigt: Netzwerk, Debian-basiertes System, Entpack-Werkzeuge.
#
# Nutzung:  scripts/setup-qemu.sh   (einmalig pro Maschine)
set -euo pipefail

ROSS="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
mkdir -p "$ROSS/.tools"   # mktemp-Template unten braucht das Verzeichnis
PREFIX="$ROSS/.tools/qemu"
TMP="$(mktemp -d "$ROSS/.tools/qemu-debs.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

# qemu-System + OVMF-Firmware + direkte/transitive Libs, die auf schlanke
# Systemen fehlen konnen (zweite Zeile = Transitiv-Ebene von libpmem/librdmacm).
PKGS="qemu-system-x86 qemu-system-common qemu-system-data qemu-utils ovmf seabios
libpixman-1-0 libslirp0 libfdt1
libcapstone5 libjpeg62-turbo libpmem1 librdmacm1t64 libibverbs1 libvdeplug2t64
libaio1t64 libndctl6 libdaxctl1 libnl-3-200 libnl-route-3-200"

echo "== Pakete herunterladen =="
cd "$TMP"
# shellcheck disable=SC2086
apt-get download $PKGS

echo "== Ins Projektpraefix entpacken =="
mkdir -p "$PREFIX"
for d in ./*.deb; do dpkg -x "$d" "$PREFIX"; done
# QEMU sucht ROMs (VGA-BIOS etc.) im Datadir — seabios liegt separat drin.
cp -n "$PREFIX"/usr/share/seabios/*.bin "$PREFIX/usr/share/qemu/" 2>/dev/null || true

echo "== Funktionspruefung =="
export LD_LIBRARY_PATH="$PREFIX/usr/lib/x86_64-linux-gnu"
missing=$(ldd "$PREFIX/usr/bin/qemu-system-x86_64" | grep "not found" || true)
if [[ -n "$missing" ]]; then
  echo "Fehlende Libs:"
  echo "$missing"
  exit 1
fi
"$PREFIX/usr/bin/qemu-system-x86_64" --version | head -1
ls "$PREFIX/usr/share/OVMF/OVMF_CODE_4M.fd" >/dev/null && echo "OVMF ok"
echo "QEMU_SETUP_OK"
