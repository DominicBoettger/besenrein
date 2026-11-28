#!/bin/sh
set -eu
project=$(git rev-parse --show-toplevel)
base=${CARGO_TARGET_DIR:-$project/target}
mkdir -p "$base"
scratch=$(mktemp -d "$base/j15-mutations.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
cp -R "$project/Cargo.toml" "$project/Cargo.lock" "$project/crates" "$project/fixtures" "$scratch/"
if [ -d "$project/reference" ]; then ln -s "$project/reference" "$scratch/reference"; fi
cd "$scratch"
# Deterministic mutations of the wire parser and simulator state transitions.
# Keep generated binaries for this isolated copy outside the source directory.
CARGO_TARGET_DIR="$base/mutation-target" cargo mutants --in-place --no-shuffle --timeout 60 -p besenrein-driver-j15 \
    --file crates/driver-j15/src/codec.rs --file crates/driver-j15/src/simulator.rs \
    --output "$base/mutation-results" -- \
    --test '*'

# cargo-mutants cannot rewrite guarded branches inside the Tokio macro.
CARGO_TARGET_DIR="$base/mutation-target" python3 "$project/scripts/actor-mutations.py"
