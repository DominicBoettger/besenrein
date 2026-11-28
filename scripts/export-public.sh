#!/usr/bin/env bash
# Export only committed regular files. Never copy .git or a working-tree backup.
set -euo pipefail
root=$(git rev-parse --show-toplevel)
destination=$(realpath -m "${1:?Pass a new export directory}")
: "${PRIVATE_DENYLIST:?Set PRIVATE_DENYLIST to a private file outside the repository}"
export PRIVATE_DENYLIST
PRIVATE_DENYLIST=$(realpath "$PRIVATE_DENYLIST")
case "$PRIVATE_DENYLIST" in "$root/"*) echo "Keep the private list outside the source repository" >&2; exit 2;; esac
case "$destination/" in "$root/target/"*) ;; "$root/"*) echo "Use a separate directory or an ignored target directory" >&2; exit 2;; esac
[[ ! -e "$destination" ]] || { echo "Export destination already exists" >&2; exit 1; }
mkdir -p "$(dirname "$destination")"
scratch=$(mktemp -d "$(dirname "$destination")/.public-export.XXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
cd "$root"
python3 - "$scratch" <<'EXPORT'
import importlib.util,os,subprocess,sys
from pathlib import Path
target=Path(sys.argv[1])
spec=importlib.util.spec_from_file_location("audit","scripts/release-audit.py")
audit=importlib.util.module_from_spec(spec)
sys.dont_write_bytecode=True
spec.loader.exec_module(audit)
for entry in filter(None,audit.git("ls-tree","-rz","HEAD").split(b"\0")):
    meta,raw=entry.split(b"\t",1)
    name=os.fsdecode(raw)
    if not audit.public_path(name):continue
    mode,kind,oid=meta.split()
    if mode not in (b"100644",b"100755") or kind!=b"blob":sys.exit("Unexpected nonregular export entry")
    dest=target/name
    dest.parent.mkdir(parents=True,exist_ok=True)
    dest.write_bytes(audit.git("cat-file","blob",oid.decode()))
    dest.chmod(int(mode,8)&0o777)
EXPORT
cd "$scratch"
git init -q --template= --initial-branch=main
git -c core.hooksPath=/dev/null add -f -- .
author_name=${RELEASE_AUTHOR_NAME:-}
author_email=${RELEASE_AUTHOR_EMAIL:-}
[[ -n "$author_name" ]] || author_name='Release snapshot'
[[ -n "$author_email" ]] || author_email='release@example.invalid'
GIT_AUTHOR_NAME=$author_name GIT_COMMITTER_NAME=$author_name \
GIT_AUTHOR_EMAIL=$author_email GIT_COMMITTER_EMAIL=$author_email \
git -c commit.gpgSign=false -c core.hooksPath=/dev/null commit -q -m 'Initial public source snapshot'
python3 scripts/release-audit.py --history
mv -Tn "$scratch" "$destination"
[[ ! -e "$scratch" ]] || { echo "Destination appeared during export" >&2; exit 1; }
echo "$destination"
