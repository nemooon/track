#!/bin/sh
# Draws the picture of the disk image's window and renders it: packaging/dmg/background.svg →
# background.png and background@2x.png (scripts/package.sh puts both into Track.dmg). Run after
# changing scripts/dmg-background.py.
set -eu
cd "$(dirname "$0")/.."
work="target/dmg-background"
mkdir -p "$work"
python3 scripts/dmg-background.py packaging/dmg/background.svg
swiftc -O scripts/svg2png.swift -o "$work/svg2png"
"$work/svg2png" packaging/dmg/background.svg packaging/dmg/background.png 640 410
"$work/svg2png" packaging/dmg/background.svg packaging/dmg/background@2x.png 1280 820
echo "packaging/dmg/background.png, packaging/dmg/background@2x.png"
