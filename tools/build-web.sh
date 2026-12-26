#!/usr/bin/env bash
# Builds dist/: the library with the recognition as WASM, which is also an npm package, and the page of the app with the
# synthetic pages as examples.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --profile web -p omr-wasm -p omr-pdf --target wasm32-unknown-unknown
rm -rf dist
mkdir -p dist/examples
cp web/* LICENSE crates/omr-core/src/letters.LICENSE dist/
cp docs/EMBEDDING.md dist/README.md
cp docs/HOWTO-AGENTS.md dist/
sed -i "s/Development version\./Version $(tools/version.sh)./" dist/template.js
grep -q "Version $(tools/version.sh)\." dist/template.js
sed -i "s/0\.0\.0-development/$(tools/version.sh)/" dist/package.json
grep -q "\"version\": \"$(tools/version.sh)\"" dist/package.json
cp target/wasm32-unknown-unknown/web/omr_{wasm,pdf}.wasm dist/
# Verovio engraves the result in the browser.
[ -d tools/testdata/node_modules/verovio ] || (cd tools/testdata && npm ci)
mkdir dist/verovio
cp tools/testdata/node_modules/verovio/dist/verovio{,-module}.mjs dist/verovio/
# Listed one by one: only these generated pages may be published.
for page in melody rhythm lyrics songsheet chords piano ledger trio slurs graces marks fingers ornaments sonata duet-1 duet-2; do
  cp "testdata/fixtures/$page.png" dist/examples/
done
cargo run --release -q -p omr-testkit --example distort -- rhythm photo dist/examples/rhythm-photo.jpg
du -sh dist
