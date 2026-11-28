#!/bin/sh
set -eu
root=$(git rev-parse --show-toplevel)
output=${1:?usage: build-ui.sh OUTPUT_DIRECTORY}
mkdir -p "$output"
output=$(cd "$output" && pwd)
cd "$root/ui"
npm ci --no-audit --no-fund
npm run build
mkdir -p dist/licenses
cp "$root/LICENSE" dist/licenses/LICENSE
cp "$root/NOTICE" dist/licenses/NOTICE
cp "$root/docs/licenses/Valetudo-Apache-2.0.txt" dist/licenses/Valetudo-Apache-2.0.txt
python3 "$root/scripts/rust-notices.py" dist/licenses/rust-dependencies.tar.gz
node package.mjs "$output"
