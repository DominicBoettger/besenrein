#!/bin/sh
set -eu
umask 077
[ "${GITHUB_ACTIONS:-}" != true ] || { echo "Owner workstation required" >&2; exit 1; }
token_uri=''
if [ "${1:-}" = --pkcs11 ]; then
    [ "$#" = 5 ] || { echo "Usage: --pkcs11 TOKEN_URI PUBLIC_KEY STAGE_OR_UNSIGNED_TAR OUTPUT_TAR" >&2; exit 2; }
    token_uri=$2 public_key=$3 stage=$4 output=$5
    case $token_uri in *pin-value*|*pin-source*) echo "Use the token provider PIN prompt" >&2; exit 2;; pkcs11:?*) ;; *) exit 2;; esac
else
    [ "$#" = 3 ] || { echo "Usage: sign-release.sh STAGE_OR_UNSIGNED_TAR OWNER_ED25519_KEY OUTPUT_TAR" >&2; exit 2; }
    stage=$1 key=$2 output=$3
fi
temp=$(mktemp -d "$(dirname -- "$output")/.j15-sign-XXXXXX")
temp=$(cd "$temp" && pwd)
trap 'rm -rf "$temp"' EXIT
if [ -z "$token_uri" ]; then
    public_key=$temp/public.pem
    openssl pkey -in "$key" -pubout -out "$public_key"
fi
# Snapshot only the five regular files accepted by the packager. Do not extract
# names supplied by an archive or sign a staging directory that can change later.
mkdir "$temp/stage"
python3 - "$stage" "$temp/stage" <<'STAGE'
from pathlib import Path
import sys, tarfile

source, dest = map(Path, sys.argv[1:])
limits = {"manifest.json":4096, "service":8000000, "supervisor":8000000, "install.sh":128000, "ui.tar":10000000}
def copy(name, stream, size):
    if not 0 < size <= limits[name]:
        sys.exit("Invalid release member size")
    data = stream.read(size + 1)
    if len(data) != size:
        sys.exit("Release member changed")
    (dest / name).write_bytes(data)

if source.is_dir():
    for name in limits:
        path = source / name
        if path.is_symlink() or not path.is_file():
            sys.exit("Missing regular release member")
        with path.open("rb") as stream:
            copy(name, stream, path.stat().st_size)
else:
    if source.stat().st_size > 28000000:
        sys.exit("Oversized archive")
    with tarfile.open(source, "r:") as archive:
        for name in limits:
            member = archive.next()
            if member is None or member.name != name or not member.isreg():
                sys.exit("Unexpected unsigned archive layout")
            with archive.extractfile(member) as stream:
                copy(name, stream, member.size)
        if archive.next():
            sys.exit("Unexpected unsigned archive member")
for name in ("service", "supervisor", "install.sh"):
    (dest / name).chmod(0o755)
STAGE
stage=$temp/stage
python3 - "$stage" "$public_key" <<'PY'
import hashlib,json,pathlib,re,subprocess,sys
base=pathlib.Path(sys.argv[1])
verification_key=subprocess.check_output(['openssl','pkey','-pubin','-in',sys.argv[2],'-outform','DER'])
if len(verification_key)!=44 or verification_key[:12].hex()!='302a300506032b6570032100':
    sys.exit("Expected an Ed25519 signing key")
installer=(base/"install.sh").read_text()
anchor=re.search(r"^packaged_key_hex='([0-9a-f]{64})'$",installer,re.MULTILINE)
if not anchor or verification_key[-32:].hex()!=anchor[1]:
    sys.exit("Build the supervisor and installer with the matching owner public key before signing")
manifest=json.loads((base/'manifest.json').read_bytes())
channel=manifest.get("channel")
if channel not in ("stable", "beta") or f"packaged_channel='{channel}'" not in installer.splitlines():
    sys.exit("Manifest channel differs from installer")
if type(manifest.get("sequence")) is not int or not 0 < manifest["sequence"] < 2**64:
    sys.exit("Invalid release sequence")
if not re.fullmatch(r"[a-zA-Z0-9._-]{1,64}", manifest.get("version", "")):
    sys.exit("Invalid release version")
for name,field in [('service','service'),('supervisor','supervisor'),('install.sh','installer'),('ui.tar','ui')]:
    with (base/name).open('rb') as stream:
        if hashlib.file_digest(stream,'sha256').hexdigest()!=manifest[field+'_sha256']:
            sys.exit(f"Changed release member: {name}")
PY
if [ -n "$token_uri" ]; then
    openssl pkeyutl -provider default -provider pkcs11 -sign -rawin -inkey "$token_uri" -in "$stage/manifest.json" -out "$temp/manifest.sig"
else
    openssl pkeyutl -sign -rawin -inkey "$key" -in "$stage/manifest.json" -out "$temp/manifest.sig"
fi
openssl pkeyutl -verify -rawin -pubin -inkey "$public_key" -in "$stage/manifest.json" -sigfile "$temp/manifest.sig"
[ "$(wc -c < "$temp/manifest.sig")" -eq 64 ] || { echo "Expected an Ed25519 signature" >&2; exit 1; }
# Tar order is part of the streaming installer contract.
tar --format=ustar --mtime=@0 --owner=0 --group=0 --numeric-owner -cf "$temp/release.tar" -C "$(cd "$stage" && pwd)" manifest.json -C "$temp" manifest.sig -C "$(cd "$stage" && pwd)" service supervisor install.sh ui.tar
mv "$temp/release.tar" "$output"
