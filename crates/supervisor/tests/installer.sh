#!/bin/sh
# Run entirely under a temporary filesystem. The fake service reports a canned health result.
set -eu
project=$(cd "$(dirname "$0")/../../.." && pwd)
workspace=${CARGO_TARGET_DIR:-/cache/target}
mkdir -p "$workspace"
work=$(mktemp -d "$workspace/installer-test-XXXXXX")
trap 'rm -rf "$work"' EXIT
target=$work/robot
stage=$work/stage
mkdir -p "$target/oem" "$target/etc" "$target/userdata/ai_models" "$target/tmp" "$stage" "$work/bin"
echo "MIDEA_J15_V6.65.529" > "$target/etc/version.conf"
printf '#!/bin/sh\nexit 0\n' > "$target/userdata/valetudo"
chmod 755 "$target/userdata/valetudo"
echo '{"robot":{"implementation":"MideaJ15MaxUltraValetudoRobot"}}' > "$target/userdata/valetudo_config.json"
echo keep > "$target/userdata/ai_models/model"
cat > "$target/oem/_root_postboot.sh" <<'BOOT'
#!/bin/sh
echo unrelated
VALETUDO_CONFIG_PATH=/userdata/valetudo_config.json /userdata/valetudo >/dev/null 2>&1 &
BOOT
chmod 751 "$target/oem/_root_postboot.sh"
cp "$target/oem/_root_postboot.sh" "$work/original"
cp "$project/install.sh" "$stage"
cat > "$stage/supervisor" <<'SUPERVISOR'
#!/bin/sh
set -eu
case $1 in
    install-lock) shift 2; script=$1; shift; J15_INSTALL_LOCKED=1 exec busybox sh "$script" --target "$@";;
    ctl) case $2 in key) echo 1234;; status) [ ! -e "$J15_ROOT/../reject" ];; esac;;
    prepare) mkdir "$2/ui"; echo html > "$2/ui/index.html";;
    initialize) ln -s "releases/$2" "$J15_ROOT/current"; echo '{}' > "$J15_ROOT/state.json";;
    run) exit 0;;
    *) exit 1;;
esac
SUPERVISOR
chmod 755 "$stage/supervisor"
printf '1234\n' > "$stage/public.hex"
printf '11\n' > "$stage/sequence"
touch "$stage/service" "$stage/ui.tar" "$stage/manifest.json"
# The mock clock advances immediately through each installer retry.
printf '#!/bin/sh\nexit 0\n' > "$work/bin/sleep"
chmod 755 "$work/bin/sleep"
ln -s sleep "$work/bin/sync"
host_stat=$(command -v stat)
printf '#!/bin/sh\ntouch "%s"\nexit 127\n' "$work/stat-called" > "$work/bin/stat"
chmod +x "$work/bin/stat"
printf '#!/bin/sh\nexec busybox ash "$@"\n' > "$work/bin/sh"
chmod +x "$work/bin/sh"
export PATH="$work/bin:$PATH"
invoke() { busybox sh "$project/install.sh" --target "$1" "$target" "$stage"; }
verify_restored() {
    cmp "$target/oem/_root_postboot.sh" "$work/original"
    [ "$( "$host_stat" -c %a "$target/oem/_root_postboot.sh")" = 751 ]
    [ ! -e "$target/userdata/j15" ]
    [ "$(cat "$target/userdata/ai_models/model")" = keep ]
}
invoke dry-run
verify_restored
cp "$target/userdata/valetudo_config.json" "$work/config.original"
# A real Valetudo config is pretty printed and usually has "auto" as the implementation.
printf '{\n  "robot": {\n    "implementation": "auto",\n    "implementationSpecificConfig": {}\n  }\n}\n' > "$target/userdata/valetudo_config.json"
invoke dry-run
verify_restored
printf '{\n  "robot": {\n    "implementation": "RoborockS5ValetudoRobot",\n    "implementationSpecificConfig": {}\n  }\n}\n' > "$target/userdata/valetudo_config.json"
if invoke dry-run; then echo "Foreign robot implementation accepted" >&2; exit 1; fi
verify_restored
cp "$work/config.original" "$target/userdata/valetudo_config.json"
invoke install
[ -f "$target/userdata/j15/accepted" ]
cmp "$target/userdata/valetudo_config.json" "$target/userdata/j15/config.json"
[ "$( "$host_stat" -c %a "$target/userdata/j15/config.json")" = 600 ]
grep -q '^# VALETUDO_CONFIG_PATH' "$target/oem/_root_postboot.sh"
invoke install
invoke uninstall
verify_restored
invoke uninstall
for guard in '[ -f /userdata/valetudo ]' '[[ -f /userdata/valetudo ]]'; do
    printf 'if %s; then\n  VALETUDO_CONFIG_PATH=/userdata/valetudo_config.json /userdata/valetudo > /dev/null 2>&1 &\nfi\n' "$guard" > "$work/original"
    cp "$work/original" "$target/oem/_root_postboot.sh"
    invoke install
    busybox ash -n "$target/oem/_root_postboot.sh"
    [ "$("$host_stat" -c %a "$target/oem/_root_postboot.sh")" = 751 ]
    backup=$(cat "$target/userdata/j15/backup")
    echo "if true; then" > "$backup/postboot"
    if invoke uninstall; then exit 1; fi
    [ -f "$target/userdata/j15/accepted" ]
    cp "$work/original" "$backup/postboot"
    invoke uninstall
    verify_restored
done
sed -i '2a\  echo other' "$target/oem/_root_postboot.sh"
if invoke install; then exit 1; fi
[ ! -e "$target/userdata/j15" ]
cp "$work/original" "$target/oem/_root_postboot.sh"
[ ! -e "$work/stat-called" ]
touch "$target/userdata/reject"
if invoke install; then echo "Unhealthy service was accepted" >&2; exit 1; fi
verify_restored
rm "$target/userdata/reject"
echo "unknown" > "$target/etc/version.conf"
if invoke install; then echo "Unknown firmware accepted" >&2; exit 1; fi
verify_restored
