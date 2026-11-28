#!/bin/sh
set -eu
cd "$(dirname "$0")"
out=${CARGO_TARGET_DIR:-/tmp/midea-fuzz}
mkdir -p "$out/fuzz-feedback/frame" "$out/fuzz-feedback/map" "$out/fuzz-artifacts"
for parser in frame map; do
    cargo +nightly fuzz run --dev --target-dir "$out/fuzz-build" "$parser" "$out/fuzz-feedback/$parser" "corpus/$parser" -- -seed=529 -max_len=4096 "-runs=${FUZZ_RUNS:-20000}" "-artifact_prefix=$out/fuzz-artifacts/"
done
