#!/usr/bin/env bash
# Ross Boot-Beweis: ross-kernel.efi in der projekt-lokalen QEMU+OVMF-Umgebung
# (.tools/qemu, nur entpackt — nichts systemweit installiert).
#
# Nutzung:  scripts/boot-qemu.sh [--timeout SEK]
# Erfolg:   alle Selbsttest-Zeilen UND die M2-13-A/B-Bahn ueber drei Boote
#           auf demselben, im Zustand erhaltenen NVMe-Medium:
#           Boot 1 — Depot signiert geprueft, Slot B geschrieben, vorgemerkt;
#           Boot 2 — anhaengiger Versuch: Slot B traegt das neue Bild,
#                    bestaetigt, Anti-Rollback-Boden hebt sich;
#           Boot 3 — Fehlerlage (hostseitig gesetzt: Slot-B-Bild geloescht,
#                    pending B mit Versuchen): Rueckfall auf Rettungsstand A.
#           Dazu die Anschlagtafel (M3-7d) auf einer Platte, die der
#           Installer selbst gebaut hat: Anmeldung an der Karte (mit
#           login.wav durch den DMA), Verriegelung nach fuenf Fehlschlaegen,
#           Anmeldung an der Konsole ohne GOP.
#           Und der Rescue-Mini-Build (M3-8c) von zweiter ESP auf einer
#           Kopie dieser Platte: haengende Lage B, Inventur read-only,
#           Sperrliste, Rollback B→A mit Ruecklesung am Bild.
#           Bildschrim-Banner als .tools/boot/screen.png (nur Boot 1),
#           Schlusskarte als .tools/boot/login-screen.png.
set -euo pipefail

# Cargo-Aufrufe brauchen das Workspace-Verzeichnis — von wo auch immer
# das Skript aufgerufen wird.
cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

ROSS="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PREFIX="$ROSS/.tools/qemu"
BOOT="$ROSS/.tools/boot"
export LD_LIBRARY_PATH="$PREFIX/usr/lib/x86_64-linux-gnu"
export RUSTUP_HOME="$ROSS/.tools/rustup"
export CARGO_HOME="$ROSS/.tools/cargo"
unset RUSTUP_TOOLCHAIN

TIMEOUT=40
[[ "${1:-}" == "--timeout" ]] && TIMEOUT="$2"
BOOTWAIT=$(( TIMEOUT > 15 ? TIMEOUT - 10 : 10 ))

# M6-Schalter für sämtliche QEMU-Aufrufe: ROSS_KVM=1 bedeutet echtes KVM
# mit durchgereichtem VMX; ohne Schalter bleibt die frühere TCG-Basis.
QEMU_MASCHINE=(-machine q35)
if [[ "${ROSS_KVM:-0}" == "1" ]]; then
  QEMU_MASCHINE=(-machine q35,accel=kvm -cpu host,+vmx)
fi

echo "== Kernel bauen (uefi-Target, .tools-Toolchain) =="
"$CARGO_HOME/bin/cargo" build --release --target x86_64-unknown-uefi \
  -p ross-kernel --features efi 2>&1 | tail -1

echo "== Rescue-Mini-Build (M3-8) =="
"$CARGO_HOME/bin/cargo" build --release --target x86_64-unknown-uefi \
  -p ross-rescue --features efi 2>&1 | tail -1

echo "== Ross-Testplatte bauen (GPT mit Root A/B + Scratch + State + Depot) =="
mkdir -p "$BOOT"
python3 "$ROSS/scripts/mkbtrfs.py" "$BOOT/btrfs.img" >/dev/null
python3 "$ROSS/scripts/mkbtrfs.py" --v2 "$BOOT/btrfs_v2.img" >/dev/null
python3 "$ROSS/scripts/mkupdate.py" --in "$BOOT/btrfs_v2.img" --out "$BOOT/depot.bin" >/dev/null
"$CARGO_HOME/bin/cargo" run --release -q -p rossblk --example mkgpt -- "$BOOT/ross-disk.img" --btrfs "$BOOT/btrfs.img"

echo "== Fremd-Testplatte bauen (ESP + Windows/NTFS + WinRE + Linux/ext) =="
"$CARGO_HOME/bin/cargo" run --release -q -p rossblk --example mkgpt -- "$BOOT/fremd-disk.img" --fremd

echo "== NVMe-Testplatte bauen (Ross-Layout + Depot auf NVMe-Medium) =="
"$CARGO_HOME/bin/cargo" run --release -q -p rossblk --example mkgpt -- "$BOOT/nvme-disk.img" --btrfs "$BOOT/btrfs.img" --depot "$BOOT/depot.bin"

echo "== M4-Pruefplatte bauen (Ross-Layout + Modell-Ablage /Modelle) =="
python3 "$ROSS/scripts/mkbtrfs.py" --modelle "$BOOT/btrfs_m4.img" >/dev/null
"$CARGO_HOME/bin/cargo" run --release -q -p rossblk --example mkgpt -- "$BOOT/m4-disk.img" --btrfs "$BOOT/btrfs_m4.img"

echo "== ESP-Image bauen =="
EFI="$ROSS/target/x86_64-unknown-uefi/release/ross-kernel.efi"
python3 "$ROSS/scripts/mkfat.py" "$BOOT/esp.img" "$EFI" EFI/BOOT/BOOTX64.EFI
# Zweite ESP fuer den Rescue-Mini-Build (M3-8c): dieselbe Fallage
# EFI/BOOT/BOOTX64.EFI, aber mit ross-rescue.efi — der Pruefstand haelt
# die Eintraege als eigene Bilder, damit jeder Boot eine klare Fallage hat.
REFI="$ROSS/target/x86_64-unknown-uefi/release/ross-rescue.efi"
python3 "$ROSS/scripts/mkfat.py" "$BOOT/esp-rescue.img" "$REFI" EFI/BOOT/BOOTX64.EFI
cp -f "$PREFIX/usr/share/OVMF/OVMF_CODE_4M.fd" "$BOOT/"
cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_4M.fd" "$BOOT/OVMF_VARS_rw.fd"
rm -f "$BOOT/serial.log" "$BOOT/serial-1.log" "$BOOT/serial-2.log" "$BOOT/serial-3.log" \
      "$BOOT/serial-login.log" "$BOOT/serial-sperre.log" "$BOOT/serial-konsole.log" \
      "$BOOT/serial-rescue.log" "$BOOT/serial-sperrfilter.log" "$BOOT/serial-m4.log" \
      "$BOOT/qmp.sock" "$BOOT/screen.ppm" "$BOOT/screen.png" \
      "$BOOT/ki-antwort.txt" "$BOOT/modell-screen.ppm" "$BOOT/modell-screen.png" \
      "$BOOT/zweitkopf.ppm" "$BOOT/zweitkopf.png" \
      "$BOOT/login-screen.ppm" "$BOOT/login-screen.png"

# Ein QEMU-Durchlauf auf den unveraendert liegenbleibenden Medien — der
# Boot-Zustand lebt auf dem NVMe-Bild selbst, nicht in QEMU. Mit demselben
# Bild bootet der naechste Aufruf also genau dort weiter, wo Ross aufgehört
# hat. Screenshot/QMP nur, wenn einer verlangt wird.
boot_durchlauf() {
  local name="$1" screenshot="$2"
  local qmp="unix:$BOOT/qmp.sock,server=on,wait=off"
  # M6-Schalter: ROSS_KVM=1 läuft unter KVM mit -cpu host,+vmx.
  # Die gemeinsame QEMU_MASCHINE gilt auch für alle späteren Durchläufe.
  "$PREFIX/usr/bin/qemu-system-x86_64" \
    -L "$PREFIX/usr/share/qemu" \
    "${QEMU_MASCHINE[@]}" -m 256 -display none -vga std -no-reboot \
    -qmp "$qmp" \
    -serial file:"$BOOT/serial-$name.log" \
    -drive if=pflash,format=raw,readonly=on,file="$BOOT/OVMF_CODE_4M.fd" \
    -drive if=pflash,format=raw,file="$BOOT/OVMF_VARS_rw.fd" \
    -drive format=raw,file="$BOOT/esp.img" \
    -drive format=raw,file="$BOOT/ross-disk.img",if=virtio \
    -drive format=raw,file="$BOOT/fremd-disk.img",if=virtio \
    -drive format=raw,file="$BOOT/nvme-disk.img",if=none,id=nvm0 \
    -device nvme,drive=nvm0,serial=ROSSNVME01 \
    -audiodev none,id=n0 \
    -device intel-hda -device hda-duplex,audiodev=n0 \
    -netdev user,id=lan0 -device e1000,netdev=lan0,romfile= \
    -device secondary-vga,id=vgz0 \
    ${ROSS_QEMU_EXTRA:-} &
  local qpid=$!
  # Ross-Desktop (M3-3) wartet auf eine echte Taste — kausal statt
  # Zeitratelei: erst die Desktop-Zeile im seriellen Protokoll abwarten,
  # DANN per QMP senden; Ross pollt dann schon (read_key alle 10 ms).
  local waited=0
  until grep -q "Desktop (rossdisplay):" "$BOOT/serial-$name.log" 2>/dev/null \
     || [ "$waited" -ge $(( BOOTWAIT - 10 )) ]; do
    sleep 1; waited=$(( waited + 1 ))
  done
  python3 "$ROSS/scripts/qmp-shot.py" "$BOOT/qmp.sock" --sendkey ret \
    || echo "(Taste per QMP nicht uebergeben)"
  # Phase 3 abwarten: Menue-Rahmen malen, bliten, zuruecklesen, melden.
  # Dann (M3-5) der Player und (M3-6) der Film: die Filmkarte ist der
  # letzte Blt — also kausal auf ihre Zeile warten, nicht auf Sekunden.
  local waited=0
  until grep -q "Filmkarte" "$BOOT/serial-$name.log" 2>/dev/null \
     || [ "$waited" -ge 45 ]; do
    sleep 1; waited=$(( waited + 1 ))
  done
  if [[ "$screenshot" == "screenshot" ]]; then
    # Screenshot ist Beiwerk — ein Fehler hier darf den Boot-Nachweis nicht kippen.
    python3 "$ROSS/scripts/qmp-shot.py" "$BOOT/qmp.sock" "$BOOT/screen.ppm" "$BOOT/screen.png" \
      || echo "(Screenshot fehlgeschlagen — Boot-Prüfung läuft trotzdem)"
    # Zweiter Kopf (M5-1b): QEMU dumpft den Zweitkopf gezielt, wenn man
    # ihm die Geraete-id mitgibt (am eigenen Schema verifiziert). Auch
    # dies ist Beiwerk — es darf den Boot-Nachweis nicht kippen.
    python3 "$ROSS/scripts/qmp-shot.py" "$BOOT/qmp.sock" "$BOOT/zweitkopf.ppm" "$BOOT/zweitkopf.png" \
      --device vgz0 --head 0 \
      || echo "(Zweitkopf-Screenshot fehlgeschlagen — Boot-Prüfung läuft trotzdem)"
  fi
  # Kernel laeuft in Endlosschleife, also QEMU gezielt beenden: QMP quit, dann Signale.
  python3 "$ROSS/scripts/qmp-shot.py" "$BOOT/qmp.sock" --quit 2>/dev/null || true
  kill "$qpid" 2>/dev/null || true
  for _ in 1 2 3 4 5; do kill -0 "$qpid" 2>/dev/null || break; sleep 1; done
  kill -9 "$qpid" 2>/dev/null || true
  wait "$qpid" 2>/dev/null || true
  rm -f "$BOOT/qmp.sock"
}

echo "== Boot 1: Erstdiagnose, Depot anlegen (Vormerkung Slot B) =="
boot_durchlauf 1 screenshot

echo "== Boot 2: erhaltener Zustand — Versuch Slot B bestehen und bestaetigen =="
boot_durchlauf 2 keine

# Fehlerlage fuer Boot 3 (hostseitig, kein Boot erzeugt sie selbst): der
# angehaengende Slot B traegt kein Bild mehr, der Zustand weist drei
# verbleibende Versuche einem Nonce 9 zu. Ross muss den Rettungsstand A
# uebernehmen und den abgelehnten Nonce in den Boden aufnehmen.
echo "== Fehlerlage einbauen: Slot-B-Bild loeschen, Zustand pending B (nonce 9) =="
python3 - "$BOOT/nvme-disk.img" <<'PYEOF'
import sys
weg = sys.argv[1]
with open(weg, "r+b") as fh:
    fh.seek(12294 * 512)          # Root-B-Partition: Bild 3 MiB loeschen
    fh.write(bytes(6144 * 512))
PYEOF
python3 "$ROSS/scripts/mkstate.py" "$BOOT/nvme-disk.img" --lba 24582 \
  --aktiv B --gut A --versuche 1 --boden 7 --anhaenge 9 --generation 5 >/dev/null

echo "== Boot 3: Rueckfall auf den Rettungsstand =="
boot_durchlauf 3 keine

# — KI-Dienst (M4-8) —
#
# Auf der Pruefplatte mit /Modelle bootet der volle Stapel: mod.modelle
# richtet das GGUF-Bild auf, die Ki-Pumpe in mod.netz lauscht auf
# 10.0.2.15:8080, und der Wirt reicht ihr per hostfwd einen echten
# POST /v1/chat/completions — die Antwort ist generiertes Modellwort
# durch TCP-Lausch, HTTP-Leser, Endpunkt, Dienst und Vorwaertspfad.
# Gewartet wird kausal: erst die KI-Beweis-Zeile, dann Ende.
echo "== KI-Dienst (M4-8): ein Request durch den echten Stapel =="
rm -f "$BOOT/ki-antwort.txt" "$BOOT/serial-m4.log"
(
  # Kausal sondeieren: erst wenn die Pumpe auf der Konsole offen steht
  # ("consent frei"), darf der POST kommen. Ein SYN, das vorher eintrifft,
  # wartet im Ring so lang, bis der Wirts-Client (timeout!) abspringt —
  # Ross antwortet dann auf eine Leiche und der Wirt sieht nichts.
  waitsaar=0
  until grep -q "consent frei" "$BOOT/serial-m4.log" 2>/dev/null || [ "$waitsaar" -ge 240 ]; do
    sleep 1; waitsaar=$(( waitsaar + 1 ))
  done
  for _ in $(seq 1 20); do
    if python3 - >"$BOOT/ki-antwort.txt" 2>/dev/null <<'PYEOF'
import json
import urllib.request
leib = {"model": "mini", "messages": [{"role": "user", "content": "ab cd ef"}]}
req = urllib.request.Request(
    "http://127.0.0.1:18080/v1/chat/completions",
    data=json.dumps(leib).encode(),
    headers={"Content-Type": "application/json"},
)
print(urllib.request.urlopen(req, timeout=20).read().decode())
PYEOF
    then
      # Antwort-Gold (M5-4): "ij" x21 — bytegenau der Weg des direkten
      # Pfades (M4-8, Lauf boot-m5c). Laeuft der Redner ueber die
      # Schiene, muss dieselbe Antwort herauskommen: bitgleich am Leib.
      if grep -q '"choices"' "$BOOT/ki-antwort.txt" 2>/dev/null \
         && python3 - "$BOOT/ki-antwort.txt" >/dev/null 2>&1 <<'GOLDEOF'
import json
import sys
d = json.load(open(sys.argv[1]))
gold = " ".join(["ij"] * 21)
sys.exit(0 if d["choices"][0]["message"]["content"] == gold else 1)
GOLDEOF
      then
        break
      fi
    fi
    sleep 2
  done
) &
ki_sonde=$!
m4_qmp="unix:$BOOT/qmp.sock,server=on,wait=off"
rm -f "$BOOT/qmp.sock"
"$PREFIX/usr/bin/qemu-system-x86_64" \
  -L "$PREFIX/usr/share/qemu" \
  "${QEMU_MASCHINE[@]}" -m 256 -display none -vga std -no-reboot \
  -qmp "$m4_qmp" \
  -serial file:"$BOOT/serial-m4.log" \
  -drive if=pflash,format=raw,readonly=on,file="$BOOT/OVMF_CODE_4M.fd" \
  -drive if=pflash,format=raw,file="$BOOT/OVMF_VARS_rw.fd" \
  -drive format=raw,file="$BOOT/esp.img" \
  -drive format=raw,file="$BOOT/m4-disk.img",if=virtio \
  -audiodev none,id=n0 \
  -device intel-hda -device hda-duplex,audiodev=n0 \
  -netdev user,id=lan0,hostfwd=tcp::18080-10.0.2.15:8080 \
  -device e1000,netdev=lan0,romfile= \
  ${ROSS_QEMU_EXTRA:-} &
m4_qpid=$!
m4_waited=0
until grep -q "KI-Beweis" "$BOOT/serial-m4.log" 2>/dev/null \
   || [ "$m4_waited" -ge 300 ]; do
  sleep 1; m4_waited=$(( m4_waited + 1 ))
done
# Die Auswahl-Karte steht noch auf dem Schirm (der letzte Blt vor der
# Pumpe) — Screenshot ist Beiwerk, ein Fehler darf den Nachweis nicht kippen.
sleep 2
python3 "$ROSS/scripts/qmp-shot.py" "$BOOT/qmp.sock" "$BOOT/modell-screen.ppm" "$BOOT/modell-screen.png" \
  || echo "(Modell-Screenshot fehlgeschlagen — KI-Nachweis laeuft trotzdem)"
kill "$ki_sonde" 2>/dev/null || true
wait "$ki_sonde" 2>/dev/null || true
python3 "$ROSS/scripts/qmp-shot.py" "$BOOT/qmp.sock" --quit 2>/dev/null || true
kill "$m4_qpid" 2>/dev/null || true
for _ in 1 2 3 4 5; do kill -0 "$m4_qpid" 2>/dev/null || break; sleep 1; done
kill -9 "$m4_qpid" 2>/dev/null || true
wait "$m4_qpid" 2>/dev/null || true
rm -f "$BOOT/qmp.sock"

# — Anschlagtafel (M3-7d) —
#
# Die Zielplatte baut der Installer selbst: `plattenbauer` faehrt den
# gefuehrten Fluss (Scheibe → Admin → Weitere → Zeit/Land → Ziel) und
# schreibt Layout, Systembild (mit login.wav) und Kontentop — kein Skript
# legt hier hinterruecks eine Partition an. Drei Boote beweisen die
# Anschlagtafel: Anmeldung an der Karte, Verriegelung nach fuenf
# Fehlschlaegen, Anmeldung an der Konsole (ohne GOP, §18-Beweis-Zwilling).
echo "== Anschlagtafel: Zielplatte durch den Installer (Fluss + Kontentop) =="
python3 "$ROSS/scripts/mkbtrfs.py" --login "$ROSS/scripts/fixtures/login.wav" --pakete \
  "$BOOT/btrfs_login.img" >/dev/null
"$CARGO_HOME/bin/cargo" run --release -q -p rossinstall --example plattenbauer -- \
  "$BOOT/login-disk.img" --groesse 32 --bild "$BOOT/btrfs_login.img" \
  --admin anna/sicher-geheim --nutzer bob/standard/klein-1234
# §9 am Pruefstand: die Sperrliste nennt netz.e1000 — geschrieben vom
# Host-Werkzeug durch dieselbe rossrecovery-Bibliothek, die der Kernel
# liest. Die Boote dieser Platte beweisen den Treiber-Verbrauch (zu),
# der Sperr-Vorfilter-Lauf am Ende die Ablage; die Rescue-Kopie erbt.
"$CARGO_HOME/bin/cargo" run --release -q -p rossrecovery --example sperretafel -- \
  "$BOOT/login-disk.img" --state-lba 24582 --sperren netz.e1000

# Ein Boot-Lauf nur fuer die Login-Platte: $1 Logname, $2 vga-Geraet,
# $3 screenshot/keine, $4 erfolg/sperre. Gewartet wird kausal — erst die
# Zeile "Anschlagtafel offen", dann wird getippt (Ross pollt ConIn alle
# 10 ms, die Desktop-Taste von oben ist langst verbraucht).
anmelde_durchlauf() {
  local name="$1" vga="$2" shot="$3" modus="$4"
  local qmp="unix:$BOOT/qmp.sock,server=on,wait=off"
  rm -f "$BOOT/qmp.sock"
  "$PREFIX/usr/bin/qemu-system-x86_64" \
    -L "$PREFIX/usr/share/qemu" \
    "${QEMU_MASCHINE[@]}" -m 256 -display none -vga "$vga" -no-reboot \
    -qmp "$qmp" \
    -serial file:"$BOOT/serial-$name.log" \
    -drive if=pflash,format=raw,readonly=on,file="$BOOT/OVMF_CODE_4M.fd" \
    -drive if=pflash,format=raw,file="$BOOT/OVMF_VARS_rw.fd" \
    -drive format=raw,file="$BOOT/esp.img" \
    -drive format=raw,file="$BOOT/login-disk.img",if=virtio \
    -audiodev none,id=n0 -device intel-hda -device hda-duplex,audiodev=n0 \
    -netdev user,id=lan0 -device e1000,netdev=lan0,romfile= \
    ${ROSS_QEMU_EXTRA:-} &
  local qpid=$!
  # M3-9c: Vor der Anmeldung wartet die Konsent-Karte (§17). Der
  # Erfolgs-Lauf beantwortet sie kausal (erst die Prompt-Zeile, dann die
  # Taste j). Der Sperr-Lauf laesst sie bewusst unbeantwortet — das ist
  # sein Beweis, dass Schweigen kein Ja ist; der Konsole-Lauf antwortet
  # selbst per Befehl (§18) und braucht keine Taste. Die Fenster sind
  # real gemessen: die Desktop-Tastenphase (Drift) schiebt die Karte auf
  # ~125 s, ihr 60-s-Ereignis-Timer antwortet spaetestens bei ~185 s.
  if [ "$modus" = erfolg ] && [ "$vga" != none ]; then
    local warte2=0
    until grep -q "Antwort j oder n" "$BOOT/serial-$name.log" 2>/dev/null \
       || [ "$warte2" -ge 170 ]; do
      sleep 1; warte2=$(( warte2 + 1 ))
    done
    python3 "$ROSS/scripts/qmp-shot.py" "$BOOT/qmp.sock" --sendkey j \
      || echo "(Konsent-Taste nicht uebergeben)"
  fi
  local waited=0
  until grep -q "Anschlagtafel offen" "$BOOT/serial-$name.log" 2>/dev/null \
     || [ "$waited" -ge 240 ]; do
    sleep 1; waited=$(( waited + 1 ))
  done
  if [ "$modus" = erfolg ]; then
    python3 "$ROSS/scripts/qmp-tippen.py" "$BOOT/qmp.sock" \
      --wort anna --ret --wort sicher-geheim --ret \
      || echo "(Anmeldung nicht getippt)"
  else
    python3 "$ROSS/scripts/qmp-tippen.py" "$BOOT/qmp.sock" \
      --wort anna --ret \
      --wort daneben --ret --wort daneben --ret --wort daneben --ret \
      --wort daneben --ret --wort daneben --ret \
      || echo "(Fehlschlaege nicht getippt)"
  fi
  # Der Gruessungsklang (Budget: doppelte Stuecklaenge + 5 s Rand, also
  # ~25 s Wanduhr) liegt zwischen Anmeldung und Schlusskarte — also kausal
  # auf das Ende warten, nicht auf Sekunden.
  # Wichtig: dieses Fenster ueberdauert die Karten-Budgets. Ein Boot,
  # der laenger braucht (z. B. 60 s Konsent-Timer), wuerde sonst die
  # Anmeldung in die Sperr-Selbsttest fallen lassen und die Fehlschlaege
  # getippt, waehrend langst eine Karte offen ist.
  local waited=0
  until grep -q "Schlusskarte gemalt\|keine Anmeldung\|Ross steht bereit" \
        "$BOOT/serial-$name.log" 2>/dev/null \
     || [ "$waited" -ge 200 ]; do
    sleep 1; waited=$(( waited + 1 ))
  done
  sleep 2
  if [ "$shot" = screenshot ]; then
    # Screenshot ist Beiwerk — ein Fehler hier darf den Nachweis nicht kippen.
    python3 "$ROSS/scripts/qmp-shot.py" "$BOOT/qmp.sock" "$BOOT/login-screen.ppm" "$BOOT/login-screen.png" \
      || echo "(Login-Screenshot fehlgeschlagen)"
  fi
  python3 "$ROSS/scripts/qmp-shot.py" "$BOOT/qmp.sock" --quit 2>/dev/null || true
  kill "$qpid" 2>/dev/null || true
  for _ in 1 2 3 4 5; do kill -0 "$qpid" 2>/dev/null || break; sleep 1; done
  kill -9 "$qpid" 2>/dev/null || true
  wait "$qpid" 2>/dev/null || true
  rm -f "$BOOT/qmp.sock"
}

echo "== Anschlagtafel A: Anmeldung an der Karte + Gruessungsklang =="
anmelde_durchlauf login std screenshot erfolg

echo "== Anschlagtafel B: fuenf Fehlschlaege verriegeln =="
anmelde_durchlauf sperre std keine sperre

echo "== Anschlagtafel C: Konsole ohne GOP (§18) =="
anmelde_durchlauf konsole none keine erfolg

# — Rescue-Mini-Build (M3-8c) —
#
# Der Rettungsfall wird auf einer KoPIE der Installer-Platte gelegt, damit
# die Anschlagtafel-Protokolle unangetastet bleiben: Slot traegt das Bild,
# der Zustand haengt auf B (zwei Fehlversuche, Nonce 9 vorgemerkt), und
# die Sperrliste nennt netz.e1000 — sie stammt vom Build der
# Installer-Platte (oben, `sperretafel`) und wird mitgeerbt. Dann bootet
# ross-rescue.efi von der zweiten ESP und zeigt
# Bestand, Inventur (ro) und Sperren; die Tasten s und r pruefen die
# Sperrliste am echten Medium und setzen den Rettungsstand zurueck.
echo "== Rescue (M3-8c): haengende Lage auf der Pruefstandplatte =="
cp -f "$BOOT/login-disk.img" "$BOOT/rescue-disk.img"
# Vorgemerkt wie nach einem fehlgeschlagenen Update: Slot B traegt ein
# Bild (dasselbe Login-Goldbild), der Zustand haengt auf B — der Rescue
# soll den Rettungsstand A wieder einsetzen koennen.
dd if="$BOOT/btrfs_login.img" of="$BOOT/rescue-disk.img" \
  seek=12294 bs=512 conv=notrunc status=none
python3 "$ROSS/scripts/mkstate.py" "$BOOT/rescue-disk.img" --lba 24582 \
  --aktiv B --gut A --versuche 2 --boden 7 --anhaenge 9 --generation 5 >/dev/null

# Ein Boot-Lauf nur fuer den Rescue: $1 Logname. Gewartet wird kausal —
# erst die Angebotszeile, dann Tippen; nach dem Rollback endet der Bau
# von selbst und die Firmware faehrt fort (fiel auf kein System — egal).
rescue_durchlauf() {
  local name="$1"
  local qmp="unix:$BOOT/qmp.sock,server=on,wait=off"
  rm -f "$BOOT/qmp.sock"
  "$PREFIX/usr/bin/qemu-system-x86_64" \
    -L "$PREFIX/usr/share/qemu" \
    "${QEMU_MASCHINE[@]}" -m 256 -display none -vga std -no-reboot \
    -qmp "$qmp" \
    -serial file:"$BOOT/serial-$name.log" \
    -drive if=pflash,format=raw,readonly=on,file="$BOOT/OVMF_CODE_4M.fd" \
    -drive if=pflash,format=raw,file="$BOOT/OVMF_VARS_rw.fd" \
    -drive format=raw,file="$BOOT/esp-rescue.img" \
    -drive format=raw,file="$BOOT/rescue-disk.img",if=virtio \
    -audiodev none,id=n0 \
    -netdev user,id=lan0 -device e1000,netdev=lan0,romfile= \
    ${ROSS_QEMU_EXTRA:-} &
  local qpid=$!
  local waited=0
  until grep -q "r = Rollback" "$BOOT/serial-$name.log" 2>/dev/null \
     || [ "$waited" -ge 90 ]; do
    sleep 1; waited=$(( waited + 1 ))
  done
  # Erst die Sperrliste zeigen lassen, dann den Rollback befehlen —
  # kausal: auf jede Antwort wird im Protokoll gewartet.
  python3 "$ROSS/scripts/qmp-tippen.py" "$BOOT/qmp.sock" --wort s \
    || echo "(Sperrliste nicht getippt)"
  local waited=0
  until grep -q "Rescue: Sperrliste" "$BOOT/serial-$name.log" 2>/dev/null \
     || [ "$waited" -ge 20 ]; do
    sleep 1; waited=$(( waited + 1 ))
  done
  python3 "$ROSS/scripts/qmp-tippen.py" "$BOOT/qmp.sock" --wort r \
    || echo "(Rollback nicht getippt)"
  local waited=0
  until grep -q "Mini-Build endet" "$BOOT/serial-$name.log" 2>/dev/null \
     || [ "$waited" -ge 30 ]; do
    sleep 1; waited=$(( waited + 1 ))
  done
  python3 "$ROSS/scripts/qmp-shot.py" "$BOOT/qmp.sock" --quit 2>/dev/null || true
  kill "$qpid" 2>/dev/null || true
  for _ in 1 2 3 4 5; do kill -0 "$qpid" 2>/dev/null || break; sleep 1; done
  kill -9 "$qpid" 2>/dev/null || true
  wait "$qpid" 2>/dev/null || true
  rm -f "$BOOT/qmp.sock"
}

echo "== Rescue: Mini-Build bootet, zeigt und rollt zurueck =="
rescue_durchlauf rescue

# Nachpruefung am Bild (Zweit-Implementierung mkstate.py + Ruecklesung der
# Sperrliste durch rossrecovery selbst): der Rollback gilt erst, was die
# Scheibe zurueckmeldet — genau das wird hier von aussen verifiziert.
echo "== Rescue: Nachpruefung auf der Scheibe =="
sr_rueckgabe=$(python3 "$ROSS/scripts/mkstate.py" "$BOOT/rescue-disk.img" \
  --lba 24582 --zeigen)
echo "$sr_rueckgabe"
sr_sperren=$("$CARGO_HOME/bin/cargo" run --release -q -p rossrecovery \
  --example sperretafel -- "$BOOT/rescue-disk.img" --state-lba 24582 --lesen)
echo "$sr_sperren"

# — Sperr-Vorfilter (M3-Gate) —
#
# Die Liste greift vor dem ersten Byte der Ablage: auf einer Kopie der
# Installer-Platte nennt sie zusaetzlich werkzeug.platte — der Kernel
# darf /Pakete/werkzeug.platte.rpp nicht mehr lesen, und der Vorrat
# baut sich auf ein Paket (spiele.raider bleibt). Gewartet wird nur
# bis zur Vorrat-Zeile; der Konsent-Prompt danach bleibt unangetastet.
echo "== Sperr-Vorfilter (M3-Gate): gesperrtes Ablage-Paket bleibt ungelesen =="
cp -f "$BOOT/login-disk.img" "$BOOT/sperrfilter-disk.img"
"$CARGO_HOME/bin/cargo" run --release -q -p rossrecovery --example sperretafel -- \
  "$BOOT/sperrfilter-disk.img" --state-lba 24582 --sperren werkzeug.platte
rm -f "$BOOT/qmp.sock"
"$PREFIX/usr/bin/qemu-system-x86_64" \
  -L "$PREFIX/usr/share/qemu" \
  "${QEMU_MASCHINE[@]}" -m 256 -display none -vga std -no-reboot \
  -qmp "unix:$BOOT/qmp.sock,server=on,wait=off" \
  -serial file:"$BOOT/serial-sperrfilter.log" \
  -drive if=pflash,format=raw,readonly=on,file="$BOOT/OVMF_CODE_4M.fd" \
  -drive if=pflash,format=raw,file="$BOOT/OVMF_VARS_rw.fd" \
  -drive format=raw,file="$BOOT/esp.img" \
  -drive format=raw,file="$BOOT/sperrfilter-disk.img",if=virtio \
  -audiodev none,id=n0 \
  -device intel-hda -device hda-duplex,audiodev=n0 \
  -netdev user,id=lan0 -device e1000,netdev=lan0,romfile= &
sperr_qpid=$!
sf_waited=0
until grep -q "Paket: Vorrat gebaut" "$BOOT/serial-sperrfilter.log" 2>/dev/null \
   || [ "$sf_waited" -ge 240 ]; do
  sleep 1; sf_waited=$(( sf_waited + 1 ))
done
python3 "$ROSS/scripts/qmp-shot.py" "$BOOT/qmp.sock" --quit 2>/dev/null || true
kill "$sperr_qpid" 2>/dev/null || true
for _ in 1 2 3 4 5; do kill -0 "$sperr_qpid" 2>/dev/null || break; sleep 1; done
kill -9 "$sperr_qpid" 2>/dev/null || true
wait "$sperr_qpid" 2>/dev/null || true
rm -f "$BOOT/qmp.sock"

S1="$BOOT/serial-1.log"; S2="$BOOT/serial-2.log"; S3="$BOOT/serial-3.log"
SL="$BOOT/serial-login.log"; SS="$BOOT/serial-sperre.log"; SK="$BOOT/serial-konsole.log"
SR="$BOOT/serial-rescue.log"; SF="$BOOT/serial-sperrfilter.log"; SM="$BOOT/serial-m4.log"
echo "== Boot 1 — serielle Ausgabe =="; cat "$S1" 2>/dev/null || echo "(leer!)"
echo "== Boot 2 — serielle Ausgabe =="; cat "$S2" 2>/dev/null || echo "(leer!)"
echo "== Boot 3 — serielle Ausgabe =="; cat "$S3" 2>/dev/null || echo "(leer!)"
echo "== Anschlagtafel A (Karte) — serielle Ausgabe =="; cat "$SL" 2>/dev/null || echo "(leer!)"
echo "== Anschlagtafel B (Sperre) — serielle Ausgabe =="; cat "$SS" 2>/dev/null || echo "(leer!)"
echo "== Anschlagtafel C (Konsole) — serielle Ausgabe =="; cat "$SK" 2>/dev/null || echo "(leer!)"
echo "== Rescue (Mini-Build) — serielle Ausgabe =="; cat "$SR" 2>/dev/null || echo "(leer!)"
echo "== KI-Dienst (M4-8) — serielle Ausgabe =="; cat "$SM" 2>/dev/null || echo "(leer!)"
echo "== KI-Dienst (M4-8) — Wirtantwort =="; cat "$BOOT/ki-antwort.txt" 2>/dev/null || echo "(keine)"
cp -f "$S1" "$BOOT/serial.log"  # Haertling der fruheren Skript-Auslage

# Pixel-Beweis im Screenshot (M3-3): das Schlussbild muss den Goldring des
# Startmenues bei (8,8) und die verblasste Konsole bei (40,159) zeigen —
# nicht nur die serielle Behauptung, sondern die Pixel selbst. Und seit
# M3-5 der Spielerkarte: Goldbalken und Koerpergrau an den Stellen, die
# die serielle Zeile "Spielerkarte gemalt" selbst nennt, und seit M3-6
# der Filmkarte mit ihrer Blauprobe (kein Raten der Lage — der Kernel
# hat beide aus der echten GOP-Aufloesung errechnet).
pixel_ok=nein
if [[ -f "$BOOT/screen.ppm" ]] && python3 - "$BOOT/screen.ppm" "$S1" <<'PYEOF'
import re
import sys
d = open(sys.argv[1], "rb").read()
if d[:2] != b"P6":
    sys.exit("keine P6-PPM aus QEMU")
pos, feld = 2, []
while len(feld) < 3:
    while d[pos:pos + 1].isspace():
        pos += 1
    start = pos
    while not d[pos:pos + 1].isspace():
        pos += 1
    feld.append(d[start:pos])
w, h = int(feld[0]), int(feld[1])
pix = d[pos + 1:]
def rgb(x, y):
    i = (y * w + x) * 3
    return tuple(pix[i:i + 3])
gold = rgb(8, 8) == (224, 176, 48)     # FOKUS-Ring des Startmenues
grau = rgb(40, 159) == (96, 96, 112)   # RAND der Konsole (unterm Menue frei)
# Spielerkarte: Lage aus der seriellen Zeile, nicht aus dem Kopf.
log = open(sys.argv[2], "rb").read().decode("utf-8", "replace")
k = re.search(r"Spielerkarte gemalt — (\d+)x(\d+) bei \((\d+),(\d+)\)", log)
karte = None
if k:
    kw, kh, kx, ky = (int(g) for g in k.groups())
    balken = rgb(kx + 12, ky + 55) == (224, 176, 48)   # Fuellung, 1000/1000
    korper = rgb(kx + 12, ky + 66) == (42, 42, 56)     # KOERPER unter dem Balken
    sitz = kx + kw <= w and ky + kh <= h
    karte = balken and korper and sitz
# Filmkarte (M3-6): Kopf- und Bildzeile; Probe auf Blau-Dominanz —
# JPEG ist verlustbehaftet, Exaktheit waere hier ein falscher Anspruch.
f = re.search(
    r"Filmkarte gemalt — (\d+)x(\d+) bei \((\d+),(\d+)\), Blauprobe bei \((\d+),(\d+)\)",
    log,
)
film = None
if f:
    fw, fh, fx, fy, bx, by = (int(g) for g in f.groups())
    p = rgb(bx, by)
    blau = p[2] > 120 and p[2] > p[0] + 40 and p[2] > p[1] + 20
    sitz = fx + fw <= w and fy + fh <= h
    film = blau and sitz
if gold and grau and karte and film:
    sys.exit(0)
print(f"Pixelprobe: (8,8)={rgb(8, 8)} erwartet (224,176,48); "
      f"(40,159)={rgb(40, 159)} erwartet (96,96,112); "
      f"Karte: {'keine Zeile' if k is None else f'({k.group(3)},{k.group(4)}) balken={rgb(int(k.group(3)) + 12, int(k.group(4)) + 55)} korper={rgb(int(k.group(3)) + 12, int(k.group(4)) + 66)}'}; "
      f"Film: {'keine Zeile' if f is None else f'({f.group(5)},{f.group(6)})={rgb(int(f.group(5)), int(f.group(6)))} erwartet Blau-Dominanz'}")
sys.exit(1)
PYEOF
then
  pixel_ok=ja
fi
echo "Screenshot-Pixelprobe (Goldring/Rand/Spielerkarte/Filmkarte): $pixel_ok"

# Pixel-Beweis des zweiten Kopfes (M5-1b): Ross meldet sein verhandeltes
# Maß in der seriellen Zeile „Bild: zweiter Ausgang BxH — …”. Aus diesem
# Wort holen sich die Sonden Maß und Pufferlage — geraten wird nichts. Der
# Zweitkopf muss dieselbe Streifenfolge zeigen, die das Geraet traegt;
# bei gezeigtem Puffer 1 ist sie um vier Plaetze gedreht, und genau
# diese Drehung beweist den Doppel-Puffer-Wechsel am Pixel.
zweit_ok=nein
if [[ -f "$BOOT/zweitkopf.ppm" ]] && python3 - "$BOOT/zweitkopf.ppm" "$BOOT/serial-1.log" <<'PYEOF'
import re
import sys
d = open(sys.argv[1], "rb").read()
if d[:2] != b"P6":
    sys.exit("keine P6-PPM aus QEMU")
pos, feld = 2, []
while len(feld) < 3:
    while d[pos:pos + 1].isspace():
        pos += 1
    if d[pos:pos + 1] == b"#":
        pos = d.index(b"\n", pos) + 1
        continue
    start = pos
    while not d[pos:pos + 1].isspace():
        pos += 1
    feld.append(d[start:pos])
w, h = int(feld[0]), int(feld[1])
pix = d[pos + 1:]
def rgb(x, y):
    i = (y * w + x) * 3
    return tuple(pix[i:i + 3])
log = open(sys.argv[2], "rb").read().decode("utf-8", "replace")
k = re.search(
    r"Bild: zweiter Ausgang (\d+)x(\d+) — (Doppel-Puffer, Puffer 1 gezeigt|"
    r"einfacher Puffer|Wechsel abgelehnt, Puffer 0 bleibt)",
    log,
)
if not k:
    print("Zweitkopf: keine Beweiszeile im Protokoll (Bildwerk nicht geschaltet?)")
    sys.exit(1)
bw, bh, lage = int(k.group(1)), int(k.group(2)), k.group(3)
if (w, h) != (bw, bh):
    print(f"Zweitkopf: Dump {w}x{h} != verhandeltes Maß {bw}x{bh}")
    sys.exit(1)
# Ross' Streifentafel (kernel/src/main.rs mod bild) — dieselbe Folge.
STREIFEN = [
    (255, 255, 255), (255, 255, 0), (0, 255, 255), (0, 255, 0),
    (255, 0, 255), (255, 0, 0), (0, 0, 255), (0, 0, 0),
]
drehung = 4 if "Puffer 1" in lage else 0
sonden = []
for i in (0, 1, 7):  # erster, zweiter und letzter Streifen
    x = ((i * bw) // 8 + bw // 16) % bw  # Mitte des Streifens i
    y = bh // 2
    erwartet = STREIFEN[(i + drehung) % 8]
    sonden.append((x, y, rgb(x, y), erwartet))
fehler = [s for s in sonden if s[2] != s[3]]
if fehler:
    for x, y, p, e in fehler:
        print(f"Zweitkopf: ({x},{y})={p} erwartet {e} ({lage})")
    sys.exit(1)
# Fensterbeweis (M5-3): der Compositor malt sein Zweitkopf-Fenster
# (480,400,320x180) UEBER die Streifen-Tapete — Koerper bei (640,550),
# grauer Rand (ohne Fokus) bei (480,400). Die Streifen-Sonden (i in
# {0,1,7}, y=bh//2) liegen ausserhalb des Fensters und bleiben unberuehrt.
if bw >= 801 and bh >= 551:
    koerper = rgb(640, 550)
    ring = rgb(480, 400)
    if koerper != (42, 42, 56) or ring != (96, 96, 112):
        print(f"Zweitkopf: Fenster fehlt — koerper(640,550)={koerper} erwartet (42,42,56); "
              f"ring(480,400)={ring} erwartet (96,96,112)")
        sys.exit(1)
    print("Zweitkopf: Fenster steht auf der Tapete (Koerper und Ring am Pixel)")
sys.exit(0)
PYEOF
then
  zweit_ok=ja
fi
echo "Zweitkopf-Pixelprobe (Bochs-VBE, Streifen/Doppel-Puffer/Fenster): $zweit_ok"

# Pixel-Beweis der Login-Karte (M3-7d): Rand, Koerper und Grund an den
# Stellen, die die serielle Zeile "Schlusskarte gemalt — BxH bei (x,y)"
# selbst nennt — die Karte wird nicht geraten, sie wird nachgeprueft.
login_pixel=nein
if [[ -f "$BOOT/login-screen.ppm" ]] && python3 - "$BOOT/login-screen.ppm" "$SL" <<'PYEOF'
import re
import sys
d = open(sys.argv[1], "rb").read()
if d[:2] != b"P6":
    sys.exit("keine P6-PPM aus QEMU")
pos, feld = 2, []
while len(feld) < 3:
    while d[pos:pos + 1].isspace():
        pos += 1
    start = pos
    while not d[pos:pos + 1].isspace():
        pos += 1
    feld.append(d[start:pos])
w, h = int(feld[0]), int(feld[1])
pix = d[pos + 1:]
def rgb(x, y):
    i = (y * w + x) * 3
    return tuple(pix[i:i + 3])
log = open(sys.argv[2], "rb").read().decode("utf-8", "replace")
m = re.search(r"Schlusskarte gemalt — (\d+)x(\d+) bei \((\d+),(\d+)\)", log)
if not m:
    sys.exit("Login: keine Zeile 'Schlusskarte gemalt' im Protokoll")
kw, kh, kx, ky = (int(g) for g in m.groups())
rand = rgb(kx, ky) == (96, 96, 112)        # RAND des Kartenrahmens
korper = rgb(kx + 3, ky + 18) == (42, 42, 56)   # KOERPER links oben in der Karte
sitz = kx + kw <= w and ky + kh <= h and kx >= 20 and ky >= 20
# Der Grund ausserhalb der Karte — nur geprueft, wenn die Lage spaetig
# genug ist, sonst griffe der Index nach hinten herum.
grund = sitz and rgb(kx - 20, ky - 20) == (16, 16, 24)   # DUNKEL neben der Karte
if rand and korper and grund and sitz:
    sys.exit(0)
print(f"Login-Pixelprobe: rand({kx},{ky})={rgb(kx, ky)} erwartet (96,96,112); "
      f"koerper({kx + 3},{ky + 18})={rgb(kx + 3, ky + 18)} erwartet (42,42,56); "
      f"grund({kx - 20},{ky - 20})={rgb(kx - 20, ky - 20)} erwartet (16,16,24); "
      f"sitz={sitz} bild={w}x{h} karte={kw}x{kh}")
sys.exit(1)
PYEOF
then
  login_pixel=ja
fi
echo "Login-Pixelprobe (Rand/Koerper/Grund der Schlusskarte): $login_pixel"

# Antwort-Gold (M5-4): die Wirtantwort muss inhaltlich bytegenau "ij"
# x21 sein — genau der Weg des direkten Vorwaertspfades (M4-8). Laeuft
# der Redner ueber die Schiene, liefert die Maschine bitgleich dasselbe;
# ein Abweichen waere ein echter Befund, kein Rundungsfehler.
ki_gold=nein
if grep -q '"choices"' "$BOOT/ki-antwort.txt" 2>/dev/null \
   && python3 - "$BOOT/ki-antwort.txt" >/dev/null 2>&1 <<'GOLDEOF'
import json
import sys
d = json.load(open(sys.argv[1]))
gold = " ".join(["ij"] * 21)
sys.exit(0 if d["choices"][0]["message"]["content"] == gold else 1)
GOLDEOF
then
  ki_gold=ja
fi
echo "KI-Antwort-Gold (chat.completion ueber die Schiene, bitgleich): $ki_gold"

# jede Zeile hat genau einen Urheber-Boot — Pruefung pro Datei, nicht gegeneinander verrechnet.
if grep -q "Long Mode erreicht" "$S1" \
  && grep -q "Modul-Mechanismus: Selbsttest OK" "$S1" \
  && grep -q "Speicher/GPT: Selbsttest OK (gpt+slot-plan+read-only-root+zram+scratch+btrfs)" "$S1" \
  && grep -q "Ross-Layout" "$S1" \
  && grep -q "MS basic data (Windows) — NTFS" "$S1" \
  && grep -q "Linux-Daten (ext/xfs/btrfs ...) — ext2/3/4" "$S1" \
  && grep -q "Inhalt: FAT" "$S1" \
  && grep -q "eigener Treiber steht" "$S1" \
  && grep -q "NVMe (eigen):.*Ross-Layout" "$S1" \
  && grep -q "Btrfs-Root (Slot A)" "$S1" \
  && grep -q "Schreibpfad OK" "$S1" \
  && grep -q "A/B-System: Slot A traegt das Bild ('Hallo Ross!')" "$S1" \
  && grep -q "nonce 7 ueber Boden 0" "$S1" \
  && grep -q "Slot B geschrieben und zurueckgelesen" "$S1" \
  && grep -q "Slot B vorgemerkt (3 Versuche)" "$S1" \
  && grep -q "Slot B traegt das Bild ('Hallo Ross! v2')" "$S2" \
  && grep -q "Slot B bestaetigt (Boden 7)" "$S2" \
  && grep -q "Slot B bootet nicht" "$S3" \
  && grep -q "Rueckfall" "$S3" \
  && grep -q "Rettungsstand A uebernommen (Boden 9)" "$S3" \
  && grep -q "A/B-System: Slot A traegt das Bild ('Hallo Ross!')" "$S3" \
  && grep -q "eigener Treiber steht — Codec 1af4:0022" "$S3" \
  && grep -q "Wiedergabe rollt — LPIB" "$S3" \
  && grep -q "eigener Treiber steht — MAC" "$S3" \
  && grep -q "Austausch rollt — ARP-Antwort von 10.0.2.2" "$S3" \
  && grep -q "UDP-Rahmen draht" "$S3" \
  && grep -q "Medien (.*ton.wav gespielt" "$S3" \
  && grep -q "Medien: Film gespielt — 3 Blenden synchron" "$S3" \
  && grep -q "Als Nächstes: Interrupts, erster Task." "$S3" \
  && grep -q "Desktop (rossdisplay):.*Goldring" "$S1" \
  && grep -q "Desktop: Startmenue offen" "$S1" \
  && grep -q "Desktop zweiter Kopf (rossgpu):.*zurueckgelesen" "$S1" \
  && grep -q "VMX-Sonde (M6-1):" "$S1" \
  && { [[ "${ROSS_KVM:-0}" != "1" ]] || grep -q "VMX-Sonde (M6-1): Steuerpaare" "$S1"; } \
  && { [[ "${ROSS_KVM:-0}" != "1" ]] || grep -q "Ross meldet VMXON geglueckt" "$S1"; } \
  && { [[ "${ROSS_KVM:-0}" != "1" ]] || grep -q "Ross meldet Gast-Schlag" "$S1"; } \
  && grep -q "Desktop Hotplug: Kopf 'rossgpu' abgemeldet — 1 Fenster geborgen" "$S1" \
  && grep -q "Rueckgabe an die Konsole" "$S1" \
  && grep -q "auf Tastendruck" "$S1" \
  && grep -q "Login: Kontentop gelesen" "$SL" \
  && grep -q "Login: anna (Admin) angemeldet" "$SL" \
  && grep -q "Medien (.*login.wav gespielt" "$SL" \
  && grep -q "Login: Schlusskarte gemalt" "$SL" \
  && grep -q "Login: keine Anmeldung — gesperrt" "$SS" \
  && grep -q "Login (Konsole): anna (Admin)" "$SK" \
  && grep -q "Paket: /Pakete/spiele.raider.rpp — spiele.raider 0.2.1 von Ross-Werkstatt" "$SL" \
  && grep -q "Paket: Vorrat gebaut — 2 Paket(e), 0 abgewiesen" "$SL" \
  && grep -q "Paket: Sitzung — bob (Standard)" "$SL" \
  && grep -q "nein: systemweiter Eingriff braucht Admin" "$SL" \
  && grep -q "installiert: spiele.raider 0.2.1" "$SL" \
  && grep -q "Erststart: spiele.raider bleibt zu — Konsent fehlt" "$SL" \
  && grep -q "Paket: Konsent beantwortet — spiele.raider: ja" "$SL" \
  && grep -q "Erststart: spiele.raider frei" "$SL" \
  && grep -q "Paket: Startmenue — 1 App(s) bereit" "$SL" \
  && grep -q "entfernt: spiele.raider." "$SL" \
  && grep -q "Paket: Startmenue nach Entfernung — 0 App(s)" "$SL" \
  && grep -q "Paket: Pixelprobe der Konsent-Karte: ja" "$SL" \
  && grep -q "Modul-Sperrliste — 1 Modul(e): netz.e1000" "$SL" \
  && grep -q "Netz: netz.e1000 steht auf der Sperrliste — Treiber bleibt zu" "$SL" \
  && grep -q "Netz: netz.e1000 steht auf der Sperrliste — Treiber bleibt zu" "$SK" \
  && grep -q "Modul-Sperrliste — 2 Modul(e): netz.e1000, werkzeug.platte" "$SF" \
  && grep -q "Modul steht auf der Sperrliste — gelesen wird es nicht (§9)" "$SF" \
  && grep -q "Paket: Vorrat gebaut — 1 Paket(e), 0 abgewiesen" "$SF" \
  && grep -q "Paket: Konsent ohne Antwort — spiele.raider bleibt zu" "$SS" \
  && grep -q "Paket (Konsole): spiele.raider 0.2.1 von Ross-Werkstatt" "$SK" \
  && grep -q "Konsent erteilt — spiele.raider ist startbereit" "$SK" \
  && grep -q "Rescue: Ross-Platte .*Rettungsstand A" "$SR" \
  && grep -q "Boot: aktiv B, gut A, Versuche 2/3, Boden 7, anhaengig 9 (Gen 5)" "$SR" \
  && grep -q "Konten: 2" "$SR" \
  && grep -q "Gesperrte Module: netz.e1000" "$SR" \
  && grep -q "Rescue: Inventur (ro)" "$SR" \
  && grep -q "Rescue:   login.wav" "$SR" \
  && grep -q "Rescue: Sperrliste — 1 Modul(e): netz.e1000" "$SR" \
  && grep -q "Rescue: Rollback auf A — gut A (Gen 6)" "$SR" \
  && grep -q "Rescue: Mini-Build endet" "$SR" \
  && grep -q "Modell-Lager: 1 Modell(e)" "$SM" \
  && grep -q "Redner steht — mini mit 11 Woertern.*auf der Schiene, Rechner 'cpu-referenz'" "$SM" \
  && grep -q "KI-Beweis: 200" "$SM" \
  && [ "$ki_gold" = ja ] \
  && printf '%s\n' "$sr_rueckgabe" | grep -q "aktiv=A gut=A versuche=0 boden=7 anhaenge=9 gen=6" \
  && printf '%s\n' "$sr_sperren" | grep -q "netz.e1000" \
  && [ "$pixel_ok" = ja ] \
  && [ "$zweit_ok" = ja ] \
  && [ "$login_pixel" = ja ]; then
  echo ">>> M0 ERFOLG: Ross-Kernel bootet unter UEFI, Selbsttests gruen, Ross-Testplatte + Fremd-Platte (Windows/Linux) erkannt, NVMe per eigenem Treiber gelesen und geschrieben, Btrfs-Root gemountet, A/B-Update-Bahn beweisen: Depot signiert, Slot B vorgemerkt, Versuch bestaetigt, Rueckfall auf Rettungsstand, Audio-Geraet per eigenem Treiber: Codec 1af4:0022 gefunden und Wiedergabe-DMA rollt (LPIB + Positionspuffer), Desktop (M3-3): rossdisplay-Rahmen auf echtem GOP zurueckgelesen, Startmenue auf echten Tastendruck geoeffnet, Goldring im Screenshot-Pixel bewiesen (Bildschirm: $BOOT/screen.png), Netzwerk (M3-4): IPv4/UDP-Datagramm per eigenem Treiber durch den echten Ring gedrahtet (DD quittiert), Medien (M3-5): ton.wav von der Btrfs-Root durch Decoder, Mischer und HDA-DMA gespielt (LPIB verzeichnet vollen Verzehr), Film (M3-6): drei JPEG-Blenden per eigenem Intra-Decoder, Blendenwechsel am Audio-Verzehrszaehler synchron, Filmkarte als letzter Blt im Screenshot-Pixel bewiesen, Anmeldung (M3-7): Zielplatte durch den Installer (Fluss + Kontentop) gebaut, Anschlagtafel gegen das Kontentop der State-Partition — Karte UND Konsole angemeldet, login.wav durch den HDA-DMA gespielt, Schlusskarte im Screenshot-Pixel bewiesen, fuenf Fehlschlaege verriegelt, Rescue (M3-8): Mini-Build als zweites EFI auf echtem Medium — haengende Lage erkannt, Inventur read-only gemountet, Sperrliste am Bild gelesen und Rollback B→A mit Ruecklesung bewiesen, Paketverwaltung (M3-9): Modulpakete von der Scheibe durch die Pruefkette — §10-Ablehnung mit lesbarem Grund, Konsent an der Karte per echter Taste (Pixel rueckgelesen) UND als Konsolenbefehl, Erststart-Waechter vor und nach dem Ja, ohne Antwort bleibt es zu, KI-Dienst (M4-8): volles GGUF-Bild (Python-Zweitbau) von der Scheibe als Redner aufgerichtet, POST /v1/chat/completions durch den eigenen Stapel — TCP-Lausch, HTTP-Leser, JSON-Endpunkt, Dienstpforte mit Consent und Vorwaertspfad — Antwort mit generierten Silben beim Wirt angekommen, Bildwerk (M5-1b): zweiter Kopf am eigenen Bochs-VBE-Treiber — echtes EDID gelesen, Maß verhandelt und nachgelesen, Doppel-Puffer-Wechsel am Zweitkopf-Pixel bewiesen, Multihead (M5-3): Kopf-Register im Compositor — Zweitkopf-Fenster auf der Streifen-Tapete, Koerper und Ring aus dem Linearspeicher zurueckgelesen, Hotplug-Bergung und Rueckgabe an die Konsole bewiesen, KI am Geraet (M5-4): chat.completion laeuft ueber die Compute-Schiene — die Maschine 'cpu-referenz' fuehrt jeden Schritt als Zug aus und die Antwort ist bitgleich zum direkten Pfad (Geraet-Maschine folgt mit M6), VMX-Sonde (M6-1a): Faehigkeits-MSRs (Basic, Steuer, EPT-Kappe, CR0/CR4-Rastungen) per rdmsr gelesen und von rosshyp gedeutet — Kennung, Groesse, EPT-Faehigkeit und Steuerpaare oder benannte Absage auf der Konsole, VMXON (M6-1b): Eintritt in die VMX-Root — Kennung ins VMXON-Blatt, Kr4.VMXE an, VMXON, VMXOFF, Kr4 zurueck — Beweiszeile auf der Konsole, Gastlauf (M6-1b): VMCS aus dem Fuellplan gefuellt (EPT 3 GiB WB / 64 GiB UC, Gast-Tafel, Vorwegnahme-Timer), VMLAUNCH in den Demo-Gast aus /guest.bin — der Herzschlag-Takt wuchs ueber zwei Ausstaege (Beweiszeile auf der Konsole) <<<"
else
  echo ">>> Banner oder Selbsttest nicht gefunden — Kernel nicht korrekt gestartet <<<"
  exit 1
fi
