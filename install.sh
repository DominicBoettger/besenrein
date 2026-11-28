#!/bin/sh
# BusyBox ash supports the -ef inode comparison used for monitor identity.
# shellcheck disable=SC3013
# Owner-side bootstrap and BusyBox-compatible target operations.
# The validated remote staging path and fixed member names are expanded before SSH.
# shellcheck disable=SC2029
set -eu
umask 077
packaged_key_hex=''
packaged_channel='stable'

die() { echo "$*" >&2; exit 1; }

# Only stop executables under the precise installation path. There may be vendor
# processes with similar names. Linux exe links survive changes to argv[0].
stop_exe() {
    executable=$1
    for link in /proc/[0-9]*/exe; do
        if [ "$(readlink "$link" 2>/dev/null || :)" = "$executable" ]; then
            pid=${link%/exe}; pid=${pid##*/}
            kill "$pid" 2>/dev/null || :
            count=0
            while [ "$(readlink "$link" 2>/dev/null || :)" = "$executable" ]; do
                [ "$count" -lt 10 ] || return 1
                sleep 1
                count=$((count+1))
            done
        fi
    done
}

# Recognize only standalone start commands and the firmware's three-line guard.
render_original() {
    awk -v required="$2" '
        function start(line) {
            return line ~ /^[[:space:]]*(VALETUDO_CONFIG_PATH=\/userdata\/valetudo_config[.]json[[:space:]]+)?\/userdata\/valetudo([[:space:]]+(<[[:space:]]*\/dev\/null|>[[:space:]]*\/dev\/null|2>\&1))*([[:space:]]*\&)?[[:space:]]*$/
        }
        /^[[:space:]]*if[[:space:]]+(\[\[ -f \/userdata\/valetudo \]\]|\[ -f \/userdata\/valetudo \]);[[:space:]]*then[[:space:]]*$/ && !block {block=1; print "# " $0; next}
        start($0) && block!=2 {count++; if (block) block=2; print "# " $0; next}
        block==2 && /^[[:space:]]*fi[[:space:]]*$/ {block=0; print "# " $0; next}
        block {bad=1; exit}
        /^[[:space:]]*(#|$)/ {print; next}
        /valetudo|[^[:space:]a-zA-Z0-9_=.\/-]|^[[:space:]]*(if|then|else|fi|case|while|until|for|do|done)([[:space:]]|$)/ {bad=1; exit}
        {print}
        END {exit (bad || block || count!=required)}
    ' "$1"
}

target() {
    action=$1 prefix=$2 staging=$3
    case $prefix in /) prefix=;; /*) :;; *) die "Target root must be absolute";; esac
    data=$prefix/userdata
    root=$data/j15
    hook=$prefix/oem/_root_postboot.sh
    saved_config=$data/valetudo_config.json
    baseline=$data/valetudo
    if [ "$action" != dry-run ] && [ "${J15_INSTALL_LOCKED:-0}" != 1 ]; then
        if [ "$action" = uninstall ]; then
            [ -d "$root" ] || { echo "Already uninstalled"; return; }
            runner=$root/supervisor
            routine=$root/install.sh
            # Updated releases carry their own verified restore routine.
            if [ -f "$root/current/install.sh" ]; then routine=$root/current/install.sh; fi
        else
            runner=$staging/supervisor
            routine=$staging/install.sh
        fi
        exec "$runner" install-lock "$data" "$routine" "$action" "${prefix:-/}" "$staging"
    fi
    if [ "$action" = uninstall ]; then
        [ -d "$root" ] || { echo "Already uninstalled"; return; }
        restore_install
        return
    fi
    if [ ! -d "$data" ] || [ ! -d "$prefix/oem" ]; then die "Missing writable robot partitions"; fi
    [ -r "$prefix/etc/version.conf" ] || die "Missing firmware identity"
    case $(cat "$prefix/etc/version.conf") in V6.65.529|*_V6.65.529) :;; *) die "Unrecognized firmware";; esac
    if [ -z "$prefix" ]; then [ "$(uname -m)" = aarch64 ] || die "Expected aarch64"; fi
    if [ -e "$baseline" ] || [ -e "$saved_config" ]; then
        if [ ! -x "$baseline" ] || [ ! -r "$saved_config" ] || [ ! -f "$hook" ]; then die "Incomplete existing Valetudo installation"; fi
        # Valetudo stores either the explicit J15 implementation or "auto" (it detects the robot itself).
        # The firmware identity was already verified above; any other explicit robot is rejected.
        awk '/"implementation"[[:space:]]*:/ && (/MideaJ15/ || /"auto"/) { found=1 } END {exit !found}' "$saved_config" || die "Cannot confirm J15 implementation"
    else
        # Fresh rooted systems require the same local fake-cloud redirection as Valetudo.
        if [ "$action" = install ] && [ ! -s "$staging/initial.json" ]; then
            die "A fresh installation requires --config with the owner MQTT configuration"
        fi
        awk '$1=="127.0.13.37" && /mzrobo\.com/ { found=1 } END {exit !found}' "$prefix/etc/hosts" || die "Missing local firmware cloud setup"
    fi
    free_kib=$(df -Pk "$data" | awk 'END {print $4}')
    backup_kib=0
    if [ -f "$baseline" ]; then backup_kib=$(du -k "$baseline" | awk '{print $1}'); fi
    [ "$free_kib" -ge $((backup_kib+48000)) ] || die "Insufficient free space for installation and backup"
    requires_valetudo=0
    if [ -f "$baseline" ]; then requires_valetudo=1; fi
    if [ "$action" = dry-run ]; then
        if [ -f "$hook" ]; then
            sh -n "$hook" || die "Invalid installed boot hook"
            if [ ! -f "$root/backup" ]; then
                render_original "$hook" "$requires_valetudo" >/dev/null || die "Unrecognized original boot hook"
            fi
        fi
        echo "Preflight passed. No installation performed."
        return
    fi
    if [ -f "$root/accepted" ]; then
        echo "Already installed. Use supervisor ctl update for upgrades."
        return
    fi
    if [ -d "$root" ]; then
        # Recover an interrupted initial activation before retrying.
        [ -f "$root/backup" ] || die "Unrecognized installation directory"
        restore_install
    fi
    sequence=$(cat "$staging/sequence")
    case $sequence in ''|0*|*[!0-9]*) die "Invalid release sequence";; esac
    backup=$(mktemp -d "$data/valetudo-backup-$(date +%Y%m%dT%H%M%S)-XXXXXX")
    if [ -f "$hook" ]; then cp -p "$hook" "$backup/postboot"; fi
    if [ -f "$baseline" ]; then cp -p "$baseline" "$backup/valetudo"; cp -p "$saved_config" "$backup/valetudo_config.json"; fi
    prepare=$(mktemp -d "$data/.j15-install-XXXXXX")
    trap 'if [ -d "$prepare" ]; then rm -rf "$prepare"; fi' EXIT
    mkdir -p "$prepare/releases/$sequence"
    printf '%s\n' "$backup" > "$prepare/backup"
    cp "$staging/supervisor" "$prepare/supervisor"
    cp "$staging/service" "$staging/manifest.json" "$staging/ui.tar" "$prepare/releases/$sequence/"
    chmod 700 "$prepare/supervisor" "$prepare/releases/$sequence/service"
    if [ -f "$saved_config" ]; then cp "$saved_config" "$prepare/config.json"; else cp "$staging/initial.json" "$prepare/config.json"; fi
    chmod 600 "$prepare/config.json"
    cp "$staging/install.sh" "$prepare/install.sh"
    if [ -f "$staging/feed.json" ]; then cp "$staging/feed.json" "$prepare/feed.json"; fi
    [ "$("$prepare/supervisor" ctl key)" = "$(cat "$staging/public.hex")" ] || die "Supervisor key differs from trusted release public key"
    "$prepare/supervisor" prepare "$prepare/releases/$sequence"
    J15_ROOT=$prepare "$prepare/releases/$sequence/service" migrate-identity
    ln -s supervisor "$prepare/ctl"
    J15_ROOT=$prepare "$prepare/supervisor" initialize "$sequence"
    sync
    temp_hook=$(mktemp "$prefix/oem/.postboot-XXXXXX")
    trap 'rm -f "$temp_hook"; rm -rf "$prepare"' EXIT
    if [ -f "$hook" ]; then
        cp -p "$hook" "$temp_hook"
        render_original "$hook" "$requires_valetudo" > "$temp_hook" || die "Unrecognized boot hook. Expected one plain Valetudo start or a guarded start."
    else
        printf '#!/bin/sh\n' > "$temp_hook"
    fi
    # After power loss, an unaccepted initial install boots the original hook.
    # shellcheck disable=SC2016
    printf '%s\n' 'if [ -f /userdata/j15/accepted ]; then' '  /userdata/j15/supervisor run </dev/null >/dev/null 2>&1 &' 'elif [ -f /userdata/j15/backup ]; then' '  if [ -x /userdata/valetudo ]; then' '    VALETUDO_CONFIG_PATH=/userdata/valetudo_config.json /userdata/valetudo </dev/null >/dev/null 2>&1 &' '  fi' 'fi' >> "$temp_hook"
    if [ ! -f "$hook" ]; then chmod 755 "$temp_hook"; fi
    sh -n "$temp_hook" || die "Generated boot hook failed target shell syntax check"
    mv "$prepare" "$root"
    sync
    failure=1
    trap 'rm -f "$temp_hook"; if [ "$failure" = 1 ]; then restore_install; fi' EXIT
    mv "$temp_hook" "$hook"
    sync
    if [ -f "$baseline" ]; then stop_exe "$baseline"; fi
    rm -f "$prefix/tmp/j15-health.json"
    J15_ROOT=$root J15_HEALTH_FILE=$prefix/tmp/j15-health.json setsid "$root/supervisor" run </dev/null >/dev/null 2>&1 &
    monitor_pid=$!
    count=0
    until J15_ROOT=$root J15_HEALTH_FILE=$prefix/tmp/j15-health.json "$root/supervisor" ctl status > "$staging/health-summary" 2>/dev/null; do
        kill -0 "$monitor_pid" 2>/dev/null || die "Supervisor exited before healthy startup"
        count=$((count+1))
        [ "$count" -lt 300 ] || die "Initial health check failed"
        sleep 1
    done
    cat "$staging/health-summary"
    : > "$root/accepted"
    sync
    failure=0
    trap - EXIT
    echo "Installed release sequence $sequence. Backup: $backup"
}

stop_monitor() {
    token=$prefix/tmp/j15-supervisor.pid
    if [ -s "$token" ]; then
        read -r pid ticks < "$token"
        case $pid in ''|*[!0-9]*) die "Invalid supervisor PID";; esac
        if [ "/proc/$pid/exe" -ef "$root/supervisor" ] &&
            [ "$(awk '{print $22}' "/proc/$pid/stat" 2>/dev/null || :)" = "$ticks" ]; then
            kill "$pid" 2>/dev/null || :
            count=0
            while [ "/proc/$pid/exe" -ef "$root/supervisor" ]; do
                [ "$count" -lt 10 ] || return 1
                sleep 1
                count=$((count+1))
            done
        fi
    fi
    # Recover a child left alive by an abrupt monitor exit.
    for service in "$root"/releases/*/service; do
        [ ! -f "$service" ] || stop_exe "$service"
    done
}

restore_install() {
    backup=$(cat "$root/backup")
    case $backup in "$data"/valetudo-backup-*) :;; *) die "Invalid backup path";; esac
    [ -d "$backup" ] || die "Backup unavailable"
    # Validate the staged bytes before stopping a healthy installation.
    if [ -f "$backup/postboot" ]; then
        restored=$(mktemp "$prefix/oem/.restore-XXXXXX")
        cp -p "$backup/postboot" "$restored"
        if ! sh -n "$restored"; then rm -f "$restored"; die "Invalid backup boot hook"; fi
    fi
    # The lock helper executes this same binary, so use the monitor's held
    # daemon lock owner identity before terminating the long-running process.
    stop_monitor
    if [ -f "$root/current/supports-discovery-cleanup" ]; then
        J15_ROOT=$root "$root/current/service" clear-extension-discovery ||
            echo "Broker unavailable or discovery cleanup incomplete. Restoring the original installation." >&2
    fi
    # Restore boot first. A power interruption during removal will boot the original.
    if [ -f "$backup/postboot" ]; then
        sync
        mv "$restored" "$hook"
    else
        rm -f "$hook"
    fi
    sync
    # The installer leaves the original binary and original config in place.
    removed=$(mktemp -d "$data/.j15-remove-XXXXXX")
    mv "$root" "$removed/installation"
    sync
    rm -rf "$removed"
    if [ -x "$baseline" ] && [ -z "$prefix" ]; then
        stop_exe "$baseline"
        VALETUDO_CONFIG_PATH=$saved_config setsid "$baseline" </dev/null >/dev/null 2>&1 &
    fi
    echo "Original boot configuration restored."
}

if [ "${1:-}" = --target ]; then shift; target "$@"; exit; fi
action=install
base=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
bundle=${J15_RELEASE_BUNDLE:-}
initial=''
public_key=${J15_RELEASE_PUBLIC_KEY_FILE:-}
feed=${J15_RELEASE_FEED:-}
channel=${J15_RELEASE_CHANNEL:-$packaged_channel}
expected_version=''
if [ "${1:-}" = --verify-bundle ]; then
    [ "$#" = 5 ] || die "Usage: --verify-bundle LOCAL_ARCHIVE PUBLIC_KEY VERSION CHANNEL"
    action=verify
    bundle=$2 public_key=$3 expected_version=$4 channel=$5 feed=''
    if [ ! -f "$bundle" ] || [ ! -r "$public_key" ] || [ -z "$expected_version" ]; then die "Missing verification input"; fi
    set -- local
fi
while [ "$#" -gt 1 ]; do
    case $1 in
        --dry-run) action=dry-run;; --uninstall) action=uninstall;;
        --config) shift; initial=$1;; --bundle) shift; bundle=$1;; --public-key) shift; public_key=$1;;
        *) die "Unknown installer argument";;
    esac
    shift
done
[ "$#" = 1 ] || die "Usage: install.sh [--dry-run|--uninstall] [--bundle FILE_OR_HTTPS_URL] [--public-key PEM] ROBOT"
host=$1
case $host in ''|-*|*[!a-zA-Z0-9.:-]*) die "Invalid robot address";; esac
if [ "$action" = dry-run ] || [ "$action" = uninstall ]; then
    exec ssh "root@$host" sh -s -- --target "$action" / unused < "$0"
fi
bundle=${bundle:-$base/j15-$channel.tar}
if [ -z "$public_key" ] && [ -r "$base/release-public.pem" ]; then public_key=$base/release-public.pem; fi
if [ ! -r "$public_key" ] && [ -z "$packaged_key_hex" ]; then die "Provide the trusted owner Ed25519 public key"; fi
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
if [ -z "$public_key" ]; then
    public_key=$work/owner-public.pem
    python3 - "$packaged_key_hex" "$work/owner.der" <<'PUBKEY'
import pathlib,sys
key=bytes.fromhex(sys.argv[1])
if len(key)!=32: sys.exit("Invalid packaged verification key")
pathlib.Path(sys.argv[2]).write_bytes(bytes.fromhex("302a300506032b6570032100")+key)
PUBKEY
    openssl pkey -pubin -inform DER -in "$work/owner.der" -out "$public_key"
fi
if [ -n "$initial" ]; then
    python3 - "$initial" "$work/initial.json" <<'CONFIG'
import json,pathlib,sys
source=pathlib.Path(sys.argv[1])
if source.stat().st_size > 262144: sys.exit("Configuration too large")
data=source.read_bytes()
if not isinstance(json.loads(data),dict): sys.exit("Expected a JSON configuration object")
pathlib.Path(sys.argv[2]).write_bytes(data)
CONFIG
fi
case $bundle in https://*) feed=${feed:-$bundle}; curl --proto '=https' --proto-redir '=https' --fail --silent --show-error --location --max-filesize 28000000 "$bundle" > "$work/release.tar"; bundle=$work/release.tar;; esac
python3 - "$bundle" "$work" "$public_key" "$channel" "$feed" "$expected_version" <<'PY'
import hashlib,json,pathlib,subprocess,sys,tarfile
src,out,pubkey,channel,feed,expected_version=sys.argv[1:]
out=pathlib.Path(out)
members=[('manifest.json',4096),('manifest.sig',64),('service',8000000),('supervisor',8000000),('install.sh',128000),('ui.tar',10000000)]
if pathlib.Path(src).stat().st_size>28000000: sys.exit("Archive too large")
with tarfile.open(src,mode='r:') as archive:
    for name,limit in members:
        info=archive.next()
        if info is None or info.name!=name or not info.isreg() or not 0<info.size<=limit: sys.exit("Invalid release member")
        data=archive.extractfile(info).read(limit+1)
        if len(data)!=info.size: sys.exit("Invalid release size")
        (out/name).write_bytes(data)
    if archive.next(): sys.exit("Unexpected archive member")
subprocess.run(['openssl','pkeyutl','-verify','-rawin','-pubin','-inkey',pubkey,'-in',str(out/'manifest.json'),'-sigfile',str(out/'manifest.sig')],check=True)
der=subprocess.check_output(['openssl','pkey','-pubin','-in',pubkey,'-outform','DER'])
if len(der)!=44 or der[:12].hex()!='302a300506032b6570032100': sys.exit("Expected an Ed25519 public key")
(out/'public.hex').write_text(der[-32:].hex()+'\n')
doc=json.loads((out/'manifest.json').read_bytes())
if expected_version and doc.get('version') != expected_version: sys.exit("Unexpected release version")
if channel not in ('stable','beta') or doc['channel']!=channel: sys.exit("Unexpected release channel")
seq=doc['sequence']
if type(seq)!=int or not 0<seq<2**64: sys.exit("Invalid release sequence")
for name,field in [('service','service'),('supervisor','supervisor'),('install.sh','installer'),('ui.tar','ui')]:
    if hashlib.sha256((out/name).read_bytes()).hexdigest()!=doc[field+'_sha256']: sys.exit("Digest mismatch")
(out/'sequence').write_text(str(seq)+'\n')
if feed:
    if not feed.startswith('https://'): sys.exit("Update feed requires HTTPS")
    (out/'feed.json').write_text(json.dumps(dict(source=feed,channel=channel)))
PY
[ "$action" != verify ] || exit 0
ssh "root@$host" sh -s -- --target dry-run / unused < "$0"
remote=$(ssh "root@$host" 'umask 077; mktemp -d /userdata/.j15-upload-XXXXXX')
case $remote in /userdata/.j15-upload-??????) :;; *) die "Invalid staging path";; esac
suffix=${remote#/userdata/.j15-upload-}
case $suffix in *[!a-zA-Z0-9]*) die "Invalid staging path";; esac
cleanup() { rm -rf "$work"; ssh "root@$host" "rm -rf '$remote'" || :; }
trap cleanup EXIT
for item in service supervisor sequence manifest.json ui.tar public.hex feed.json install.sh initial.json; do
    [ ! -f "$work/$item" ] || ssh "root@$host" "umask 077; cat > '$remote/$item'" < "$work/$item"
done
ssh "root@$host" "chmod 700 '$remote/supervisor'; sh '$remote/install.sh' --target install / '$remote'"
