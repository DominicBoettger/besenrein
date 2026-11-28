#!/bin/sh
set -eu
if [ "$#" != 6 ]; then
    echo "Usage: package-release.sh SEQUENCE VERSION stable|beta SERVICE SUPERVISOR OUTPUT_DIR" >&2
    exit 2
fi
sequence=$1 version=$2 channel=$3 service=$4 supervisor=$5 destination=$6
case $sequence in ''|0*|*[!0-9]*) exit 2;; esac
case $version in ''|*[!a-zA-Z0-9._-]*) exit 2;; esac
case $channel in stable|beta) :;; *) exit 2;; esac
project=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
mkdir -p "$destination"
destination=$(cd "$destination" && pwd)
final=$destination/j15-$version-$channel
temp=$(mktemp -d "$destination/.package-XXXXXX")
trap 'rm -rf "$temp"' EXIT
stage=$temp/staging
mkdir "$stage"
cp "$service" "$stage/service"
cp "$supervisor" "$stage/supervisor"
python3 - "$project/install.sh" "$stage/install.sh" "$channel" <<'BOOTSTRAP'
import os,pathlib,re,sys
source,destination,channel=sys.argv[1:]
key=os.environ.get('J15_RELEASE_PUBLIC_KEY_HEX','')
if key and not re.fullmatch(r'[0-9a-fA-F]{64}',key): sys.exit("Invalid production public key")
installer=pathlib.Path(source).read_text()
installer=installer.replace("packaged_key_hex=''","packaged_key_hex='"+key.lower()+"'",1)
installer=installer.replace("packaged_channel='stable'","packaged_channel='"+channel+"'",1)
pathlib.Path(destination).write_text(installer)
BOOTSTRAP
[ -f "${J15_UI_DIR:?Set J15_UI_DIR to the built UI directory}/index.html" ] || exit 1
python3 - "$J15_UI_DIR" "$stage/ui.tar" <<'PYUI'
import pathlib,sys,tarfile
root=pathlib.Path(sys.argv[1])
with tarfile.open(sys.argv[2],'w',format=tarfile.USTAR_FORMAT) as tar:
    for path in sorted(root.rglob('*')):
        if path.is_symlink(): sys.exit("Unexpected UI symlink")
        if path.is_file():
            member=tarfile.TarInfo(path.relative_to(root).as_posix())
            member.size=path.stat().st_size
            with path.open('rb') as stream: tar.addfile(member,stream)
PYUI
chmod 755 "$stage/service" "$stage/supervisor" "$stage/install.sh"
python3 - "$stage" "$sequence" "$version" "$channel" <<'PY'
import hashlib, json, pathlib, sys
base = pathlib.Path(sys.argv[1])
release = dict(zip(('sequence','version','channel'),sys.argv[2:]))
release['sequence'] = int(release['sequence'])
release['supervisor_protocol'] = 1
if not 0 < release['sequence'] < 2**64 or len(release['version']) > 64:
    sys.exit("Invalid release sequence or version")
for name, field, limit in [('service','service',8000000),('supervisor','supervisor',8000000),('install.sh','installer',128000),('ui.tar','ui',10000000)]:
    file = base / name
    if not 0 < file.stat().st_size <= limit:
        sys.exit(f"Release member size outside permitted range: {name}")
    with file.open('rb') as src:
        release[field + '_sha256'] = hashlib.file_digest(src, 'sha256').hexdigest()
(base / 'manifest.json').write_text(json.dumps(release,sort_keys=True,separators=(',',':'))+'\n')
PY
tar --format=ustar --mtime=@0 --owner=0 --group=0 --numeric-owner -C "$stage" -cf "$stage.unsigned.tar" manifest.json service supervisor install.sh ui.tar
if [ -e "$final" ]; then
    cmp "$final/manifest.json" "$stage/manifest.json" || { echo "Version exists with different content" >&2; exit 1; }
    for member in service supervisor install.sh ui.tar; do cmp "$final/$member" "$stage/$member"; done
else
    mv -T "$stage" "$final"
fi
mv "$stage.unsigned.tar" "$final.unsigned.tar"
echo "$final.unsigned.tar"
