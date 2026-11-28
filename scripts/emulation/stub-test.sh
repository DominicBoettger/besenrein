#!/usr/bin/env bash
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
scratch=${EMU_TEST_TMP:-${CARGO_TARGET_DIR:-/var/tmp}}
case "$(realpath -m "$scratch")/" in "$root/"*) scratch=/var/tmp;; esac
work=$(mktemp -d "$scratch/j15-peer.XXXXXX")
peer=''
client=''
cleanup() {
    for pid in "$peer" "$client"; do
        if [[ -n $pid ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
    done
    rm -rf "$work"
}
trap cleanup EXIT
mkdir -p "$work/input/usr/navi"
cd "$root"
rustc --target aarch64-unknown-linux-musl -C linker=rust-lld scripts/emulation/peers.rs -o "$work/input/usr/navi/iot_node"
rustc scripts/emulation/peers.rs -o "$work/mock"
scripts/build-private-root.sh "$work/input" "$work/guest"
openssl verify -CAfile "$work/guest/etc/ssl/cacert.pem" "$work/guest/etc/ssl/valetudo/ca.pem"
python3 scripts/emulation/test-trust.py "$work/guest"
mkdir "$work/input/lib"
ln -s /etc/passwd "$work/input/lib/escape.so"
if scripts/build-private-root.sh "$work/input" "$work/invalid"; then exit 1; fi
test ! -e "$work/invalid"
for port in ${EMU_TEST_PORTS:-12108 12127 12128} ; do
    profile=idle-docked,clean-start,clean-end,silence,restart
    : > "$work/ready"
    "$work/mock" peer "$port" "$profile" > "$work/ready" & peer=$!
    for _ in {1..100}; do grep -q ready "$work/ready" && break; sleep 0.02; done
    grep -q ready "$work/ready"
    timeout 7 qemu-aarch64-static -L "$work/guest" "$work/guest/usr/navi/iot_node" stub "$port" "$profile,idle-docked" & client=$!
    if ! timeout 6 tail --pid="$peer" -f /dev/null; then exit 1; fi
    wait "$peer"
    "$work/mock" peer "$port" idle-docked & peer=$!
    wait "$client"
    client=''
    wait "$peer"
    peer=''
    echo "$port: same ARM guest recovered after peer restart"
done

# The manager must connect to the ARM guest, even when the guest starts later.
python3 "$root/scripts/emulation/observe-peers.py" > "$work/topology" & peer=$!
for _ in {1..100}; do grep -q ready "$work/topology" && break; sleep 0.02; done
grep -q ready "$work/topology"
timeout 5 qemu-aarch64-static -L "$work/guest" "$work/guest/usr/navi/iot_node" guest-listener 12109
python3 - <<'CONNECT'
import socket
for port in (12108, 12127, 12128):
    with socket.create_connection(("127.0.0.1", port), timeout=2) as conn:
        conn.sendall(b"fixture")
CONNECT
for _ in {1..100}; do [[ $(grep -c 'guest sent data' "$work/topology") == 4 ]] && break; sleep 0.02; done
[[ $(grep -c 'guest sent data' "$work/topology") == 4 ]]
kill "$peer"; wait "$peer" || true
peer=''
echo 'Topology passed: manager connects to ARM listener on 12109; three mock listeners accept'
# An AArch64 shared object with an unresolved guest dependency.
rm "$work/input/lib/escape.so"
echo 'int external(void) { return 1; }' > "$work/lib.c"
clang --target=aarch64-linux-gnu -fuse-ld=lld -nostdlib -shared "$work/lib.c" -o "$work/libmissing.so"
clang --target=aarch64-linux-gnu -fuse-ld=lld -nostdlib -shared "$work/lib.c" -L"$work" -Wl,--no-as-needed -lmissing -o "$work/input/lib/libexample.so"
if scripts/build-private-root.sh "$work/input" "$work/invalid"; then exit 1; fi
test ! -e "$work/invalid"
rm "$work/input/lib/libexample.so"
echo 'void _start(void) {}' > "$work/main.c"
clang --target=aarch64-linux-gnu -fuse-ld=lld -nostdlib -pie -Wl,--dynamic-linker=/lib/ld-linux-aarch64.so.1 "$work/main.c" -o "$work/input/usr/navi/iot_node"
if scripts/build-private-root.sh "$work/input" "$work/invalid"; then exit 1; fi
test ! -e "$work/invalid"
