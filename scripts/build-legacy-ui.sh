#!/bin/sh
set -eu
root=$(git rev-parse --show-toplevel)
reference=${J15_DIFFERENTIAL_REFERENCE:-$root/reference/valetudo}
pin=78267517d3036258322b6760ba8a9979d197e249
test "$(git -C "$reference" rev-parse HEAD)" = "$pin"
destination=${1:?usage: build-ui.sh OUTPUT_DIRECTORY}
mkdir -p "$destination"
destination=$(cd "$destination" && pwd)
mkdir -p "${CARGO_TARGET_DIR:-/tmp}"
scratch=$(mktemp -d "${CARGO_TARGET_DIR:-/tmp}/ui-build.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
git -C "$reference" archive "$pin" | tar -x -C "$scratch"
cd "$scratch"
npm ci --legacy-peer-deps --no-audit --no-fund
npm run build --workspace=frontend
cp -R frontend/build/. "$destination/"
mkdir -p "$destination/licenses"
cp LICENSE "$destination/licenses/Valetudo.txt"
# Preserve package notices alongside the original output, including bundled fonts.
find node_modules -type f \( -iname 'license*' -o -iname 'notice*' -o -iname 'ofl.txt' -o -iname 'copying*' \) -print0 |
    LC_ALL=C sort -z | tar --mtime=@0 --owner=0 --group=0 --numeric-owner -czf "$destination/licenses/dependencies.tar.gz" --null --files-from=-
cp "$root/NOTICE" "$destination/licenses/NOTICE"
cd "$root"
python3 scripts/rust-notices.py "$destination/licenses/rust-dependencies.tar.gz"
