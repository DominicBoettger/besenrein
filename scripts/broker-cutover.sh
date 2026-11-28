#!/bin/sh
# Use the installed February MQTT implementation with synthetic J15 inputs.
set -eu
base=${CARGO_TARGET_DIR:-$PWD/target}
checkout=${J15_INSTALLED_REFERENCE:-$base/valetudo-2026.02.0}
pin=e4c924f1cf68da2753133677cbef42efb6ff0c3f
test "$(git -C "$checkout" rev-parse HEAD)" = "$pin"
bins=${1:-$base/x86_64-unknown-linux-musl/release}
python3 scripts/broker-cutover.py "$bins" "$checkout" --prepare-reference
