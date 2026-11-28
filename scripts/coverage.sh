#!/usr/bin/env bash
set -eu -o pipefail
# Use one instrumentation directory for cargo tests and the external Mosquitto client.
base=${CARGO_TARGET_DIR:-$PWD/target}
mkdir -p "$base"
# A fresh target prevents llvm-cov from including obsolete instrumented objects
# from earlier revisions of this workspace in the same source-line totals.
out=$(mktemp -d "$base/j15-coverage.XXXXXX")
trap 'rm -rf "$out"' EXIT
export CARGO_TARGET_DIR=$out
# Keep counts from the power-cut and handoff tests when SIGKILL or exec skips exit handlers.
export RUSTFLAGS="${RUSTFLAGS:-} -Cllvm-args=-runtime-counter-relocation"
eval "$(cargo +nightly llvm-cov show-env --branch --sh)"
cargo +nightly test --workspace --locked
# Only executables with counters can map a continuous profile. Several empty
# library test harnesses have none. Record the interrupted supervisor workers separately.
export LLVM_PROFILE_FILE="${LLVM_PROFILE_FILE%.profraw}%c.profraw"
cargo +nightly test --locked -p besenrein-supervisor --bin besenrein-supervisor --test control
cargo +nightly test --locked -p besenrein-driver-j15 --lib cloud::soak::daily_replay -- --exact --ignored --test-threads=1
cargo +nightly build --workspace --bins --locked
python3 scripts/broker-smoke.py "$out/debug" --instrumented --restart
J15_INSTALLED_REFERENCE="${J15_INSTALLED_REFERENCE:-$base/valetudo-2026.02.0}" scripts/broker-cutover.sh "$out/debug"
python3 crates/supervisor/tests/installed_handoff.py "$out/debug/besenrein-supervisor"
python3 scripts/service-upload-replay.py "$out/debug" --supervised --cycles 1 --rate 160
cargo +nightly llvm-cov report --json --output-path "$base/coverage-summary.json"
python3 - "$base/coverage-summary.json" <<'PY'
import json,sys
totals=json.load(open(sys.argv[1]))['data'][0]['totals']
lines=totals['lines']['percent']; branches=totals['branches']['percent']
print(f"Lines {lines:.2f}% (required 90%). Branches {branches:.2f}% (required 85%).")
sys.exit(lines < 90 or branches < 85)
PY
