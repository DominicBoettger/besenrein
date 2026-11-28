#!/bin/sh
set -eu
base=${CARGO_TARGET_DIR:-$PWD/target}
export TMPDIR="$base/j15-chromium-test"
mkdir -p "$TMPDIR"
assets=${J15_UI_DIR:-$base/j15-ui}
scripts/build-ui.sh "$assets"
(cd ui && npm test)
node crates/api/tests/browser-smoke.mjs "$PWD/ui" "$assets" "$base/x86_64-unknown-linux-musl/release"
