#!/usr/bin/env bash
set -u -o pipefail
# Snapshot this runner before executing long checks so an edit cannot change the running gate list.
main() {
out=${CARGO_TARGET_DIR:-$PWD/target}/ci
mkdir -p "$out"
result=0
run() {
    local gate=$1
    shift
    if "$@" >"$out/$gate.log" 2>&1; then
        echo "PASS $gate"
    else
        echo "FAIL $gate (see $out/$gate.log)"
        tail -n 5 "$out/$gate.log"
        result=1
    fi
}
if [[ -z ${J15_DIFFERENTIAL_REFERENCE:-} ]]; then
    if [[ -d $PWD/reference/valetudo ]]; then
        export J15_DIFFERENTIAL_REFERENCE="$PWD/reference/valetudo"
    else
        export J15_DIFFERENTIAL_REFERENCE="${CARGO_TARGET_DIR:-$PWD/target}/valetudo-2026.10.0"
    fi
fi
export PROPTEST_RNG_SEED=529
export J15_TEST_PORT_OFFSET=${J15_TEST_PORT_OFFSET:-3000}
run release-audit python3 scripts/release-audit.py --builtin
run emulation-stub scripts/vendor-emulation.sh --stub
run sbom python3 scripts/sbom.py "$out/inventory"
run format cargo fmt --all --check
run lint cargo clippy --locked --workspace --all-targets -- -D warnings
run test cargo test --locked --workspace
run installed-reference scripts/installed-reference.sh
run parity python3 scripts/parity-gate.py "$out/test.log"
run installer busybox sh crates/supervisor/tests/installer.sh
run signing busybox sh crates/supervisor/tests/release.sh
run upgrade crates/supervisor/tests/upgrade.sh
run shellcheck shellcheck install.sh scripts/build-private-root.sh scripts/emulation/stub-test.sh scripts/{package-smoke,vendor-emulation,build-legacy-ui,demo,arm-smoke,broker-cutover,build-ui,installed-reference,package-release,sign-release,publish-signed,hosted-setup,mutation-gate,coverage,ci}.sh
run arm64 cargo zigbuild --locked --release --target aarch64-unknown-linux-musl -p besenrein-service -p besenrein-supervisor
run native cargo zigbuild --locked --release --workspace --target x86_64-unknown-linux-musl
base=${CARGO_TARGET_DIR:-$PWD/target}
run size python3 -c 'import os,sys; sizes=[os.path.getsize(p) for p in sys.argv[1:]]; print(sizes); sys.exit(any(s>8000000 for s in sizes))' "$base/aarch64-unknown-linux-musl/release"/besenrein-{service,supervisor}
run monitor python3 scripts/supervisor-budget.py "$base/x86_64-unknown-linux-musl/release/besenrein-supervisor"
run broker python3 scripts/broker-smoke.py "$base/x86_64-unknown-linux-musl/release" --map "$out/map.zlib" --soak 60
run browser-load python3 scripts/ui-load.py "$base/x86_64-unknown-linux-musl/release"
run camera scripts/camera-gate.sh "$out/map.zlib"
run reconnect python3 scripts/broker-smoke.py "$base/x86_64-unknown-linux-musl/release" --restart
run broker-cutover scripts/broker-cutover.sh
run qemu scripts/arm-smoke.sh
run browser scripts/browser-gate.sh
run workflow-schema node scripts/check-workflows.mjs
run visual node scripts/visual-boards.mjs "$PWD/ui" "$base/j15-ui" "$out/visual"
run soak cargo test --locked -p besenrein-driver-j15 --release --target x86_64-unknown-linux-musl --lib cloud::soak::multi_day_replay -- --exact --ignored --nocapture --test-threads=1
run vendor-https-soak cargo test --locked -p besenrein-driver-j15 --release --target x86_64-unknown-linux-musl --lib http::perf_tests::vendor_https_soak -- --exact --ignored --nocapture --test-threads=1
run service-upload-soak python3 scripts/service-upload-replay.py "$base/x86_64-unknown-linux-musl/release" --rate 950 --cycles 60 --check --supervised
run coverage scripts/coverage.sh
if [[ ${CARGO_NET_OFFLINE:-false} == true ]]; then
    run licenses cargo deny --offline check
    run audit cargo audit --no-fetch
else
    run licenses cargo deny check
    run audit cargo audit
fi
run fuzz crates/driver-j15/fuzz/run.sh
run mutants scripts/mutation-gate.sh
return "$result"
}
main "$@"
