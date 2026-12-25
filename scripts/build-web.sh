#!/bin/sh
# Build the browser demo (WASM, made-up data in memory) into target/web-demo/.
# Needs the wasm32-unknown-unknown target, clang (for SQLite) and wasm-bindgen-cli at the version
# in Cargo.lock. Serve it with any static file server: python3 -m http.server -d target/web-demo
# .github/workflows/pages.yml puts it on the site as demo/; to see it there, link it and serve site/:
#   ln -s ../target/web-demo site/demo && python3 -m http.server -d site
set -eu
cd "$(dirname "$0")/.."
PROFILE="${1:-web}"
OUT=target/web-demo
# SQLite in memory, without files, threads or a C library (crates/track-core/src/wasm.rs has the rest).
export CFLAGS_wasm32_unknown_unknown="-isystem $PWD/web/sqlite-libc/include"
export LIBSQLITE3_FLAGS="-DSQLITE_OS_OTHER=1 -DSQLITE_OMIT_LOCALTIME -DSQLITE_OMIT_LOAD_EXTENSION -DSQLITE_TEMP_STORE=3 -DLONGDOUBLE_TYPE=double -USQLITE_ENABLE_FTS3 -USQLITE_ENABLE_FTS3_PARENTHESIS -USQLITE_ENABLE_FTS5 -USQLITE_ENABLE_RTREE"
cargo build -p track-app --target wasm32-unknown-unknown --profile "$PROFILE"
[ "$PROFILE" = dev ] && DIR=debug || DIR="$PROFILE"
rm -rf target/web-demo
mkdir -p "$OUT"
wasm-bindgen --target web --no-typescript --out-dir "$OUT" "target/wasm32-unknown-unknown/$DIR/track-gpui.wasm"
# Compressed here, since not every server does it for .wasm; web/index.html unpacks it.
gzip -9 -n -f "$OUT/track-gpui_bg.wasm"
BYTES=$(wc -c < "$OUT/track-gpui_bg.wasm.gz" | tr -d ' ')
sed "s/const WASM_BYTES = 0;/const WASM_BYTES = $BYTES;/" web/index.html > "$OUT/index.html"
ls -l "$OUT"
