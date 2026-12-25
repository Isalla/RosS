#!/usr/bin/env bash
# Ross M8-4 — Virtualisierungs-Gate: die laufende Suite (docs/26, §13).
#
# Das stehende Tor fuer "stabil in Virtualisierung". Es faehrt die drei
# Einzelbeweise der Baustelle M8 als EINE Suite und bündelt ihr Urteil:
#
#   M8-1  scripts/stabilitaet.sh   — Wiederholbarkeit + saubere Degradation
#                                    (QEMU-Matrix, TCG; keine Panik, deterministisch)
#   M8-2  scripts/gastkaefig.sh    — Gast-Kaefig: isolierter Absturz + Neustart
#                                    (nested-KVM; 3 Sitze, Wirt ueberlebt)
#   M8-3  scripts/gastkvm.sh       — VMX-Sonde unter echtem KVM, beide Flag-Lagen
#                                    (mit Fahne Root, ohne Fahne kein MSR-Griff)
#
# M8-2 und M8-3 brauchen echtes KVM (/dev/kvm). Laeuft die Suite ohne KVM,
# melden diese beiden eine klare Absage (Exit 2) — das ist KEIN Fehler, sondern
# eine Umgebung, in der nur der TCG-Teil (M8-1) gefahren werden kann. Das
# volle Gate gilt auf einem KVM-Rechner (devki) als bestanden.
#
# Nutzung:  scripts/m8-virtualisierung.sh [N] [--timeout SEK]
#   N         Wiederholungen je Teilbeweis (Standard 5; M8-1 = N je Matrix-Zeile)
# Erfolg:   Exit 0 wenn alle gefahrenen Teile gruen (KVM-Teile duerfen fehlen);
#           Exit 1 sobald EIN Teil eine Abweichung meldet.
set -uo pipefail
cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

ROSS="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SCRIPTS="$ROSS/scripts"

# Argumente an alle Teile weiterreichen.
N=5
TIMEOUT=45
ARGS=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --timeout) TIMEOUT="$2"; shift 2 ;;
    ''|*[!0-9]*) shift ;;
    *) N="$1"; shift ;;
  esac
done
ARGS=("$N" --timeout "$TIMEOUT")

# Ein Teilbeweis fahren und sein Exit-Signal in ein Wort uebersetzen.
# 0=gruen, 1=Abweichung (Fehler), 2=Umgebung sagt ab (nur KVM-Teile).
TEIL_ERGEBNIS=""
teil() {
  local name="$1" skript="$2"
  echo
  echo "################ $name — $skript ################"
  local rc=0
  bash "$SCRIPTS/$skript" "${ARGS[@]}" || rc=$?
  case $rc in
    0) TEIL_ERGEBNIS="$name: GRUEN"; return 0 ;;
    1) TEIL_ERGEBNIS="$name: ABWEICHUNG"; return 1 ;;
    2) TEIL_ERGEBNIS="$name: UEBERSPRUNGEN (kein KVM)"; return 0 ;;
    *) TEIL_ERGEBNIS="$name: FEHLER (Exit $rc)"; return 1 ;;
  esac
}

gesamt=0
uebersprungen=0
declare -A URTEIL

# M8-1 laeuft immer (TCG, kein KVM noetig).
if ! teil "M8-1 Wiederholbarkeit" "stabilitaet.sh"; then gesamt=$((gesamt + 1)); fi
URTEIL[M8-1]="$TEIL_ERGEBNIS"
[[ "$TEIL_ERGEBNIS" == *UEBERSPRUNGEN* ]] && uebersprungen=$((uebersprungen + 1))

# M8-2 / M8-3 brauchen KVM — ohne Rohr Absage (Exit 2), kein Fehler.
if ! teil "M8-2 Gast-Kaefig" "gastkaefig.sh"; then gesamt=$((gesamt + 1)); fi
URTEIL[M8-2]="$TEIL_ERGEBNIS"
[[ "$TEIL_ERGEBNIS" == *UEBERSPRUNGEN* ]] && uebersprungen=$((uebersprungen + 1))

if ! teil "M8-3 VMX unter KVM" "gastkvm.sh"; then gesamt=$((gesamt + 1)); fi
URTEIL[M8-3]="$TEIL_ERGEBNIS"
[[ "$TEIL_ERGEBNIS" == *UEBERSPRUNGEN* ]] && uebersprungen=$((uebersprungen + 1))

echo
echo "==================== M8-VIRTUALISIERUNGSGATE ===================="
printf '  %s\n' "${URTEIL[M8-1]}" "${URTEIL[M8-2]}" "${URTEIL[M8-3]}"
echo "  (je N=$N, Timeout ${TIMEOUT}s)"
echo
if [[ $gesamt -gt 0 ]]; then
  echo "  TOR GESCHEITERT: $gesamt Teil(e) mit Abweichung."
  echo "  'stabil in Virtualisierung' ist NICHT erfuellt."
  exit 1
fi
if [[ $uebersprungen -gt 0 ]]; then
  echo "  TEILWEISE GRUEN: $uebersprungen KVM-Teil(e) ohne /dev/kvm uebersprungen."
  echo "  Volles Gate nur auf einem KVM-Rechner (devki) beweisbar."
  exit 0
fi
echo "  TOR BESTANDEN: Wiederholbarkeit + Gast-Kaefig + VMX-unter-KVM — alle gruen."
echo "  'stabil in Virtualisierung' ist erfuellt (docs/26, §13)."
exit 0
