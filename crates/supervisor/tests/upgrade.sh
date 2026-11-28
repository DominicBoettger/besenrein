#!/usr/bin/env bash
# Run the production supervisor with two signed simulated releases on a disposable root.
set -eu
workspace=$(cd "$(dirname "$0")/../../.." && pwd)
cd "$workspace"
build=${CARGO_TARGET_DIR:-$workspace/target}
mkdir -p "$build"
build=$(cd "$build" && pwd)
scratch=$(mktemp -d "$build/supervisor-native-test-XXXXXX")
root=$scratch/robot
cleanup() {
    if [ -f "$root/userdata/j15/backup" ]; then
        busybox sh "$workspace/install.sh" --target uninstall "$root" unused || :
    fi
    rm -rf "$scratch"
}
trap cleanup EXIT
mkdir -p "$root"/{etc,oem,tmp,userdata} "$scratch/ui"
echo V6.65.529 > "$root/etc/version.conf"
printf '#!/bin/sh\nexit 0\n' > "$root/userdata/valetudo"
chmod 755 "$root/userdata/valetudo"
printf '%s\n' '{"robot":{"implementation":"MideaJ15MaxUltraValetudoRobot"}}' > "$root/userdata/valetudo_config.json"
printf '#!/bin/sh\nVALETUDO_CONFIG_PATH=/userdata/valetudo_config.json /userdata/valetudo >/dev/null 2>&1 &\n' > "$root/oem/_root_postboot.sh"
cp "$root/oem/_root_postboot.sh" "$scratch/original.postboot"
printf '<html>Test</html>' > "$scratch/ui/index.html"
mkfifo "$root/userdata/block"
cat > "$scratch/service" <<'WORKER'
#!/bin/sh
[ "${1:-}" != migrate-identity ] || exit 0
printf '%s\n' '{"firmware":true,"mqtt":true,"poll":true,"docked":true,"idle":true,"quietUntil":4102444800,"dnd":false}' > "$J15_HEALTH_FILE.next"
mv "$J15_HEALTH_FILE.next" "$J15_HEALTH_FILE"
read -r wait < "$J15_ROOT/../block"
WORKER
chmod +x "$scratch/service"
openssl genpkey -algorithm ED25519 -out "$scratch/test-key"
openssl pkey -in "$scratch/test-key" -pubout -out "$scratch/test-public"
J15_RELEASE_PUBLIC_KEY_HEX=$(openssl pkey -pubin -in "$scratch/test-public" -outform DER | tail -c 32 | od -An -tx1 | tr -d ' \n')
export J15_RELEASE_PUBLIC_KEY_HEX J15_UI_DIR="$scratch/ui" CARGO_TARGET_DIR="$build/supervisor-test-key-build"
cargo build --locked --release -p besenrein-supervisor --quiet
mkdir -p "$root/usr/navi" "$root/proc/123/fd" "$root/userdata/logs/iot"
touch "$root/usr/navi/iot_node"
ln -s "$root/usr/navi/iot_node" "$root/proc/123/exe"
cp "$CARGO_TARGET_DIR/release/besenrein-supervisor" "$scratch/new-supervisor"
# A distinct signed image with identical native monitor behavior.
printf '\0' >> "$scratch/new-supervisor"
cp "$scratch/new-supervisor" "$scratch/bootstrap-supervisor"
printf '\0' >> "$scratch/new-supervisor"
for ver in 1 2 3 4 5; do
    binary=$CARGO_TARGET_DIR/release/besenrein-supervisor
    if [ "$ver" = 2 ]; then binary=$scratch/bootstrap-supervisor; fi
    if [ "$ver" -ge 3 ]; then binary=$scratch/new-supervisor; fi
    scripts/package-release.sh "$ver" "$ver.0" stable "$scratch/service" "$binary" "$scratch/bundles"
    scripts/sign-release.sh "$scratch/bundles/j15-$ver.0-stable" "$scratch/test-key" "$scratch/j15-$ver.tar"
done
stage=$scratch/bundles/j15-1.0-stable
echo 1 > "$stage/sequence"
echo "$J15_RELEASE_PUBLIC_KEY_HEX" > "$stage/public.hex"
busybox sh install.sh --target install "$root" "$stage"
export J15_ROOT=$root/userdata/j15 J15_HEALTH_FILE=$root/tmp/j15-health.json
"$J15_ROOT/ctl" status
cp "$J15_ROOT/state.json" "$scratch/before-bootstrap"
digest=$(sha256sum "$scratch/bootstrap-supervisor")
scripts/bootstrap-supervisor.sh "$scratch/bootstrap-supervisor" "${digest%% *}" 2
cmp "$scratch/before-bootstrap" "$J15_ROOT/state.json"
cmp "$J15_ROOT/supervisor" "$scratch/bootstrap-supervisor"
cp "$root/tmp/j15-supervisor.pid" "$scratch/before-unchanged"
# Change only the UI payload after the manifest was signed.
python3 - "$scratch/j15-2.tar" "$scratch/changed-ui.tar" <<'PYTEST'
import pathlib, sys, tarfile
source, destination = map(pathlib.Path, sys.argv[1:])
data = bytearray(source.read_bytes())
with tarfile.open(source) as bundle:
    data[bundle.getmember("ui.tar").offset_data + 512] ^= 1
destination.write_bytes(data)
PYTEST
if "$J15_ROOT/ctl" update "$scratch/changed-ui.tar" >"$scratch/error" 2>&1; then
    echo "Changed UI archive was accepted" >&2
    exit 1
fi
grep -q 'checksum mismatch' "$scratch/error"
cp -p "$root/oem/_root_postboot.sh" "$scratch/active.postboot"
printf 'if true; then\nfi\n' > "$root/oem/_root_postboot.sh"
if "$J15_ROOT/ctl" update "$scratch/j15-2.tar"; then exit 1; fi
cp -p "$scratch/active.postboot" "$root/oem/_root_postboot.sh"
"$J15_ROOT/ctl" update "$scratch/j15-2.tar"
# Watch atomic renames in the state and tmpfs directories while the real daemon polls its child.
wait_for_release() {
    python3 - "$J15_ROOT" "$J15_HEALTH_FILE" "$1" <<'OBSERVE'
import ctypes,json,os,pathlib,select,subprocess,sys,time
root,health=map(pathlib.Path,sys.argv[1:3])
expected=int(sys.argv[3])
libc=ctypes.CDLL(None,use_errno=True)
fd=libc.inotify_init1(os.O_CLOEXEC|os.O_NONBLOCK)
if fd<0:raise OSError(ctypes.get_errno(),"inotify_init1")
for parent in (root,health.parent):
    if libc.inotify_add_watch(fd,os.fsencode(parent),0x80|0x8)<0:raise OSError(ctypes.get_errno(),"inotify_add_watch")
deadline=time.monotonic()+10
while True:
    status=subprocess.run([root/'ctl','status'],capture_output=True)
    if status.returncode==0:
        data=json.loads(status.stdout)
        if data['sequence']==expected and not data['pending'] and data['update']['installed']==expected:break
    if not select.select([fd],[],[],max(0,deadline-time.monotonic()))[0]:
        print("Status:",status.stdout,status.stderr, file=sys.stderr)
        print("Ledger:",(root/"state.json").read_text(),file=sys.stderr)
        print("Monitor:",(health.parent/"j15-supervisor.log").read_text()[-1000:],file=sys.stderr)
        raise SystemExit(f"Service {expected} failed health validation")
    os.read(fd,16384)
os.close(fd)
OBSERVE
}
wait_for_release 2
echo "Signed sequence 2 passed real monitor probation"
cmp "$scratch/before-unchanged" "$root/tmp/j15-supervisor.pid"
"$J15_ROOT/ctl" update "$scratch/j15-3.tar"
wait_for_release 3
cmp "$scratch/new-supervisor" "$J15_ROOT/supervisor"
cmp "$scratch/bootstrap-supervisor" "$J15_ROOT/supervisor.previous"
cmp "$scratch/active.postboot" "$root/oem/_root_postboot.sh"
"$J15_ROOT/ctl" rollback
wait_for_release 2
cmp "$scratch/bootstrap-supervisor" "$J15_ROOT/supervisor"
"$J15_ROOT/ctl" status
# A fresh service alone cannot accept a supervisor without a present vendor
# client. Kill its coordinator while the real candidate is in probation.
rm "$root/proc/123/exe"
read -r coordinator _ < "$root/tmp/j15-supervisor.pid"
"$J15_ROOT/ctl" update "$scratch/j15-4.tar"
for _ in {1..100}; do
    read -r candidate _ < "$root/tmp/j15-supervisor.pid"
    if [ "$candidate" != "$coordinator" ] && [ "/proc/$candidate/exe" -ef "$J15_ROOT/releases/4/supervisor.target" ]; then break; fi
    sleep 0.1
done
test "$candidate" != "$coordinator"
kill -KILL "$coordinator"
wait_for_release 2
# Repeat with an operator cancellation while the guard is waiting.
"$J15_ROOT/ctl" update "$scratch/j15-5.tar"
for _ in {1..100}; do
    if [ -f "$J15_ROOT/releases/5/supervisor.started" ] && "$J15_ROOT/ctl" status >/dev/null 2>&1; then break; fi
    sleep 0.1
done
test -f "$J15_ROOT/releases/5/supervisor.started"
"$J15_ROOT/ctl" rollback
wait_for_release 2
ln -s "$root/usr/navi/iot_node" "$root/proc/123/exe"
cmp "$scratch/bootstrap-supervisor" "$J15_ROOT/supervisor"
cmp "$scratch/active.postboot" "$root/oem/_root_postboot.sh"
python3 - "$J15_ROOT/state.json" <<'CHECK'
import json,sys
state=json.load(open(sys.argv[1]))
assert state["current"]==2 and state["high_water"]==5 and not state["pending"]
CHECK
busybox sh install.sh --target uninstall "$root" unused
cmp "$root/oem/_root_postboot.sh" "$scratch/original.postboot"
echo "Signed install, update, health confirmation, explicit rollback and uninstall passed"
