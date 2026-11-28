#!/bin/bash
set -eu -o pipefail
export CARGO_NET_OFFLINE=true
: "${CARGO_TARGET_DIR:?Set an absolute build directory}"
work=${1:?Supply a directory for the profiles}
mkdir -p "$work"
for level in z s 2; do
  cfg=(--config "profile.release.package.besenrein-driver-j15.opt-level=\"$level\"")
  if [ "$level" = 2 ]; then cfg=(--config "profile.release.package.besenrein-driver-j15.opt-level=2"); fi
  exe=$(cargo test "${cfg[@]}" --locked --release -p besenrein-driver-j15 --lib --no-run --message-format=json | python3 -c 'import sys,json;print(next(x["executable"] for line in sys.stdin if (x:=json.loads(line)).get("executable")))')
  valgrind --tool=callgrind --callgrind-out-file="$work/$level.cg" --log-file="$work/$level.log" "$exe" --exact http::perf_tests::repeated_grid_work --ignored --test-threads=1
  if [ "$level" = z ]; then
    for temperature in warm cold; do
      if [ "$temperature" = cold ]; then export J15_BENCH_COLD_GRID=1; else unset J15_BENCH_COLD_GRID; fi
      valgrind --tool=dhat --dhat-out-file="$work/$temperature.json" --log-file="$work/$temperature.log" "$exe" --exact http::perf_tests::repeated_grid_work --ignored --test-threads=1
    done
    unset J15_BENCH_COLD_GRID
  fi
  cargo zigbuild "${cfg[@]}" --release --locked --target aarch64-unknown-linux-musl -p besenrein-service
  stat -c %s "$CARGO_TARGET_DIR/aarch64-unknown-linux-musl/release/besenrein-service" > "$work/$level.bytes"
  cargo test "${cfg[@]}" --release --locked --target x86_64-unknown-linux-musl -p besenrein-driver-j15 --lib vendor_https_soak -- --ignored --nocapture > "$work/$level.soak"
done

# Isolate the experimental allocator from the production workspace and its lockfile.
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
out=$(cd "$work" && pwd)
cp -R crates fixtures Cargo.lock Cargo.toml "$scratch/"
cd "$scratch"
python3 - <<'PY'
from pathlib import Path
manifest = Path("crates/driver-j15/Cargo.toml")
manifest.write_text(manifest.read_text().replace("[dev-dependencies]", '[dev-dependencies]\nmimalloc="=0.1.52"'))
lib = Path("crates/driver-j15/src/lib.rs")
lib.write_text(lib.read_text().replace("#![forbid(unsafe_code)]", """#![forbid(unsafe_code)]
#[cfg(test)]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;"""))
PY
cargo update --offline -p besenrein-driver-j15
cargo test --release --locked --target x86_64-unknown-linux-musl -p besenrein-driver-j15 --lib vendor_https_soak -- --ignored --nocapture > "$out/mimalloc.soak"
