#!/usr/bin/env bash
# Ross M14-3 — signierte Akte am echten Medium: Befehls-Wehr und Export-Beweis.
#
# Was dieser Harness zeigt (docs/32, M14-3-Abnahme), und nur was er zeigt:
#   A  OHNE Nutzerbefehl bleibt das Wechselmedium (nackte NVMe-Platte mit der
#      Akten-Seriennummer) BYTE-WEISE unverändert — der Export ist kein Dienst
#      (S-5/V5). Der Boot meldet das Medium und fragt; niemand antwortet; Ross
#      schreibt nichts.
#   B  Auf ausdrücklichen Befehl (echter Tastendruck 'E' über QMP in die
#      Konsole) legt der Kernel die signierte Akte (ROJA — verketteter Ring +
#      bescheinigter Kopf + Ed25519 über die M13-Wurzel) auf das Medium und
#      bestätigt durch Rücklesung.
#   V  Der Host-Verifizierer (dieselbe pruefe-Bahn wie im crate) prüft das
#      echte Mediumbild: Akte echt, Kette bis zum gemeldeten seq, Signierer =
#      Anlagen-Anker. Ein gekippeltes Byte im Bild ⇒ VERWORFEN, benannt.
#   C  M21-2-D: Die Geltung wohnt bei der Tafel. Nach einem Wechsel (Taste 'T')
#      auf eine Tafel ohne `akte`-Eintrag verweigert selbst der ausdrückliche
#      'E'-Befehl den Export — Verweigerung benannt auf der Konsole und im
#      selben Boot auf Scheibe gesichert (S-3). Hostseitig prüft `pruefakte
#      --tafel` gegen dieselbe Tafel: mit Anker gilt die Akte, ohne beglaubigt
#      nichts.
#
# Wie journal-qemu.sh unter echtem KVM; drei Boote auf gleichbleibenden
# Bildern (A ohne Taste, B mit Taste `E`, C Wechsel `T` + Befehl `E`), dazu
# hostseitige Verifikation mit `pruefakte`.
# Das Wechselmedium entsteht als nacktes Nullbild — Layout-Nummer ROSSJOURNL2
# erklärt es zum Akte-Medium; ab Lauf C trägt es zusätzlich den Kandidaten.
#
# Nutzung:  scripts/akte-qemu.sh [--timeout SEK]
# Erfolg:   Exit 0 wenn Wehr und Export grün; Exit 1 bei Abweichung; Exit 2
#           wenn die Umgebung fehlt (kein /dev/kvm, keine Werkzeuge).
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
ARBEIT="$PROJEKT/.tmp/ross/m14/akte"
mkdir -p "$ARBEIT"

TIMEOUT=120
[[ "${1:-}" == "--timeout" ]] && TIMEOUT="$2"

if [[ ! -r /dev/kvm || ! -w /dev/kvm ]]; then
  echo "ABSAGE: /dev/kvm nicht lesbar/schreibbar — echtes KVM nicht verfuegbar."
  exit 2
fi

# Fail-closed gegen Bild-Sperren: QEMU sperrt seine Bilder; ein Altlauf aus
# einer anderen Sitzung wuerde jeden Boot still abstuerzen lassen. Lieber
# benennen und absagen (das [-]-Muster matcht nie die eigene Shell-Zeile).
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

echo "== Medien bauen (Ross-Platte + nacktes Wechselmedium + ESP) =="
python3 "$ROSS/scripts/mkbtrfs.py" "$ARBEIT/btrfs.img" >/dev/null
python3 "$ROSS/scripts/mkupdate.py" --in "$ARBEIT/btrfs.img" \
  --out "$ARBEIT/depot-falsch.bin" --falsch >/dev/null
[[ -f "$ARBEIT/depot-falsch.bin" ]] || { echo "FEHLER: Depot fehlt"; exit 2; }
"$CARGO_HOME/bin/cargo" run --release -q -p rossblk --example mkgpt -- \
  "$ARBEIT/journal-nvme.img" --btrfs "$ARBEIT/btrfs.img" \
  --depot "$ARBEIT/depot-falsch.bin" >/dev/null 2>&1 \
  || { echo "FEHLER: mkgpt baute die Platte nicht"; exit 2; }
# Das Wechselmedium: nacktes Nullbild (16 MiB), von Haus aus leer — jede
# nicht-null Byte am Ende von Lauf A wäre ein Schreibbeweis gegen S-5.
# Vorher zwingend verwerfen: truncate auf einer bereits 16 MiB großen Datei
# ist ein No-op und würde Altlasten eines Vorlaufs als Verletzung melden.
rm -f "$ARBEIT/wechsel.img" "$ARBEIT/wechsel-gekippelt.img"
truncate -s 16M "$ARBEIT/wechsel.img"
python3 "$ROSS/scripts/mkfat.py" "$ARBEIT/esp.img" "$EFI" EFI/BOOT/BOOTX64.EFI >/dev/null
cp -f "$PREFIX/usr/share/OVMF/OVMF_CODE_4M.fd" "$ARBEIT/"
cp -f "$PREFIX/usr/share/OVMF/OVMF_VARS_4M.fd" "$ARBEIT/OVMF_VARS_rw.fd"

# Kernel-Marker (journal- und nvme-Modul in efi_main).
MARK_MEDIUM="Akte-Medium erkannt"
MARK_FRAGE="Akte: Medium bereit"
MARK_WEHR="Akte: keine Taste"
MARK_EXPORT="Akte: signiert und exportiert"
MARK_VERW="Export verweigert (fail-closed)"
MARK_TAFEL_FRAGE="Anker-Tafel: Kandidat seq"
MARK_TAFEL_WECHSEL="Anker-Tafel: gewechselt"
MARK_BERICHT="Verkettung"
MARK_PANIK="[PANIK]:"
STAAT=24582

# ---- Ein Akte-Boot: QEMU mit zwei NVMe-Platten + QMP-Taste -------------------
# $1 = Laufname, $2 = "taste" wenn per QMP 'e' gegeben werden soll, "verweigern"
# fuer M21-2-D (erst 't' an der Tafel-Pforte, spaeter 'e' an der Akte-Frage),
# sonst reine Wehr: niemand antwortet. Wartet auf den End-Marker des Akte-Schritts.
akte_boot() {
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
    -drive format=raw,file="$ARBEIT/journal-nvme.img",if=none,id=nvm0 \
    -device nvme,drive=nvm0,serial=ROSSJOURNAL \
    -drive format=raw,file="$ARBEIT/wechsel.img",if=none,id=nvm1 \
    -device nvme,drive=nvm1,serial=ROSSJOURNL2 \
    -audiodev none,id=n0 -device intel-hda -device hda-duplex,audiodev=n0 \
    >/dev/null 2>"$ARBEIT/qemu-$name.log" &
  local pid=$! erreicht=0 getan=0 getan2=0 fruehtod=0
  # QMP-Socket muss existent sein, bevor eine Taste geworfen werden kann —
  # fehlt es, war der Start fehlerhaft (Bildsperre? Argumentfehler?).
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
  # Taste senden, sobald die Frage steht (echter Tastendruck, kein Rat) —
  # mit Wiederholung, denn der Kernel fragt mehrere Sekunden lang.
  if [[ "$geschmack" == "taste" ]]; then
    (
      until grep -qaF "$MARK_FRAGE" "$ser" 2>/dev/null; do
        sleep 0.2
      done
      for versuch in 1 2 3; do
        python3 "$ROSS/scripts/qmp-shot.py" "$ARBEIT/qmp.sock" --sendkey e \
          && break
        echo "(Taste-Versuch $versuch per QMP nicht uebergeben)"
        sleep 1
      done
    ) &
    getan=$!
  fi
  # M21-2-D-Verweigerung: zwei Tasten der Reihe — erst `t` an der Pforte
  # (Wechsel auf die Tafel ohne akte-Anker), dann `e` an der Akte-Frage.
  if [[ "$geschmack" == "verweigern" ]]; then
    (
      until grep -qaF "$MARK_TAFEL_FRAGE" "$ser" 2>/dev/null; do sleep 0.2; done
      for versuch in 1 2 3; do
        python3 "$ROSS/scripts/qmp-shot.py" "$ARBEIT/qmp.sock" --sendkey t \
          && break
        sleep 1
      done
    ) &
    getan=$!
    (
      until grep -qaF "$MARK_FRAGE" "$ser" 2>/dev/null; do sleep 0.2; done
      for versuch in 1 2 3; do
        python3 "$ROSS/scripts/qmp-shot.py" "$ARBEIT/qmp.sock" --sendkey e \
          && break
        sleep 1
      done
    ) &
    getan2=$!
  fi
  local endmarker="$MARK_WEHR"
  [[ "$geschmack" == "taste" ]] && endmarker="$MARK_EXPORT"
  [[ "$geschmack" == "verweigern" ]] && endmarker="$MARK_VERW"
  local waited=0
  for _ in $(seq 1 $(( TIMEOUT * 5 ))); do
    if grep -qaF "$endmarker" "$ser" 2>/dev/null; then erreicht=1; break; fi
    if ! kill -0 "$pid" 2>/dev/null; then fruehtod=1; break; fi
    sleep 0.2; waited=$(( waited + 1 ))
  done
  sleep 1  # Rest-Protokoll nachlaufen lassen
  if [[ $erreicht -eq 0 && $fruehtod -eq 1 ]]; then
    echo "  FEHLER: QEMU starb vor dem Endmarker — stderr:"
    tail -3 "$ARBEIT/qemu-$name.log" | sed 's/^/    /'
    echo "  (Protokoll: $ser)"
  fi
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  [[ -n "$geschmack" ]] && { kill "$getan" 2>/dev/null || true; wait "$getan" 2>/dev/null || true; }
  [[ "$geschmack" == "verweigern" ]] && { kill "$getan2" 2>/dev/null || true; wait "$getan2" 2>/dev/null || true; }
  # Bildsperren gibt QEMU erst mit sicherem Exit frei — kurz nachsetzen.
  for _ in $(seq 1 25); do
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.2
  done
  [[ $erreicht -eq 1 ]]
}

# Ist das Bild noch lauter Nullbytes? (Wehr-Beweis: kein Byte geschrieben.)
nurnull() {
  python3 - "$1" <<'PY'
import sys
with open(sys.argv[1], "rb") as f:
    data = f.read()
sys.exit(0 if not any(data) else 1)
PY
}

FEHLER=0
sag() { printf '  %s\n' "$1"; }

# ---- Lauf A: Medium erkannt, Frage ohne Antwort — nichts wird geschrieben ---
echo "== Lauf A (Wehr: ohne Befehl bleibt das Wechselmedium unveraendert) =="
if ! akte_boot wehr; then
  sag "FEHLER: Lauf A meldete nicht '$MARK_WEHR' (Frage oder Wehr fehlt?)."
  FEHLER=1
else
  SA="$ARBEIT/serial-wehr.log"
  grep -qaF "$MARK_PANIK" "$SA" && { sag "FEHLER: Lauf A meldete [PANIK]."; FEHLER=1; }
  grep -qa "$MARK_MEDIUM" "$SA" \
    || { sag "FEHLER: Wechselmedium wurde nicht erkannt."; FEHLER=1; }
  if nurnull "$ARBEIT/wechsel.img"; then
    sag "Wehr OK: kein Tastendruck — Wechselmedium weiter lauter Nullbytes."
  else
    sag "FEHLER: Wechselmedium OHNE Befehl beschrieben — S-5 verletzt."
    FEHLER=1
  fi
fi

# ---- Lauf B: echter Tastendruck 'E' — signierte Akte auf das Medium ---------
echo "== Lauf B (Befehl: Taste E — Akte wird exportiert) =="
if ! akte_boot befehl taste; then
  sag "FEHLER: Lauf B meldete nicht '$MARK_EXPORT' (Taste kam nicht an?)."
  FEHLER=1
else
  SB="$ARBEIT/serial-befehl.log"
  grep -qaF "$MARK_PANIK" "$SB" && { sag "FEHLER: Lauf B meldete [PANIK]."; FEHLER=1; }
  grep -qa "$MARK_EXPORT" "$SB" \
    || { sag "FEHLER: Export-Marker fehlt."; FEHLER=1; }
  SEQK=$(grep -oaE "seq [0-9]+" "$SB" 2>/dev/null | grep -oE "[0-9]+" | tail -1)
  sag "Boot meldet seq=${SEQK:-?} (Ruecklesung am Export-Marker bestaetigt)."
fi

# ---- Verifikation am echten Mediumbild (Host, dieselbe pruefe-Bahn) ---------
if [[ $FEHLER -eq 0 ]]; then
  echo "== Verifikation (pruefakte gegen Wechselmedium) =="
  VOUT=$("$CARGO_HOME/bin/cargo" run -q --release -p rossjournal --example pruefakte -- \
    "$ARBEIT/wechsel.img" 2>&1) || { sag "FEHLER: Verifizierer verwirft das Medium: $VOUT"; FEHLER=1; }
  if [[ $FEHLER -eq 0 ]]; then
    sag "$VOUT"
    SEQV=$(printf '%s' "$VOUT" | grep -oaE "seq [0-9]+" | grep -oE "[0-9]+" | tail -1)
    if [[ -n "$SEQK" && "$SEQV" == "$SEQK" ]]; then
      sag "Kopf-Gleichheit: Verifizierer-seq $SEQV == Boot-seq $SEQK."
    else
      sag "FEHLER: seq weicht ab (Verifizierer=${SEQV:-?} Boot=${SEQK:-?})."
      FEHLER=1
    fi
  fi
  # M21-2-D: Die Ankerliste wird **die Tafel**. Positiv: die eingebrannte
  # Starttafel führt den Anlagen-Anker als `akte`-Anker — sie beglaubigt die
  # Akte des echten Mediums. Negativ: eine Tafel ohne `akte`-Eintrag beglaubigt
  # nichts — fail-closed und benannt. Geltung kommt aus der Tafel, nicht mehr
  # aus der Quelltext-Konstante.
  if ! "$CARGO_HOME/bin/cargo" run -q --release -p rossanker --example tafel_bauen -- \
      --seq 2 --n 1 --gegen rossanker/fixtures/starttafel.bin \
      --out "$ARBEIT/kand-ohne-akte.bin" --rahmen "$ARBEIT/kand-ohne-akte.rahm" \
      --anker-text "Ross Verlagsschluessel M13":update \
      --anker-text "Ross M21 Tafelverwaltung Platzhalter":tafel \
      >"$ARBEIT/tafel-ohne-akte.log" 2>&1; then
    sag "FEHLER: Tafel ohne akte-Anker wurde nicht gebaut."
    FEHLER=1
  fi
  if [[ $FEHLER -eq 0 ]]; then
    if TOUT=$("$CARGO_HOME/bin/cargo" run -q --release -p rossjournal --example pruefakte -- \
         "$ARBEIT/wechsel.img" --tafel rossanker/fixtures/starttafel.bin 2>&1); then
      sag "$(printf '%s\n' "$TOUT" | tail -1)"
      sag "Tafel-Positiv: Starttafel (mit akte-Anker) beglaubigt die echte Akte."
    else
      sag "FEHLER: Akte verworfen, obwohl die Tafel den akte-Anker fuehrt: $TOUT"
      FEHLER=1
    fi
    if "$CARGO_HOME/bin/cargo" run -q --release -p rossjournal --example pruefakte -- \
         "$ARBEIT/wechsel.img" --tafel "$ARBEIT/kand-ohne-akte.bin" \
         >"$ARBEIT/pruef-ohne-akte.log" 2>&1; then
      sag "FEHLER: Tafel ohne akte-Anker beglaubigte die Akte — nicht fail-closed."
      FEHLER=1
    elif grep -q "fail-closed" "$ARBEIT/pruef-ohne-akte.log"; then
      sag "$(grep -a "fail-closed" "$ARBEIT/pruef-ohne-akte.log" | head -1)"
      sag "Tafel-Negativ: ohne akte-Anker wird nichts beglaubigt."
    else
      sag "FEHLER: Verweigerung nennt keinen Grund: $(tail -1 "$ARBEIT/pruef-ohne-akte.log")"
      FEHLER=1
    fi
  fi
  # Manipulationsbeweis am ECHTEN Bild: das letzte Fort-Byte des letzten Satzes
  # kippeln (dasselbe Muster wie der Tamper-Test in akte.rs) ⇒ VERWORFEN, und
  # die Ablehnung nennt die Kette als Grund (nicht bloß 'kaputt'). Der Offset
  # kommt aus dem Aktenkopf (payload_len bei Byte 77), nicht aus Annahmen über
  # die Zahl der Einträge.
  KOP="$ARBEIT/wechsel-gekippelt.img"
  cp -f "$ARBEIT/wechsel.img" "$KOP"
  python3 - "$KOP" <<'PY'
import struct, sys
p = sys.argv[1]
with open(p, "rb") as f:
    f.seek(77)
    payload = struct.unpack("<I", f.read(4))[0]
if payload < 256 or payload % 256:
    sys.exit("KIPPEL: ungewöhnliche Payload-Länge %d — Ring ohne Sätze?" % payload)
off = 81 + payload - 1     # letztes Fort-Byte des letzten Satzes
with open(p, "r+b") as f:
    f.seek(off)
    b = f.read(1)[0]
    f.seek(off)            # read(1) hat die Position geschoben — zurück
    f.write(bytes([b ^ 0xFF]))
PY
  if "$CARGO_HOME/bin/cargo" run -q --release -p rossjournal --example pruefakte -- \
       "$KOP" >"$ARBEIT/pruef-kippel.log" 2>&1; then
    sag "FEHLER: gekippelte Akte wurde NICHT verworfen."
    FEHLER=1
  else
    if grep -q "Verkettung gebrochen" "$ARBEIT/pruef-kippel.log"; then
      sag "$(tail -1 "$ARBEIT/pruef-kippel.log")"
      sag "Manipulation am echten Medium benannt — Verifizierer haelt."
    else
      sag "FEHLER: Ablehnung nennt die Kette nicht: $(tail -1 "$ARBEIT/pruef-kippel.log")"
      FEHLER=1
    fi
  fi
fi

# ---- Lauf C (M21-2-D): Wechsel auf Tafel ohne akte-Anker — Befehl ohne Geltung
# Der Kandidat (seq 2: update + tafel, **ohne** `akte`-Eintrag) liegt bei
# LBA 2048 auf dem Wechselmedium. `T` vollzieht den Wechsel, `E` verlangt den
# Export — doch die aktive Tafel beglaubigt den Signierer nicht mehr:
# Verweigerung, benannt. Der Fehlweg sichert sich im selben Boot ins Journal
# (die reguläre Sicherung liegt vor der Akte-Frage — die Verweigerung
# persistiert sich selbst, noch ehe der Marker auf der Konsole steht).
echo "== Lauf C (Tafel ohne akte-Anker: Export verweigert, fail-closed) =="
rm -f "$ARBEIT/wechsel.img"
truncate -s 16M "$ARBEIT/wechsel.img"
dd if="$ARBEIT/kand-ohne-akte.rahm" of="$ARBEIT/wechsel.img" bs=512 seek=2048 \
   conv=notrunc status=none
if ! akte_boot verweigern verweigern; then
  sag "FEHLER: Lauf C meldete nicht '$MARK_VERW' (Wechsel oder Verweigerung fehlt?)."
  FEHLER=1
else
  SC="$ARBEIT/serial-verweigern.log"
  grep -qaF "$MARK_PANIK" "$SC" && { sag "FEHLER: Lauf C meldete [PANIK]."; FEHLER=1; }
  grep -qaF "$MARK_TAFEL_WECHSEL" "$SC" \
    || { sag "FEHLER: Lauf C wechselte nicht — keine Basis für die Verweigerung."; FEHLER=1; }
  grep -qaF "kein gueltiger akte-Anker in der Tafel" "$SC" \
    || { sag "FEHLER: Verweigerung nennt den Grund nicht auf der Konsole."; FEHLER=1; }
  grep -qa "$MARK_EXPORT" "$SC" \
    && { sag "FEHLER: Lauf C exportiert TROTZ Tafel ohne akte-Anker."; FEHLER=1; }
  [[ $FEHLER -eq 0 ]] && sag "Wechsel vollzogen — und der Befehl bleibt ohne Geltung: Export verweigert."
  # Roh-Journal-Check am Bild: die Verweigerung muss diesen Boot überleben
  # (S-3: jeder Fehlweg benannt — nicht nur auf der Konsole, auch auf Scheibe).
  # QEMU legt Nachlässe der NVMe-Emulation erst beim Schließen aufs Bild —
  # kurz nachsetzen, statt einen vollständigen Lauf als Fehlweg zu melden.
  if [[ $FEHLER -eq 0 ]]; then
    # (Nicht `grep -q` in der Pipeline — Vorzeit-Exit sendet SIGPIPE an dd,
    # und pipefail macht die Leitung falsch-negativ. Zählen liest bis EOF.)
    TREFFER=$(dd if="$ARBEIT/journal-nvme.img" bs=512 skip="$STAAT" count=700 status=none \
              | grep -ac "kein gueltiger akte-Anker in der Tafel")
    for _ in 1 2 3 4 5; do
      [[ "$TREFFER" -gt 0 ]] && break
      sleep 1
      TREFFER=$(dd if="$ARBEIT/journal-nvme.img" bs=512 skip="$STAAT" count=700 status=none \
                | grep -ac "kein gueltiger akte-Anker in der Tafel")
    done
    if [[ "$TREFFER" -gt 0 ]]; then
      sag "Journal-Rohcheck: die Verweigerung steht im Journal — Fehlweg benannt (S-3)."
    else
      sag "FEHLER: die Verweigerung steht nicht im Journal (S-3)."
      sag "DIAG: Wechsel-Text im Bild: $(dd if="$ARBEIT/journal-nvme.img" bs=512 skip="$STAAT" count=700 status=none | grep -ac 'Anker-Tafel: gewechselt') Treffer."
      FEHLER=1
    fi
  fi
fi

echo
if [[ $FEHLER -eq 0 ]]; then
  echo "== GRUEN: ohne Befehl bleibt das Medium unbeschrieben (S-5-Wehr);"
  echo "   auf echten Tastendruck liegt die signierte Akte auf dem Medium,"
  echo "   der Verifizierer bestaetigt Kette, seq und Signatur — und verwirft"
  echo "   Manipulation benannt. Eine Tafel ohne akte-Anker verweigert den"
  echo "   Export, fail-closed und im Journal benannt (M21-2-D). =="
  exit 0
else
  echo "== ABWEICHUNG — Protokolle: $ARBEIT/serial-wehr.log, serial-befehl.log =="
  exit 1
fi
