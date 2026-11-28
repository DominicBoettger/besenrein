#!/bin/sh
set -eu
base=${CARGO_TARGET_DIR:-$PWD/target}
work=$(mktemp -d "$base/qemu-XXXXXX")
trap 'rm -rf "$work"' EXIT
export J15_ARM_SERVICE="$base/aarch64-unknown-linux-musl/release/besenrein-service"
cat > "$work/besenrein-service" <<'RUN'
#!/bin/sh
exec qemu-aarch64-static "$J15_ARM_SERVICE"
RUN
chmod +x "$work/besenrein-service"
# Procfs reports emulator RSS here. The native release smoke enforces the service RSS budget.
python3 scripts/broker-smoke.py "$work" --sim "$base/x86_64-unknown-linux-musl/release/besenrein-sim" --instrumented
