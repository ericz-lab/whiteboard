#!/usr/bin/env bash
# Builds the server binary and the web editor, then swaps them into bin/ and dist/ together.
# Everything is built aside first, so a failed build leaves the files of the running service alone.
# Run by `space app deploy` (space.yaml deploy.build) and by hand.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"

# The wasm-bindgen CLI must be the exact version of the wasm-bindgen crate in Cargo.lock.
want=$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/version = |"/, ""); print; exit }' Cargo.lock)
have=$(wasm-bindgen --version 2>/dev/null | awk '{print $2}' || true)
if [[ "$have" != "$want" ]]; then
  echo "wasm-bindgen CLI ${have:-missing}, Cargo.lock wants $want; install it once with:" >&2
  echo "  cargo install wasm-bindgen-cli --version $want --locked" >&2
  exit 1
fi
rustup target list --installed | grep -qx wasm32-unknown-unknown || rustup target add wasm32-unknown-unknown

cargo build --release --locked -p board-server
cargo build --profile wasm-release --locked -p board-web --lib --target wasm32-unknown-unknown

rm -rf dist.new && mkdir -p dist.new/fonts
wasm-bindgen --target web --no-typescript --out-dir dist.new --out-name whiteboard \
  target/wasm32-unknown-unknown/wasm-release/board_web.wasm
if command -v wasm-opt >/dev/null; then
  wasm-opt -O2 --enable-bulk-memory --enable-nontrapping-float-to-int \
    dist.new/whiteboard_bg.wasm -o dist.new/whiteboard_bg.wasm
fi
# A content stamp in the page's URLs, so a new build is never served from a stale cache.
stamp=$(cat dist.new/whiteboard_bg.wasm dist.new/whiteboard.js | cksum | cut -d' ' -f1)
sed "s/__BUILD__/$stamp/g" web/index.html > dist.new/index.html
cp icon.svg dist.new/
cp web/fonts/* dist.new/fonts/

mkdir -p bin
cp target/release/whiteboard-server bin/whiteboard-server.new
rm -rf dist.old
[[ -d dist ]] && mv dist dist.old
mv dist.new dist
mv -f bin/whiteboard-server.new bin/whiteboard-server
rm -rf dist.old
echo "built: bin/whiteboard-server, dist/ ($(du -sh dist | cut -f1), stamp $stamp)"
