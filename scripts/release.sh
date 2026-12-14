#!/bin/bash
# Publishes the GitHub Release v<version> with the Mac and Windows files together, in one
# `gh release create` (a published release cannot take more assets: immutable releases).
#   1. asks .github/workflows/windows-release.yml to build the Windows zip and installer from HEAD
#   2. meanwhile builds Track.app here (scripts/package.sh) and zips it as Track-<version>.zip
#   3. waits for the Windows build and downloads its artifact windows-<version>
#   4. publishes Track-<version>.zip, Track_<version>.dmg, Track.dmg and the two Windows files
# If the Windows build fails, nothing is published. Publishing triggers .github/workflows/bump-cask.yml,
# which points the Homebrew tap's cask (nemooon/tap/track) at the new zip.
# The DMG is also attached as Track.dmg, a fixed name: the site and README download button points
# at releases/latest/download/Track.dmg.
#   scripts/release.sh [--dry-run] [release-notes.md]
# --dry-run does everything but the publish, and only warns when the release already exists.
set -euo pipefail

cd "$(dirname "$0")/.."

DRY_RUN=0
NOTES_FILE=""
for arg in "$@"; do
  case "$arg" in
    --dry-run) DRY_RUN=1 ;;
    *) NOTES_FILE="$arg" ;;
  esac
done

VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
TAG="v${VERSION}"
OUT="target/package"
ZIP="$OUT/Track-${VERSION}.zip"
DMG="$OUT/Track_${VERSION}.dmg"
STABLE_DMG="$OUT/Track.dmg"
WINDOWS_WORKFLOW="windows-release.yml"

if [[ -n "$(git status --porcelain)" ]]; then
  echo "エラー: 未コミットの変更があります。コミットしてからリリースしてください。" >&2
  exit 1
fi
if [[ -n "$NOTES_FILE" && ! -f "$NOTES_FILE" ]]; then
  echo "エラー: リリースノートが見つかりません: ${NOTES_FILE}" >&2
  exit 1
fi
# A tag already on another commit would be used as is (--target is ignored), and v* tags cannot be
# deleted, so check it before anything else.
REMOTE_TAG_SHA=$(git ls-remote origin "refs/tags/${TAG}^{}" "refs/tags/${TAG}" | sort -k2 | tail -1 | cut -f1)
if [[ -n "$REMOTE_TAG_SHA" && "$REMOTE_TAG_SHA" != "$(git rev-parse HEAD)" ]]; then
  if [[ $DRY_RUN -eq 1 ]]; then
    echo "警告: タグ ${TAG} は別のコミット（${REMOTE_TAG_SHA:0:7}）に既にあります（dry-run なので続けます）。" >&2
  else
    echo "エラー: タグ ${TAG} は別のコミット（${REMOTE_TAG_SHA:0:7}）に既にあります。版を上げてください。" >&2
    exit 1
  fi
fi
if gh release view "$TAG" >/dev/null 2>&1; then
  if [[ $DRY_RUN -eq 1 ]]; then
    echo "警告: GitHub Release ${TAG} は既に存在します（dry-run なので続けます）。" >&2
  else
    echo "エラー: GitHub Release ${TAG} は既に存在します。" >&2
    exit 1
  fi
fi
if [[ "$(git rev-parse HEAD)" != "$(git rev-parse '@{u}' 2>/dev/null)" ]]; then
  echo "エラー: push していないコミットがあります（または追跡ブランチがありません）。" >&2
  exit 1
fi

SHA=$(git rev-parse HEAD)
BRANCH=$(git rev-parse --abbrev-ref HEAD)
TMP=$(mktemp -d)
BODY=""
trap 'rm -rf "$TMP"; [[ -n "$BODY" ]] && rm -f "$BODY"; true' EXIT

# 1. The Windows build, on GitHub Actions. The run is the dispatch made after SINCE on this commit.
SINCE=$(date -u +%Y-%m-%dT%H:%M:%SZ)
gh workflow run "$WINDOWS_WORKFLOW" --ref "$BRANCH" -f ref="$SHA" >/dev/null
RUN_ID=""
for _ in $(seq 30); do
  sleep 2
  RUN_ID=$(gh run list --workflow "$WINDOWS_WORKFLOW" --event workflow_dispatch --limit 10 \
    --json databaseId,createdAt,headSha \
    --jq "[.[] | select(.createdAt >= \"$SINCE\" and .headSha == \"$SHA\")] | first | .databaseId // empty")
  [[ -n "$RUN_ID" ]] && break
done
if [[ -z "$RUN_ID" ]]; then
  echo "エラー: Windows のビルドの実行が見つかりません。何も公開していません。" >&2
  exit 1
fi
RUN_URL=$(gh run view "$RUN_ID" --json url --jq .url)
echo "Windows のビルドを始めました: ${RUN_URL}"

# 2. The Mac build, here.
scripts/package.sh
rm -f "$ZIP"
ditto -c -k --sequesterRsrc --keepParent "$OUT/Track.app" "$ZIP"
cp "$DMG" "$STABLE_DMG"

# 3. Wait for Windows and take its files.
echo "Windows のビルドを待っています…"
if ! gh run watch "$RUN_ID" --exit-status >/dev/null; then
  echo "エラー: Windows のビルドが失敗しました。何も公開していません: ${RUN_URL}" >&2
  exit 1
fi
gh run download "$RUN_ID" -n "windows-${VERSION}" -D "$TMP"
WIN_ZIP="$TMP/Track-${VERSION}-windows-x64.zip"
WIN_SETUP="$TMP/Track-${VERSION}-setup.exe"
for f in "$WIN_ZIP" "$WIN_SETUP"; do
  if [[ ! -f "$f" ]]; then
    echo "エラー: Windows のファイルがありません: $(basename "$f")。何も公開していません。" >&2
    exit 1
  fi
done

ASSETS=("$ZIP" "$DMG" "$STABLE_DMG" "$WIN_ZIP" "$WIN_SETUP")
if [[ $DRY_RUN -eq 1 ]]; then
  ls -l "${ASSETS[@]}"
  echo "dry-run のため公開していません: ${TAG}"
  exit 0
fi

# 4. Publish everything at once. Every release ends with where to read how to install and update.
FOOTER="インストールとアップデートの方法は [README](https://github.com/nemooon/track#インストール) にあります。"
NOTES=(--generate-notes --notes "$FOOTER")
if [[ -n "$NOTES_FILE" ]]; then
  BODY=$(mktemp)
  printf '%s\n\n---\n\n%s\n' "$(cat "$NOTES_FILE")" "$FOOTER" > "$BODY"
  NOTES=(--notes-file "$BODY")
fi
gh release create "$TAG" "${ASSETS[@]}" --target "$SHA" --title "Track ${VERSION}" "${NOTES[@]}"
echo "公開しました: ${TAG}"
