#!/usr/bin/env bash
# Compare two copies of the same release service against the same native simulator.
set -eu -o pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
cache=${J15_ALLOCATOR_CACHE:-${CARGO_TARGET_DIR:-$repo/target}/allocator-comparison}
mkdir -p "$cache"
cache=$(cd "$cache" && pwd)
work=$(mktemp -d "$cache/source-XXXXXX")
trap 'rm -rf "$work"' EXIT
cp -R "$repo/.cargo" "$repo/crates" "$repo/fixtures" "$repo/Cargo.toml" "$repo/Cargo.lock" "$work"
export CARGO_TARGET_DIR="$cache/build"
target=x86_64-unknown-linux-musl
cd "$work"
cargo zigbuild --locked --release --target "$target" -p besenrein-service -p besenrein-driver-j15 --bins
mkdir "$work/musl" "$work/mimalloc"
cp "$CARGO_TARGET_DIR/$target/release/besenrein-service" "$work/mimalloc/"
cp "$CARGO_TARGET_DIR/$target/release/besenrein-sim" "$work/besenrein-sim"
cargo zigbuild --locked --release --target "$target" -p besenrein-service --no-default-features
cp "$CARGO_TARGET_DIR/$target/release/besenrein-service" "$work/musl/"
cp Cargo.lock "$cache/experimental.lock"
sha256sum "$work/besenrein-sim" | cut -d' ' -f1 > "$cache/simulator.sha256"
for variant in musl mimalloc; do
    stat -c %s "$work/$variant/besenrein-service" > "$cache/$variant.bytes"
    : > "$cache/$variant.jsonl"
done
runs=${J15_ALLOCATOR_RUNS:-3}
seconds=${J15_ALLOCATOR_SECONDS:-60}
test "$runs" -gt 0
for ((i=1; i<=runs; ++i)); do
    # Run sequentially to avoid load from the other allocator. Reverse order on even runs.
    variants=(musl mimalloc)
    if ((i % 2 == 0)); then variants=(mimalloc musl); fi
    for variant in "${variants[@]}"; do
        J15_TEST_PORT_OFFSET=${J15_TEST_PORT_OFFSET:-12000} python3 "$repo/scripts/broker-smoke.py" "$work/$variant" \
            --sim "$work/besenrein-sim" --restart --soak "$seconds" --measure-only >> "$cache/$variant.jsonl"
    done
done
python3 - "$cache" "$seconds" <<'PY'
import json,pathlib,statistics,sys
root=pathlib.Path(sys.argv[1])
report={'architecture':'x86_64-unknown-linux-musl','seconds_before_disconnect':int(sys.argv[2]),
        'simulator_sha256':(root/'simulator.sha256').read_text().strip()}
for name in ('musl','mimalloc'):
    samples=[json.loads(line) for line in (root/(name+'.jsonl')).read_text().splitlines()]
    report[name]={'binary_bytes':int((root/(name+'.bytes')).read_text()),'runs':len(samples),
                  'peak_rss_bytes':[x['rss_peak_bytes'] for x in samples],
                  'median_peak_rss_bytes':statistics.median(x['rss_peak_bytes'] for x in samples),
                  'max_rss_bytes':max(x['rss_peak_bytes'] for x in samples)}
(root/'summary.json').write_text(json.dumps(report,indent=2)+'\n')
print(json.dumps(report,indent=2))
PY
