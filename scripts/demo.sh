#!/bin/sh
set -eu
: "${MQTT_TEST_HOST:=mosquitto}"
export MQTT_TEST_HOST
case $MQTT_TEST_HOST in mosquitto|localhost|127.0.0.1) ;; *) echo "Use the isolated development broker" >&2; exit 2;; esac
export MIDEA_DEMO=1
export MIDEA_MQTT_BIND="${MIDEA_MQTT_BIND:-127.0.0.1:18883}" MIDEA_HTTPS_BIND="${MIDEA_HTTPS_BIND:-127.0.0.1:18443}" J15_HTTP_BIND="${J15_HTTP_BIND:-127.0.0.1:18080}"
outdir=${CARGO_TARGET_DIR:-target}
cargo build --locked -p besenrein-service -p besenrein-driver-j15 --bins
temp=$(mktemp -d)
export MIDEA_EMBEDDED_ROOT="$temp/platform" J15_ROOT="$temp" MIDEA_TLS_DIR="$temp/tls" J15_HEALTH_FILE="$temp/health.json"
if [ -z "${J15_UI_DIR:-}" ]; then
    J15_UI_DIR="$outdir/j15-ui"
    if [ ! -f "$J15_UI_DIR/index.html" ] || [ -n "$(find ui/src ui -maxdepth 1 -type f -newer "$J15_UI_DIR/index.html" -print -quit)" ]; then
        scripts/build-ui.sh "$J15_UI_DIR"
    fi
fi
export J15_UI_DIR
[ -f "$J15_UI_DIR/index.html" ] || { echo "Missing built UI in $J15_UI_DIR" >&2; exit 1; }
service='' simulator=''
cleanup() {
    for pid in "$simulator" "$service"; do
        if [ -n "$pid" ]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
    done
    rm -rf "$temp"
}
trap cleanup EXIT
trap 'exit 0' INT TERM
"$outdir/debug/besenrein-service" & service=$!
"$outdir/debug/besenrein-sim" fixtures/scenarios/driving.json & simulator=$!
echo "Demo at http://$J15_HTTP_BIND using broker $MQTT_TEST_HOST"
wait "$simulator"
