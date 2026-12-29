#!/usr/bin/env bash
# Ross M16-3 — die Anomalie-Karte am echten Medium: Muster-Report unter QEMU.
#
# Was dieser Harness zeigt (docs/34 §13, M16-3-Abnahme), und nur was er zeigt:
#   Angriff  Ein inszenierter Angriff auf einen Befehl (Taste `A`, S-5): die
#      Sturm-Stufe (S-2) handelt wirklich — der Wächter stößt den Schreibsturm
#      ab; die Köder-Stufe (S-6) handelt wirklich — der Lockvogel wird gelegt,
#      von `ki-rolle` angetroffen und der Leser danach entlassen (§13-Tor 2).
#      Der Beweis erfindet keinen Fund (§17): das Fenster zählt nur, was steht.
#   Eine Karte  Über der Schwelle (`GRUPPEN_MIN`, dokumentiert, nicht
#      versteckt) erscheint genau EINE Anomalie-Karte. Der Kern nennt ihre
#      Blauprobe auf der Konsole; die Pixelprobe liest genau diese Stelle ab —
#      sie rät nichts (Gold-Zeile im Kopf, Rand und Körper der Karte).
#   Ein Satz, mehrere Einträge  Der Report ist genau EIN Journaleintrag (Art
#      `Musterbericht`, Kurzname `Muster`); die Funde bleiben ihre eigenen
#      Einträge — der Serienbericht zählt sie und die Kette bleibt ok.
#   Bedienung  Nach Karte und Report läuft der Boot weiter bis zum
#      Serienbericht am Boot-Ende: die Maschine ist bedienbar geblieben.
#      §13-Tor 1/5: keine Sperre geschrieben (das Bild sagt dasselbe wie die
#      Konsole), jeder Fehlweg wäre benannt (S-3).
#
# Was er NICHT zeigt: dass die Wehr von selbst handelt (S-5 — nur auf
#   Befehl), und dass die Karte mehr täte als melden.
#
# Nutzung:  scripts/muster-qemu.sh [--timeout SEK]
# Erfolg:   Exit 0 wenn Boot, Karten-Pixel und Bild-Prüfung grün sind; Exit 1
#           bei Abweichung; Exit 2 wenn die Umgebung fehlt — keine Panik.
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
ARBEIT="$PROJEKT/.tmp/ross/m16/muster"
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

echo "== Ross-Platte bauen (Layout + State + Depot + Gast) =="
python3 "$ROSS/scripts/mkbtrfs.py" "$ARBEIT/btrfs.img" >/dev/null
python3 "$ROSS/scripts/mkupdate.py" --in "$ARBEIT/btrfs.img" \
  --out "$ARBEIT/depot.bin" >/dev/null
[[ -f "$ARBEIT/depot.bin" ]] || { echo "FEHLER: Depot fehlt"; exit 2; }
PLATTE="$ARBEIT/muster-nvme.img"
"$CARGO_HOME/bin/cargo" run --release -q -p rossblk --example mkgpt -- \
  "$PLATTE" --btrfs "$ARBEIT/btrfs.img" --depot "$ARBEIT/depot.bin" >/dev/null 2>&1 \
  || { echo "FEHLER: mkgpt baute die Platte nicht"; exit 2; }
python3 "$ROSS/scripts/mkfat.py" "$ARBEIT/esp.img" "$EFI" EFI/BOOT/BOOTX64.EFI >/dev/null
cp -f "$PREFIX/usr/share/OVMF/OVMF_CODE_4M.fd" "$ARBEIT/"
cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_4M.fd" "$ARBEIT/OVMF_VARS_rw.fd"
rm -f "$ARBEIT"/serial-*.log "$ARBEIT/qmp.sock" \
      "$ARBEIT/muster.ppm" "$ARBEIT/muster.png"

STAAT=24582                       # Beginn der State-Partition auf der Ross-Platte
MARK_BEREIT="Mappe: bereit"       # die Frage des Beweises — erst dann ist die Taste ein Befehl
MARK_KARTE="Muster: Karte gemalt" # die Karte ist gemalt — jetzt ist der Screenshot faellig
MARK_ENDE="Verkettung"            # der Journal-Report am Boot-Ende
MARK_PANIK="[PANIC]:"
KOEDER=".steuererkennungen.txt"
ROLLE="ki-rolle"
STURM_DATEI="muster-sturm.txt"

FEHLER=0
sag() { printf '  %s\n' "$1"; }

# ---- Ein Muster-Boot auf dem gleichbleibenden Bild ----------------------------
# Der Kern malt die Karte IM Beweis (Taste `A`), der Screenshot-Strang wartet
# auf die Zeile mit der Blauprobe und greift das Bild ab, ehe der Report
# kommt. Ross hält am Boot-Ende; der Harness wartet auf den Report und beendet
# QEMU. Das NVMe-Bild bleibt liegen.
muster_boot() {
  local name="$1"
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
  local pid=$! erreicht=0
  for _ in $(seq 1 50); do
    [[ -S "$ARBEIT/qmp.sock" ]] && break
    kill -0 "$pid" 2>/dev/null || { echo "  FEHLER: QEMU starb beim Start."; return 1; }
    sleep 0.2
  done
  if [[ ! -S "$ARBEIT/qmp.sock" ]]; then
    echo "  FEHLER: QMP-Socket erschien nicht — QEMU startete nicht:"
    tail -3 "$ARBEIT/qemu-$name.log" | sed 's/^/    /'
    kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true
    return 1
  fi
  (
    # Die Taste ist der Befehl (S-5): erst die Bereit-Marke, dann `a` — ohne
    # Antwort unterbleibt der Beweis, er handelt nie von selbst.
    until grep -qaF "$MARK_BEREIT" "$ser" 2>/dev/null; do sleep 0.2; done
    for versuch in 1 2 3; do
      python3 "$ROSS/scripts/qmp-shot.py" "$ARBEIT/qmp.sock" --sendkey a && break
      echo "(Taste-Versuch $versuch per QMP nicht uebergeben)"
      sleep 1
    done
  ) &
  (
    # Der Screenshot des Beweises: auf die Zeile mit der Blauprobe folgen,
    # dann das Bild holen — die Pixelprobe haelt das Harness beim Wort.
    until grep -qaF "$MARK_KARTE" "$ser" 2>/dev/null; do sleep 0.2; done
    python3 "$ROSS/scripts/qmp-shot.py" "$ARBEIT/qmp.sock" \
      "$ARBEIT/muster.ppm" "$ARBEIT/muster.png" >/dev/null 2>&1 \
      || echo "(Screenshot per QMP nicht erstellt)"
  ) &
  local waited=0
  for _ in $(seq 1 $(( TIMEOUT * 5 ))); do
    if grep -qaF "$MARK_ENDE" "$ser" 2>/dev/null; then erreicht=1; break; fi
    if ! kill -0 "$pid" 2>/dev/null; then break; fi
    if [[ $waited -eq 200 && ! -s "$ser" ]]; then
      echo "  FEHLER: $ser bleibt leer — der Gast meldet nichts (Firmware?)."
      break
    fi
    sleep 0.2; waited=$(( waited + 1 ))
  done
  sleep 3  # Rest-Protokoll und Screenshot-Strang nachlaufen lassen
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  [[ $erreicht -eq 1 ]]
}

# ---- Boot: der Angriff auf Befehl `A` — eine Karte, ein Satz, bedienbar ------
echo "== Boot (Muster-Beweis auf Tastendruck A) =="
if ! muster_boot boot1; then
  sag "FEHLER: der Boot erreichte den Journal-Report nicht (Kipp/Haengen?)."
  FEHLER=1
  S1="$ARBEIT/serial-boot1.log"
else
  S1="$ARBEIT/serial-boot1.log"
  grep -qaF "$MARK_PANIK" "$S1" && { sag "FEHLER: der Boot meldete [PANIC]."; FEHLER=1; }
  grep -qa "Mappe: in Dienst" "$S1" \
    || { sag "FEHLER: die Mappe kam nicht in Dienst."; FEHLER=1; }
  grep -qa "Taste A fuer die Anomalie-Karte" "$S1" \
    || { sag "FEHLER: die Frage nach der Muster-Karte fehlt (Beweis nicht bestellbar?)."; FEHLER=1; }
  # Stufe 1 — der Schreibsturm geschieht wirklich (S-2, §13-Tor 3: feste Kappe).
  grep -qaE "Muster: STURM — Akteur ross-skript\.sturm: [0-9]+ Taten in [0-9]+ ms — " "$S1" \
    || { sag "FEHLER: die Sturm-Stufe stoesst nicht ab — die Gruppe waere erfunden."; FEHLER=1; }
  # Stufe 2 — der Lockvogel wird gelegt und angetroffen (S-6), dann entlassen.
  grep -qaF "Muster: KOEDER — $KOEDER neu ausgelegt" "$S1" \
    || { sag "FEHLER: der Lockvogel wurde nicht gelegt — die Gruppe waere erfunden."; FEHLER=1; }
  grep -qaF "Muster: TREFFER — $ROLLE traf $KOEDER, Hemmung 50 ms" "$S1" \
    || { sag "FEHLER: der Treffer geschah nicht (oder mit falscher Grundhemmung)."; FEHLER=1; }
  grep -qaF "$ROLLE entlassen — Hemmung 50 ms aufgehoben" "$S1" \
    || { sag "FEHLER: die Entlassung fehlt — §13-Tor 2 (umkehrbar) waere offen."; FEHLER=1; }
  # Die Zusammenschau — Schwelle genannt, nicht versteckt; unter der Schwelle
  # hätte nichts erfunden werden dürfen, und das wäre die Widerlegung.
  grep -qaE "Muster: Fenster traegt [0-9]+ Gruppe\(n\) — .*Schwelle 2" "$S1" \
    || { sag "FEHLER: die Zusammenschau nennt keine Schwelle (docs/34: dokumentiert)."; FEHLER=1; }
  [[ $(grep -ca "Muster: unter der Schwelle" "$S1" || true) == 0 ]] \
    || { sag "FEHLER: der Beweis endete unter der Schwelle, obgleich Sturm und Koeder geschahen."; FEHLER=1; }
  # Genau EIN Report-Wort: die Anomalie-Zeile steht genau einmal und nennt
  # beide echten Gruppen mit Fundzahlen (dieselben Worte wie im Journal).
  [[ $(grep -ca "Muster: Anomalie: " "$S1" || true) == 1 ]] \
    || { sag "FEHLER: die Anomalie-Zeile fehlt oder steht mehrfach (kein genau-ein-Report)."; FEHLER=1; }
  grep -qaE "Muster: Anomalie: .*Schreibsturm \([0-9]+ Fund(e)?\).*Koederfeld \([0-9]+ Fund(e)?\)" "$S1" \
    || { sag "FEHLER: die Anomalie-Zeile nennt beide Gruppen nicht mit Fundzahlen."; FEHLER=1; }
  grep -qaE "Muster: Report als ein Satz geschrieben \(Folge [0-9]+\)" "$S1" \
    || { sag "FEHLER: der Report-Satz wurde nicht mit Folge geschrieben (kein Schreibpfad benannt?)."; FEHLER=1; }
  # §13-Tor 1: reine Meldung — keine Sperre, kein gesperrter Leser; die
  # Maschine bleibt bedienbar (der Boot läuft weiter bis zum Report).
  grep -qa "Muster: keine Sperre geschrieben, kein Leser gesperrt" "$S1" \
    || { sag "FEHLER: die Bedienbarkeit wurde nicht bestaetigt."; FEHLER=1; }
  # Die Karte — eine, mit von ihr selbst benannter Blauprobe.
  [[ $(grep -ca "Muster: Karte gemalt" "$S1" || true) == 1 ]] \
    || { sag "FEHLER: die Anomalie-Karte wurde nicht genau einmal gemalt."; FEHLER=1; }
  # Der Serienbericht am Boot-Ende: die Funde bleiben eigene Einträge (>= 5)
  # und die Artenliste nennt die Sturm-Art (`Loeschmuster`), `Koederfeld` UND
  # `Muster` — der Report-Satz steht wirklich in der Kette, und die Kette ist ok.
  grep -qaE "Journal: [0-9]+ Eintrag\(e\) — Verkettung ok \(Loeschmuster, Koederfeld, Muster\)" "$S1" \
    || { sag "FEHLER: der Boot-Ende-Report fuehrt die Muster-Art nicht in der Kette."; FEHLER=1; }
  N=$(grep -aoE "Journal: [0-9]+ Eintrag" "$S1" | tail -1 | grep -oE "[0-9]+" || true)
  [[ -n "$N" && "$N" -ge 5 ]] \
    || { sag "FEHLER: der Report zaehlt nur ${N:-?} Eintraege — die Funde waeren nicht einzeln erhalten."; FEHLER=1; }
  sag "Boot: ${N:-?} Eintraege, Sturm und Koeder gefunden, genau ein Report-Satz."
fi

# ---- Pixel-Beweis der Karte (die Lage nennt der Kern, nicht das Harness) -----
pixel_ok=nein
if [[ -f "$ARBEIT/muster.ppm" ]] && python3 - "$ARBEIT/muster.ppm" "$S1" <<'PYEOF'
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
k = re.search(
    r"Muster: Karte gemalt — (\d+)x(\d+) bei \((\d+),(\d+)\), Blauprobe FOKUS bei \((\d+),(\d+)\)",
    log,
)
if not k:
    print("Kartenzeile mit Blauprobe fehlt im Protokoll")
    sys.exit(1)
cw, ch, cx, cy, bx, by = (int(g) for g in k.groups())
sitz = cx + cw <= w and cy + ch <= h
rand = rgb(cx + 5, cy) == (96, 96, 112)        # RAND der Karte, obere Kante
koerper = rgb(cx + 5, cy + ch // 2) == (42, 42, 56)  # KOERPER links der Texte
gold = 0                                        # FOKUS-Pixel der Kopfzeile
for yy in range(by, by + 8):
    for xx in range(bx, bx + 160):
        if rgb(xx, yy) == (224, 176, 48):
            gold += 1
kopf = gold > 15
text = 0                                        # TEXT-Pixel der Gruppenzeilen
for yy in range(cy + 26, cy + ch - 18):
    for xx in range(cx + 10, cx + cw - 10):
        if rgb(xx, yy) == (232, 232, 240):
            text += 1
zeilen = text > 30
if sitz and rand and koerper and kopf and zeilen:
    sys.exit(0)
print(f"Pixelprobe: sitz={sitz} rand={rgb(cx + 5, cy)} koerper={rgb(cx + 5, cy + ch // 2)} "
      f"gold={gold} (>15) text={text} (>30) bei ({cx},{cy}) {cw}x{ch} auf {w}x{h}")
sys.exit(1)
PYEOF
then
  pixel_ok=ja
fi
echo "Screenshot-Pixelprobe (Rand/Körper/Gold-Kopf/Text der Karte): $pixel_ok"
if [[ "$pixel_ok" != ja ]]; then
  sag "FEHLER: die Karte ist nicht als Fläche und Text in Pixeln belegt."
  FEHLER=1
fi

# ---- Stand-Pruefung am Bild (dieselbe Lesebahn wie im Kernel) ---------------
echo "== Stand-Pruefung (State-Partition des Bildes) =="
if STAND=$(timeout 120 "$CARGO_HOME/bin/cargo" run -q --release -p ross-kernel \
    --example mappe_stand -- --bild "$PLATTE" --staat "$STAAT" --liste 2>&1); then
  printf '%s\n' "$STAND" | sed 's/^/  /'
  printf '%s' "$STAND" | grep -q "MAPPE: folgt=" \
    || { sag "FEHLER: die Mappe auf der Scheibe ist nicht lesbar."; FEHLER=1; }
  printf '%s' "$STAND" | grep -q "KOEDERFELD: 1 Lockvogel" \
    || { sag "FEHLER: das Koederfeld zaehlt auf der Scheibe nicht genau einen Lockvogel."; FEHLER=1; }
  printf '%s' "$STAND" | grep -qF "DATEI $KOEDER" \
    || { sag "FEHLER: der Lockvogel steht nicht im Verzeichnis der Scheibe."; FEHLER=1; }
  printf '%s' "$STAND" | grep -q "\[KOEDER\]" \
    || { sag "FEHLER: die Kennzeichnung [KOEDER] fehlt im Bild."; FEHLER=1; }
  printf '%s' "$STAND" | grep -qF "DATEI $STURM_DATEI" \
    || { sag "FEHLER: die Sturm-Akte fehlt auf der Scheibe (die Stufe handelte nicht)."; FEHLER=1; }
  printf '%s' "$STAND" | grep -qE "SPERRliste: (leer|keine geschrieben)" \
    || { sag "FEHLER: der Musterbeweis hinterliess eine Sperre — er meldet nur (§13-Tor 1)."; FEHLER=1; }
else
  sag "FEHLER: mappe_stand lief nicht erfolgreich:"
  printf '%s\n' "$STAND" | tail -4 | sed 's/^/    /'
  FEHLER=1
fi

# ---- Beweisprotokoll (bleibt unter .tmp/ross/m16 erhalten) -------------------
BELEG="$PROJEKT/.tmp/ross/m16/muster-beweis.txt"
{
  echo "== Ross M16-3 — Musterbeweis (QEMU, $(date -Is)) =="
  grep -a "Muster: \|Journal: .*Verkettung\|Mappe: bereit\|Screenshot-Pixelprobe" "$S1" 2>/dev/null
  echo "Pixelprobe: $pixel_ok"
  [[ -n "${STAND:-}" ]] && printf '%s\n' "$STAND" | grep -a "KOEDERFELD\|SPERRliste\|MAPPE:"
} > "$BELEG" 2>/dev/null
echo "Beleg: $BELEG"

echo
if [[ $FEHLER -eq 0 ]]; then
  echo "MUSTER QEMU: GRÜN — der inszenierte Angriff (Sturm + Köder, nur auf"
  echo "  Befehl A) ergab genau EINE Anomalie-Karte und genau EINEN Report-"
  echo "  Satz; die Funde blieben eigene Einträge, die Kette ist ok, und die"
  echo "  Maschine blieb bedienbar — keine Sperre (docs/34 M16-3/V8, §13)."
else
  echo "MUSTER QEMU: ABWEICHUNG — siehe die FEHLER-Zeilen oben."
fi
exit $FEHLER
