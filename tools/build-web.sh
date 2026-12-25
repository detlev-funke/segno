#!/usr/bin/env bash
# Builds the web page into dist/: static files, the recognition as WASM and the synthetic pages as examples.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --profile web -p omr-wasm -p omr-pdf --target wasm32-unknown-unknown
rm -rf dist
mkdir -p dist/examples
cp web/* dist/
sed -i "s/Development version\./Version $(tools/version.sh)./" dist/index.html
grep -q "Version $(tools/version.sh)\." dist/index.html
cp target/wasm32-unknown-unknown/web/omr_{wasm,pdf}.wasm dist/
# Verovio engraves the result in the browser.
[ -d tools/testdata/node_modules/verovio ] || (cd tools/testdata && npm ci)
mkdir dist/verovio
cp tools/testdata/node_modules/verovio/dist/verovio{,-module}.mjs dist/verovio/
# Listed one by one: only these generated pages may be published.
for page in melody rhythm lyrics chords piano ledger trio slurs graces marks ornaments duet-1 duet-2; do
  cp "testdata/fixtures/$page.png" dist/examples/
done
cargo run --release -q -p omr-testkit --example distort -- rhythm photo dist/examples/rhythm-photo.jpg
du -sh dist
