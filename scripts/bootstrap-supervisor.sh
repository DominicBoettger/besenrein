#!/bin/sh
# BusyBox ash supports the -ef inode comparison used for monitor identity.
# shellcheck disable=SC3013
# Owner-run once on an accepted legacy installation. The digest is taken from
# the manifest verified on the owner's workstation. No release is activated here.
set -eu
umask 077
root=${J15_ROOT:-/userdata/j15}
health=${J15_HEALTH_FILE:-/tmp/j15-health.json}
tmp=${health%/*}
if [ "${1:-}" != --locked ]; then
    [ "$#" = 3 ] || { echo "Usage: bootstrap-supervisor.sh VERIFIED_BINARY SHA256 SEQUENCE" >&2; exit 2; }
    case $1 in /*) :;; *) echo "Use an absolute staged binary path" >&2; exit 2;; esac
    actual=$(sha256sum "$1"); [ "${actual%% *}" = "$2" ]
    exec "$1" bootstrap-lock "$0" "$1" "$2" "$3"
fi
shift
source=$1 digest=$2 sequence=$3
old=$root/supervisor
test -f "$root/accepted"
test "$("$source" ctl key)" = "$("$old" ctl key)"
if protocol=$("$old" ctl protocol 2>/dev/null); then
    [ "$protocol" -le "$("$source" ctl protocol)" ] || { echo "Supervisor protocol downgrade" >&2; exit 1; }
fi
"$source" ctl eligible "$sequence"
next=$(mktemp "$root/.supervisor-bootstrap-XXXXXX")
cp "$source" "$next"; chmod 700 "$next"
actual=$(sha256sum "$next"); [ "${actual%% *}" = "$digest" ]
read -r pid ticks < "$tmp/j15-supervisor.pid"
case $pid in ''|*[!0-9]*) exit 2;; esac
test "/proc/$pid/exe" -ef "$old"
test "$(awk '{print $22}' "/proc/$pid/stat")" = "$ticks"
candidate='' stopped=0 committed=0
cleanup() {
    if [ "$committed" = 0 ] && [ "$stopped" = 1 ]; then
        if [ -n "$candidate" ] && [ "/proc/$candidate/exe" -ef "$next" ]; then
            kill "$candidate" 2>/dev/null || :
            n=0
            while [ "/proc/$candidate/exe" -ef "$next" ] && [ "$n" -lt 5 ]; do
                n=$((n+1)); sleep 1
            done
            if [ "/proc/$candidate/exe" -ef "$next" ]; then kill -KILL "$candidate" 2>/dev/null || :; fi
            wait "$candidate" 2>/dev/null || :
        fi
        setsid "$old" run </dev/null >/dev/null 2>&1 &
    fi
    rm -f "$next"
}
trap cleanup EXIT
trap 'exit 1' HUP TERM INT
"$source" ctl eligible "$sequence"
kill "$pid"; stopped=1
i=0
while [ "/proc/$pid/exe" -ef "$old" ]; do
    i=$((i+1)); [ "$i" -le 15 ]; sleep 1
done
rm -f "$tmp/j15-supervisor-ready.json"
setsid "$next" bootstrap-monitor "$$" </dev/null >/dev/null 2>&1 &
candidate=$!
i=0
until "$next" bootstrap-ready "$candidate" "$sequence" 2>/dev/null; do
    kill -0 "$candidate"; i=$((i+1)); [ "$i" -le 300 ]; sleep 1
done
"$next" ctl eligible "$sequence"
backup=$(mktemp -d "$root/.supervisor-link-XXXXXX")
ln "$old" "$backup/previous"
mv -f "$backup/previous" "$root/supervisor.previous"
rmdir "$backup"
sync
mv -f "$next" "$old"
committed=1
sync
echo "Supervisor healthy on existing release. Apply the verified signed bundle with ctl update."
