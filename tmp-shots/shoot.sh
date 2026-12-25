#!/bin/bash
# The five pictures of the site, full windows at 2x into shots/ (cropped afterwards).
set -u
here=$(cd "$(dirname "$0")" && pwd); root=$(dirname "$here"); out=$root/shots; mkdir -p "$out"
clang -fobjc-arc -framework Foundation -framework CoreGraphics -o /tmp/vdisplay "$here/vdisplay.m" || exit 1
swiftc -O -o /tmp/ui "$here/ui.swift" || exit 1
defaults write -g AppleLanguages -array ja-JP en-US; defaults write -g AppleLocale ja_JP
defaults write -g NSAutomaticWindowAnimationsEnabled -bool false
/tmp/vdisplay 1920 1200 > "$out/display.log" 2>&1 & vd=$!
sleep 8; cat "$out/display.log"

# The pictures show Friday 25 December 2026, 11:25 in Japan. Put the clock back at the end.
real=$(date +%s); mono=$(python3 -c 'import time; print(int(time.monotonic()))')
sudo systemsetup -setusingnetworktime off >/dev/null 2>&1
restore() { sudo date -u "$(date -u -r $((real + $(python3 -c 'import time; print(int(time.monotonic()))') - mono)) +%m%d%H%M%Y.%S)" >/dev/null; sudo systemsetup -setusingnetworktime on >/dev/null 2>&1; date; }
trap 'restore; kill $vd' EXIT
sudo date -u 122502252026.00

export TZ=Asia/Tokyo LANG=ja_JP.UTF-8 HOME=/tmp/demohome TRACK_DATA_DIR=/tmp/demohome/.track-gpui TRACK_GPUI_APPEARANCE=light
rm -rf "$HOME"; mkdir -p "$TRACK_DATA_DIR"
time python3 "$root/scripts/seed-demo.py" "$HOME" || exit 1
printf '{"aiProvider":"custom-command","aiCommandExecutable":"%s","candidatesEnabled":true,"candidateNaming":true}' "$here/ai.py" > "$TRACK_DATA_DIR/gpui-config.json"

shot() { screencapture -x -o -l"$(/tmp/ui id)" "$out/$1.png"; echo "$1 $(sips -g pixelWidth -g pixelHeight "$out/$1.png" 2>/dev/null | tail -2 | tr -s ' \n' ' ')"; }
start() { # window size, page, zoom
  printf '{"zoom_index":%s}' "$3" > "$TRACK_DATA_DIR/gpui-prototype.json"
  TRACK_GPUI_WINDOW=$1 TRACK_GPUI_PAGE=$2 "$root/target/debug/track-gpui" >> "$out/app.log" 2>&1 & app=$!
  sleep 8; /tmp/ui win; /tmp/ui click 700 10; /tmp/ui out; sleep 12
}
stop() { kill $app; wait $app 2>/dev/null; sleep 1; }

start 1440x900 calendar 1
screencapture -x "$out/screen.png"
shot hero
/tmp/ui click 1020 760; /tmp/ui out; sleep 1.5
for i in 1 2 3 4; do shot name-$i; sleep .3; done
stop
start 1458x639 calendar 0
/tmp/ui scroll 700 400 3000; sleep .5; /tmp/ui scroll 700 400 -590; sleep .5; /tmp/ui move 700 632; sleep .3; /tmp/ui out; sleep 1
shot candidates
/tmp/ui click 1369 69; sleep 1; shot register-popover
/tmp/ui click 1408 153; /tmp/ui move 700 632; sleep .3; /tmp/ui out; sleep 4; shot registered
stop
start 1440x900 reports 1
shot reports
/tmp/ui click ${WEEKLY:-1160 323}; /tmp/ui out; sleep 4; shot weekly
stop
tail -20 "$out/app.log"
