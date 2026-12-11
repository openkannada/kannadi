#!/bin/sh
# Builds kannadi-wasm with the `pdf` feature, which adds readPdf, into the directory
# given as $1 (default target/pdf-web). A page loads it only when a PDF is opened.
set -eu

root=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:-"$root/target/pdf-web"}

want=$("$root/web/wasm-bindgen-version.sh")
have=$(wasm-bindgen --version 2>/dev/null | awk '{ print $2 }' || true)
if [ "$have" != "$want" ]; then
  echo "wasm-bindgen $want is needed (found '${have:-none}')." >&2
  echo "Install it: cargo install wasm-bindgen-cli --version $want --locked" >&2
  exit 1
fi

cargo build -p kannadi-wasm --features pdf --lib --profile wasm --locked --target wasm32-unknown-unknown \
  --manifest-path "$root/Cargo.toml"
rm -rf "$out"
mkdir -p "$out"
wasm-bindgen --target web --remove-name-section --out-dir "$out" \
  "${CARGO_TARGET_DIR:-$root/target}/wasm32-unknown-unknown/wasm/kannadi_wasm.wasm"
wasm=$(wc -c < "$out/kannadi_wasm_bg.wasm" | tr -d ' ')
echo "Built $out: $wasm bytes of wasm ($(gzip -9 -c "$out/kannadi_wasm_bg.wasm" | wc -c | tr -d ' ') gzipped)"
