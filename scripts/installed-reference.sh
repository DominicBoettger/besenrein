#!/bin/sh
set -eu
base=${CARGO_TARGET_DIR:-$PWD/target}
reference=${J15_INSTALLED_REFERENCE:-$base/valetudo-2026.02.0}
if [ ! -d "$reference" ]; then
    mkdir -p "$(dirname "$reference")"
    [ "${CARGO_NET_OFFLINE:-false}" != true ] || { echo "Offline checkout missing: $reference" >&2; exit 1; }
    git clone --quiet --depth 1 --branch 2026.02.0 https://github.com/Hypfer/Valetudo "$reference"
fi
test "$(git -C "$reference" rev-parse HEAD)" = e4c924f1cf68da2753133677cbef42efb6ff0c3f
git -C "$reference" diff --quiet HEAD -- backend/lib
export J15_DIFFERENTIAL_REFERENCE
J15_DIFFERENTIAL_REFERENCE=$(cd "$reference" && pwd)
cargo test --locked -p besenrein-driver-j15 --test contracts -- --exact poll_is_identical_to_valetudo upstream_capabilities_drive_the_rust_simulator
