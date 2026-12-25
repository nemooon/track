#!/bin/sh
# Builds Track.app and Track.dmg into target/package/ (ad-hoc signed). Releases are built by this script
# on GitHub's Mac runner (.github/workflows/release.yml). The DMG keeps the same name in every release;
# its volume is named "Track <version>".
#   Track.app/Contents/MacOS/track-gpui        the app (built with track-core/real-data: opens ~/.track)
#   Track.app/Contents/MacOS/track-cli         the CLI the AI skills call (runtime.json points here)
#   Track.app/Contents/Resources/TrackAIHelper.app   Apple Intelligence helper (needs the macOS 26 SDK)
#   Track.app/Contents/Resources/THIRD_PARTY_LICENSES.html   licenses of the bundled crates
#                                              (needs cargo-about: cargo install --locked cargo-about --features cli)
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"
VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
OUT="$ROOT/target/package"
APP="$OUT/Track.app"

command -v cargo-about >/dev/null || { echo "cargo-about がありません: cargo install --locked cargo-about --features cli" >&2; exit 1; }
cargo build --release --workspace --features track-core/real-data
scripts/build-ai-helper.sh release
mkdir -p "$OUT"
cargo about generate -c packaging/about.toml --workspace --features track-core/real-data \
  packaging/about.hbs -o "$OUT/THIRD_PARTY_LICENSES.html"

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
sed "s/@VERSION@/$VERSION/g" packaging/Info.plist > "$APP/Contents/Info.plist"
cp target/release/track-gpui target/release/track-cli "$APP/Contents/MacOS/"
cp packaging/icon.icns "$APP/Contents/Resources/icon.icns"
cp -R target/release/TrackAIHelper.app "$APP/Contents/Resources/"
cp "$OUT/THIRD_PARTY_LICENSES.html" "$APP/Contents/Resources/"
codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict "$APP"

DMG="$OUT/Track.dmg"
STAGE="$OUT/dmg"
rm -rf "$STAGE" "$DMG"
mkdir -p "$STAGE"
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
# The window Finder shows when the image is opened: the picture (1x and 2x in one TIFF, for Retina
# displays) and the .DS_Store with the icons' places. The volume name must be the same in both.
VOLUME="Track $VERSION"
mkdir "$STAGE/.background"
tiffutil -cathidpicheck packaging/dmg/background.png packaging/dmg/background@2x.png -out "$STAGE/.background/background.tiff"
python3 scripts/dmg-dsstore.py "$VOLUME" .background/background.tiff "$STAGE/.DS_Store"
# hdiutil now and then fails with "Resource busy", mostly on CI runners; a later attempt succeeds.
attempt=1
until hdiutil create -quiet -volname "$VOLUME" -srcfolder "$STAGE" -ov -fs HFS+ -format UDZO "$DMG"; do
  [ "$attempt" -lt 5 ] || { echo "Track.dmg を作れませんでした（hdiutil が $attempt 回失敗）" >&2; exit 1; }
  attempt=$((attempt + 1))
  sleep 5
done
rm -rf "$STAGE"
echo "$APP"
echo "$DMG"
