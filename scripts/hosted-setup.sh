#!/usr/bin/env bash
# Provision a disposable GitHub-hosted runner. Never run as part of local offline CI.
set -euo pipefail
mode=${1:?expected checks, deep or release}
[[ ${GITHUB_ACTIONS:-} == true ]] || { echo "Hosted runner setup only" >&2; exit 2; }
case $mode in checks|deep|release) ;; *) exit 2;; esac
sudo apt-get update -qq
sudo apt-get install -y --no-install-recommends python3-venv musl-tools mosquitto mosquitto-clients busybox-static imagemagick shellcheck clang
rustup target add aarch64-unknown-linux-musl x86_64-unknown-linux-musl
cargo fetch --locked
if [[ $mode != release ]]; then
    rustup toolchain install nightly --profile minimal --component llvm-tools-preview
    for tag in 2026.02.0 2026.10.0; do
        dir="$RUNNER_TEMP/valetudo-$tag"
        git clone --quiet --depth 1 --branch "$tag" https://github.com/Hypfer/Valetudo "$dir"
        case $tag in
            2026.02.0) pin=e4c924f1cf68da2753133677cbef42efb6ff0c3f; variable=J15_INSTALLED_REFERENCE ;;
            2026.10.0) pin=78267517d3036258322b6760ba8a9979d197e249; variable=J15_DIFFERENTIAL_REFERENCE ;;
        esac
        test "$(git -C "$dir" rev-parse HEAD)" = "$pin"
        (cd "$dir" && npm ci --ignore-scripts --legacy-peer-deps --omit=dev --workspace=backend --no-audit --no-fund)
        echo "$variable=$dir" >> "$GITHUB_ENV"
    done
fi
if [[ $mode == deep ]]; then
    cargo install --locked cargo-fuzz@0.13.2 cargo-mutants@27.1.0
else
    python3 -m venv "$RUNNER_TEMP/zig-env"
    "$RUNNER_TEMP/zig-env/bin/pip" install 'ziglang==0.17.1'
    ln -s "$RUNNER_TEMP/zig-env/bin/python-zig" "$RUNNER_TEMP/zig-env/bin/zig"
    echo "$RUNNER_TEMP/zig-env/bin" >> "$GITHUB_PATH"
    cargo install --locked just@1.59.0 cargo-zigbuild@0.24.1
fi
if [[ $mode == checks ]]; then
    rustup component add rustfmt clippy
    cargo install --locked cargo-llvm-cov@0.9.2 cargo-deny@0.22.0 cargo-audit@0.23.0
fi
