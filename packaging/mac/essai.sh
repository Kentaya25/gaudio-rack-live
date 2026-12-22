#!/bin/bash
# Ouvre l'appli construite, la fait planter et vérifie qu'elle revient seule. Pour les Mac de GitHub :
# les réglages de Rack Live de l'ordinateur sont ceux qui servent.
# Usage : essai.sh [dossier des captures]
set -uo pipefail
cd "$(dirname "$0")/../.."
app="$PWD/dist/Gaudio Rack Live.app"
exe="$app/Contents/MacOS/Gaudio Rack Live"
reglages="$HOME/Library/Application Support/Gaudio Rack Live"

# Le numéro de l'appli ouverte (le gardien porte le même nom, avec « --gardien »).
appli() { ps -axo pid=,command= | grep -F "$exe" | grep -v -e --gardien -e grep | awk '{print $1}' | head -1; }
gardien() { ps -axo pid=,command= | grep -F "$exe --gardien" | grep -v grep | awk '{print $1}' | head -1; }
attendre() { for _ in $(seq 1 60); do [ -n "$("$1")" ] && return 0; sleep 0.25; done; return 1; }
rate() {
    echo "RATÉ : $1"
    ps -axo pid,command | grep -F "Rack Live" | grep -v grep
    tail -n 40 "$reglages"/*.log "$reglages"/*.txt 2>/dev/null
    exit 1
}

open -n "$app"
attendre appli || rate "l'appli ne s'ouvre pas"
sleep 5
un=$(appli); [ -n "$un" ] || rate "l'appli s'est refermée"
[ -n "$(gardien)" ] || rate "pas de gardien"
[ $# -gt 0 ] && mkdir -p "$1" && screencapture -x "$1/1-reglages.png"

kill -SEGV "$un"
sleep 1
attendre appli || rate "l'appli ne revient pas après un plantage"
sleep 4
deux=$(appli); [ -n "$deux" ] && [ "$deux" != "$un" ] || rate "l'appli relancée n'est pas restée ouverte"
[ $# -gt 0 ] && screencapture -x "$1/2-console.png"

# Fin demandée par le système : pas un plantage, donc pas de relance.
kill -TERM "$deux"
sleep 4
[ -z "$(appli)" ] || rate "l'appli revient alors qu'on l'a arrêtée"
[ -z "$(gardien)" ] || rate "le gardien est resté"
echo "L'appli s'ouvre, revient après un plantage, et s'arrête quand on le demande."

# Avec quelle carte graphique les captures ont été dessinées (celle des Mac de GitHub est simulée).
RUST_LOG=egui_glow=debug "$exe" > "${TMPDIR:-/tmp}/rack-live-dessin.txt" 2>&1 &
trois=$!
sleep 3
kill -TERM "$trois"
grep -iE -A3 "opengl|renderer" "${TMPDIR:-/tmp}/rack-live-dessin.txt" | head -8
exit 0
