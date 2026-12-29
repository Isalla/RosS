#!/usr/bin/env bash
# Ross M17-1 — die Geräte-Schau unter QEMU: ACPI- und PCI-Inventar als Boot-Beweis.
#
# Was dieser Harness zeigt (docs/35, M17-1-Abnahme), und nur was er zeigt:
#   ACPI   Der RSDP kommt aus den UEFI-Config-Tafeln; die Wurzel heißt XSDT ab
#      Fassung 2 (Zeiger ≠ 0) und sonst RSDT. Kopf-Prüfung ist Grenze → Kennung
#      → Länge → Quersumme; jede gerufene Tabelle zählt, jeder Fehlweg nennt
#      einen Grund. Absagen müssen 0 sein — fail-closed, kein Panic.
#   PCI    Der PciIo-Walk liest jeden Konfigraum; verworfen dürfen 0 Handles
#      sein. Deutet wird nur Ist/Maske — die Vermessung schreibt nichts.
#   Bindung Die Klassen-Tafel bindet nachweislich: nvme, ahci, netz, ton, usb,
#      bruecke und bildwerk (03/80). Der VGA-Kopf (03/00) bleibt Absicht ohne
#      Bindung — die GOP-Leinwand gehört der Firmware (M5-1-Lehre). Beide
#      Köpfe tragen dasselbe Vendor:Device 1234:1111 und binden doch verschieden:
#      die Klasse entscheidet, nie die Kennung allein (§17).
#   Boot   Nach der Schau läuft der normale Boot bis zum Journal-Report durch —
#      das Inventar bricht den Boot nicht.
#
# Nutzung:  scripts/gervat-qemu.sh [--timeout SEK]
# Erfolg:   Exit 0 wenn Inventar und Boot grün sind; Exit 1 bei Abweichung;
#           Exit 2 wenn die Umgebung fehlt — keine Panik.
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
ARBEIT="$PROJEKT/.tmp/ross/m17/gervat"
mkdir -p "$ARBEIT"

TIMEOUT=150
[[ "${1:-}" == "--timeout" ]] && TIMEOUT="$2"

if [[ ! -r /dev/kvm || ! -w /dev/kvm ]]; then
  echo "ABSAGE: /dev/kvm nicht lesbar/schreibbar — echtes KVM nicht verfuegbar."
  exit 2
fi

echo "== Kernel bauen (uefi-Target, .tools-Toolchain) =="
"$CARGO_HOME/bin/cargo" build --release --target x86_64-unknown-uefi \
  -p ross-kernel --features efi 2>&1 | tail -1
EFI="$ROSS/target/x86_64-unknown-uefi/release/ross-kernel.efi"
[[ -f "$EFI" ]] || { echo "FEHLER: $EFI nicht gefunden"; exit 2; }

echo "== ESP und Blindplatte bauen =="
python3 "$ROSS/scripts/mkfat.py" "$ARBEIT/esp.img" "$EFI" EFI/BOOT/BOOTX64.EFI >/dev/null
truncate -s 16M "$ARBEIT/nvme.img"
cp -f "$PREFIX/usr/share/OVMF/OVMF_CODE_4M.fd" "$ARBEIT/"
cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_4M.fd" "$ARBEIT/OVMF_VARS_rw.fd"
rm -f "$ARBEIT/serial.log" "$ARBEIT/qemu.log"

SER="$ARBEIT/serial.log"
echo "== Boot mit festgenageltem Gerätebestand (docs/35) =="
"$PREFIX/usr/bin/qemu-system-x86_64" \
  -L "$PREFIX/usr/share/qemu" \
  -machine q35,accel=kvm -cpu host,+vmx \
  -m 512 -display none -vga std -no-reboot \
  -serial file:"$SER" \
  -drive if=pflash,format=raw,readonly=on,file="$ARBEIT/OVMF_CODE_4M.fd" \
  -drive if=pflash,format=raw,file="$ARBEIT/OVMF_VARS_rw.fd" \
  -drive format=raw,file="$ARBEIT/esp.img" \
  -drive if=none,id=nvm,format=raw,file="$ARBEIT/nvme.img" \
  -device nvme,serial=ross,drive=nvm \
  -netdev user,id=n0 -device e1000,netdev=n0,romfile= \
  -device ich9-usb-ehci1,id=usb,romfile= \
  -device ich9-usb-uhci1,masterbus=usb.0,firstport=0,romfile= \
  -device secondary-vga,romfile= \
  -audiodev none,id=n0 -device intel-hda,romfile= -device hda-duplex,audiodev=n0 \
  >/dev/null 2>"$ARBEIT/qemu.log" &
pid=$!
erreicht=0
waited=0
for _ in $(seq 1 $(( TIMEOUT * 5 ))); do
  grep -qaF "Verkettung ok" "$SER" 2>/dev/null && { erreicht=1; break; }
  kill -0 "$pid" 2>/dev/null || break
  if [[ $waited -eq 200 && ! -s "$SER" ]]; then
    echo "  FEHLER: $SER bleibt leer — der Gast meldet nichts (Firmware?)."
    break
  fi
  sleep 0.2; waited=$(( waited + 1 ))
done
sleep 1  # Rest-Protokoll nachlaufen lassen
kill "$pid" 2>/dev/null || true
wait "$pid" 2>/dev/null || true

FEHLER=0
sag() { printf '  %s\n' "$1"; }
[[ $erreicht -eq 1 ]] || { sag "FEHLER: der Boot erreichte den Journal-Report nicht."; FEHLER=1; }
grep -qaF "[PANIC]:" "$SER" && { sag "FEHLER: der Boot meldete [PANIC]."; FEHLER=1; }

# ---- ACPI: Wurzel gewählt, jede Tafel geprüft, jede Absage benannt ----------
grep -qaE '^akpi: (XSDT|RSDT) nennt ([0-9]+) Tabellen — geprueft \2, absagen 0\.[[:space:]]*$' "$SER" \
  || { sag "FEHLER: keine ACPI-Zeile mit geprueft == genannt und 0 Absagen."; FEHLER=1; }
grep -qaE '^akpi: .*FACP' "$SER" \
  || { sag "FEHLER: die FACP fehlt in der Liste der geprüften Tabellen."; FEHLER=1; }

# ---- PCI: jeder Handle gedeutet, keiner verworfen -----------------------------
grep -qaE '^pci: [0-9]+ PciIo-Handles gelesen, 0 verworfen\.[[:space:]]*$' "$SER" \
  || { sag "FEHLER: der PciIo-Walk verwarf Handles oder meldete nicht."; FEHLER=1; }

# ---- Bindung: die Tafel trifft nach Klassen -----------------------------------
grep -qaE "  [0-9a-f]{2}:[0-9a-f]{2}\.[0-9a-f] 1b36:0010 .*Treiber 'nvme'" "$SER" \
  || { sag "FEHLER: der NVMe-Controller (01/08) bindete nicht als 'nvme'."; FEHLER=1; }
grep -qaE "8086:2922 .*Treiber 'ahci'" "$SER" \
  || { sag "FEHLER: der AHCI-Controller (01/06) bindete nicht als 'ahci'."; FEHLER=1; }
grep -qaE "8086:100e .*Treiber 'netz'" "$SER" \
  || { sag "FEHLER: der e1000 (02/00) bindete nicht als 'netz'."; FEHLER=1; }
grep -qaE "8086:2668 .*Treiber 'ton'" "$SER" \
  || { sag "FEHLER: HD-Audio (04/03) bindete nicht als 'ton'."; FEHLER=1; }
grep -qaE "8086:293a .*Treiber 'usb'" "$SER" \
  || { sag "FEHLER: USB EHCI (0c/03) bindete nicht als 'usb'."; FEHLER=1; }
grep -qaE "8086:2934 .*Treiber 'usb'" "$SER" \
  || { sag "FEHLER: USB UHCI (0c/03) bindete nicht als 'usb'."; FEHLER=1; }
grep -qaE "1234:1111 .*Treiber 'bildwerk'" "$SER" \
  || { sag "FEHLER: die Zusatz-Anzeige (03/80) bindete nicht als 'bildwerk'."; FEHLER=1; }
grep -qaE "1234:1111 .*kein Treiber" "$SER" \
  || { sag "FEHLER: der VGA-Kopf (03/00) wurde gebunden — er gehört der Firmware."; FEHLER=1; }
grep -qaE "8086:2918 .*Treiber 'bruecke'" "$SER" \
  || { sag "FEHLER: die ISA-Brücke (06/01) bindete nicht als 'bruecke'."; FEHLER=1; }

# ---- Zusammenfassung: 11 Geräte, 9 gebunden (2 ohne Bindung: VGA + SMBus) -----
grep -qaE '^Inventar: 11 Geraete, 9 gebunden — ' "$SER" \
  || { sag "FEHLER: die Erfindung-Zusammenfassung meldet nicht 11 Geräte / 9 gebunden."; FEHLER=1; }
for posten in "bildwerk 1" "bruecke 2" "nvme 1" "netz 1" "usb 2" "ton 1" "ahci 1"; do
  grep -qaF "$posten" "$SER" \
    || { sag "FEHLER: in der Zählung fehlt '$posten'."; FEHLER=1; }
done

echo
echo "== Inventar-Auszug (Seriellog) =="
grep -aE '^(akpi|pci|Inventar)|^  [0-9a-f]{2}:' "$SER" | sed 's/^/  /'
echo

if [[ $FEHLER -eq 0 ]]; then
  echo "GERAETE-SCHAU QEMU: GRÜN — ACPI-Wurzel prüfsummengeprüft (0 Absagen),"
  echo "  PciIo-Walk ohne Verwurf, Bindung nach Klassen (nvme/ahci/netz/ton/usb/"
  echo "  bruecke/bildwerk), VGA 03/00 bewusst ungebunden, Boot läuft durch (docs/35 M17-1)."
else
  echo "GERAETE-SCHAU QEMU: ABWEICHUNG — siehe die FEHLER-Zeilen oben."
fi
exit $FEHLER
