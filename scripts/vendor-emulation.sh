#!/usr/bin/env bash
# shellcheck disable=SC2016,SC2317
# A real guest runs only inside its own read-only root on an isolated loopback.
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd -P)
trust=generated
record_check=false
case ${1:-} in
    --record-check) record_check=true; shift;;
    --untrusted) trust=other; shift;;
    --stub) exec "$repo/scripts/emulation/stub-test.sh";;
    --optional)
        shift
        if [[ -z ${PRIVATE_ROOT:-} || ! -d $PRIVATE_ROOT ]]; then echo "SKIP: no private root available"; exit 0; fi
        set -- "$PRIVATE_ROOT" "${1:?pass static service}"
        ;;
esac
for tool in bwrap qemu-aarch64-static jq curl python3 openssl; do
    command -v "$tool" >/dev/null || { echo "Missing required host tool: $tool" >&2; exit 1; }
done
# Only this trusted controller gets the host toolchain view. Both its children
# below start with a different mount namespace rooted at the private guest.
controller() {
    awk 'NR>2 && $1!="lo:" {exit 1}' /proc/net/dev
    # The controller owns this empty network namespace, so its children may bind the cloud's low ports.
    echo 0 > /proc/sys/net/ipv4/ip_unprivileged_port_start
    local guest=$1 service=$2 repo=$3 trust=$4 record_check=$5 record_ack=$6
    [[ -d $guest && $guest != / && -x $guest/usr/navi/iot_node && -x $service ]]
    case "$guest/" in "$repo/"*) exit 2;; esac
    ulimit -c 0
    work=$(mktemp -d)
    cloud='' client='' peers=''
    cleanup() {
        for pid in "$cloud" "$client" "$peers"; do
            if [[ -n $pid ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
        done
        if [[ -f $work/peers.log ]]; then cat "$work/peers.log"; fi
        if [[ -f $work/cloud.log ]]; then
            awk '/^emu: upload URL returned$/{url=1} /^emu: file PUT accepted$/ && url{pair=1} END{print "Upload negotiation followed by PUT observed:",pair?"yes":"no evidence"}' "$work/cloud.log"
        fi
        rm -rf "$work"
    }
    trap cleanup EXIT
    mkdir -p "$work/cloud/j15" "$work"/clientdata/logs/{iot,app,system,crash,version}
    echo '{}' > "$work/cloud/j15/config.json"
    box=(bwrap --unshare-pid --unshare-ipc --unshare-uts --die-with-parent --new-session --ro-bind "$guest" / --proc /proc --dev /dev --tmpfs /tmp --tmpfs /run --clearenv --cap-drop ALL)
    start_cloud() {
        "${box[@]}" --bind "$work/cloud" /userdata --ro-bind "$service" /tmp/service \
            --setenv J15_HTTP_BIND 127.0.0.1:18080 --setenv J15_ROOT /userdata/j15 --setenv MIDEA_TLS_DIR /userdata/test-tls \
            --setenv J15_RECORD_ACK "$record_ack" --setenv J15_EMULATION_TRACE 1 --setenv J15_HEALTH_FILE /userdata/health.json /tmp/service >>"$work/cloud.log" 2>&1 &
        cloud=$!
    }
    python3 "$repo/scripts/emulation/observe-peers.py" > "$work/peers.log" & peers=$!
    for _ in {1..50}; do grep -q ready "$work/peers.log" && break; sleep 0.05; done
    grep -q ready "$work/peers.log"
    start_cloud
    ca_mounts=()
    if [[ $trust == other ]]; then
        openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 1 -subj /CN=Unrelated-Test-CA \
            -keyout "$work/other.key" -out "$work/other.pem" 2>/dev/null
        for path in /etc/ssl/valetudo/ca.pem /etc/ssl/cacert.pem /etc/ssl/certs/ca-certificates.crt; do
            ca_mounts+=(--ro-bind "$work/other.pem" "$path")
        done
    fi
    "${box[@]}" "${ca_mounts[@]}" --setenv LD_LIBRARY_PATH /lib:/usr/lib --cap-drop ALL --bind "$work/clientdata" /userdata --tmpfs /sys --dir /sys/class/net/wlan0 --tmpfs /oem --dir /oem/slam --dir /oem/midea/wifi --dir /oem/product \
        --ro-bind /dev/null /etc/ssl/valetudo/ca.key \
        --ro-bind "$(command -v qemu-aarch64-static)" /tmp/qemu --chdir /usr/navi /tmp/qemu ./iot_node >/dev/null 2>&1 &
    client=$!
    for phase in first reconnect; do
        ready=false
        for _ in {1..60}; do
            kill -0 "$cloud" || { echo "Cloud exited during $phase"; exit 1; }
            kill -0 "$client" || { status=0; wait "$client" || status=$?; echo "Client exited during $phase: status $status"; exit 1; }
            if [[ $trust == other ]] && curl --noproxy '*' -fsS --max-time 1 http://127.0.0.1:18080/api/v2/system/firmware/diagnostics 2>/dev/null |
                jq -e '.mqttTlsAccepted > 0 or .httpsTlsAccepted > 0' >/dev/null; then
                echo "Handshake succeeded with unrelated guest trust" >&2; exit 1
            fi
            if curl --noproxy '*' -fsS --max-time 1 http://127.0.0.1:18080/api/v2/system/firmware/diagnostics 2>/dev/null |
                jq -e '.mqttTlsAccepted >= 2 and .httpsTlsAccepted >= 1' >/dev/null &&
                jq -e '.firmware == true' "$work/cloud/health.json" >/dev/null 2>&1; then ready=true; break; fi
            sleep 1
        done
        if [[ $trust == other ]]; then echo "No accepted handshake. Certificate rejection versus missing IPC is inconclusive."; exit 3; fi
        [[ $ready == true ]] || { echo "$phase: insufficient handshake or fresh poll evidence"; exit 1; }
        echo "$phase: two MQTT handshakes, HTTPS handshake, fresh poll"
        if [[ $phase == first ]]; then
            kill "$cloud"; wait "$cloud" || true
            rm -f "$work/cloud/health.json"
            start_cloud
        fi
    done
    if [[ $record_check == true ]]; then
        for _ in {1..60}; do
            kill -0 "$client" || { echo "Client exited during record check"; exit 1; }
            if grep -qx 'emu: clean record acknowledged' "$work/cloud.log"; then
                # Observe the same client across multiple ordinary firmware poll intervals.
                for _ in {1..15}; do sleep 1; kill -0 "$client" || { echo "Client exited after acknowledgement"; exit 1; }; done
                jq -e '.firmware == true' "$work/cloud/health.json" >/dev/null
                echo "Record acknowledged; same client alive and firmware fresh after 15 seconds"
                return 0
            fi
            sleep 1
        done
        echo "Inconclusive: no ordinary clean-record POST observed"
        exit 3
    fi
}
if [[ ${1:-} == --check ]]; then
    exec bwrap --unshare-all --die-with-parent --ro-bind / / --proc /proc \
        awk 'NR>2 && $1!="lo:" {exit 1}' /proc/net/dev
fi
case ${J15_RECORD_ACK:-history} in history|numeric-data) ;; *) echo "Unknown record response"; exit 2;; esac
[[ $# == 2 ]] || { echo "Usage: vendor-emulation.sh ROOT STATIC_SERVICE" >&2; exit 2; }
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
bwrap --unshare-all --uid 0 --gid 0 --cap-add CAP_NET_ADMIN --cap-add CAP_SYS_ADMIN --die-with-parent --new-session \
    --ro-bind / / --proc /proc --dev /dev --bind "$scratch" "$scratch" \
    --clearenv --setenv TMPDIR "$scratch" --setenv PATH /usr/local/bin:/usr/bin:/bin \
    /bin/bash -euo pipefail -c "$(declare -f controller); controller \"\$@\"" controller "$(realpath "$1")" "$(realpath "$2")" "$repo" "$trust" "$record_check" "${J15_RECORD_ACK:-history}"
