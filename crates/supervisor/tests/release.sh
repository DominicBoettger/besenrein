#!/bin/sh
# Check interoperability between the packager, OpenSSL signer and bootstrap.
set -eu
project=$(cd "$(dirname "$0")/../../.." && pwd)
workspace=${CARGO_TARGET_DIR:-/cache/target}
mkdir -p "$workspace"
work=$(mktemp -d "$workspace/release-test-XXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir "$work/ui" "$work/bin"
printf 'asset' > "$work/ui/index.html"
printf 'service' > "$work/service"
printf 'supervisor' > "$work/supervisor"
openssl genpkey -algorithm ED25519 -out "$work/test.key"
openssl pkey -in "$work/test.key" -pubout -out "$work/test.pub"
J15_RELEASE_PUBLIC_KEY_HEX=$(openssl pkey -pubin -in "$work/test.pub" -outform DER | tail -c 32 | od -An -tx1 | tr -d '[:space:]')
export J15_RELEASE_PUBLIC_KEY_HEX
J15_UI_DIR=$work/ui "$project/scripts/package-release.sh" 7 1.2.3 stable "$work/service" "$work/supervisor" "$work/out"
"$project/scripts/sign-release.sh" "$work/out/j15-1.2.3-stable" "$work/test.key" "$work/signed.tar"
"$project/scripts/sign-release.sh" "$work/out/j15-1.2.3-stable.unsigned.tar" "$work/test.key" "$work/from-archive.tar"
cmp "$work/from-archive.tar" "$work/signed.tar"
# Reaching the mock SSH client proves host verification succeeded. It never connects.
cat > "$work/bin/ssh" <<'SSH'
#!/bin/sh
touch "$J15_SSH_SENTINEL"
exit 1
SSH
chmod 755 "$work/bin/ssh"
export PATH="$work/bin:$PATH" J15_SSH_SENTINEL="$work/verified"
verify() {
    if "$project/install.sh" --bundle "$1" --public-key "$work/test.pub" mock; then
        echo "Unexpected mock installation" >&2; exit 1
    fi
}
verify "$work/signed.tar"
[ -e "$J15_SSH_SENTINEL" ]
rm "$J15_SSH_SENTINEL"
verify "$work/out/j15-1.2.3-stable.unsigned.tar"
[ ! -e "$J15_SSH_SENTINEL" ]
python3 - "$work/signed.tar" "$work/corrupt.tar" <<'PY'
import pathlib,sys,tarfile
src=pathlib.Path(sys.argv[1])
with tarfile.open(src) as tar:
    offset=tar.getmember('service').offset_data
data=bytearray(src.read_bytes());data[offset]^=1
pathlib.Path(sys.argv[2]).write_bytes(data)
PY
verify "$work/corrupt.tar"
[ ! -e "$J15_SSH_SENTINEL" ]
# All draft operations use this local mock with no credentials or network.
cat > "$work/bin/gh" <<'GH'
#!/bin/sh
set -eu
echo "$2" >> "$J15_GH_LOG"
case "$2" in
    view) echo "$MOCK_DRAFT";;
    upload) test "$(basename "$4")" = j15-stable.tar; cmp "$4" "$EXPECTED_SIGNED";;
    *) exit 1;;
esac
GH
chmod +x "$work/bin/gh"
export J15_GH_LOG="$work/gh-log" MOCK_DRAFT=true EXPECTED_SIGNED="$work/signed.tar"
upload() { "$project/scripts/publish-signed.sh" example/project v1.2.3 "$1" "$2"; }
reject_upload() {
    if upload "$1" "$2"; then echo 'Accepted invalid upload' >&2; exit 1; fi
    [ ! -e "$J15_GH_LOG" ]
}
openssl genpkey -algorithm ED25519 -out "$work/other.key"
openssl pkey -in "$work/other.key" -pubout -out "$work/other.pub"
reject_upload "$work/signed.tar" "$work/other.pub"
reject_upload "$work/corrupt.tar" "$work/test.pub"
reject_upload "$work/out/j15-1.2.3-stable.unsigned.tar" "$work/test.pub"
if "$project/scripts/publish-signed.sh" example/project v1.2.4 "$work/signed.tar" "$work/test.pub"; then exit 1; fi
[ ! -e "$J15_GH_LOG" ]
MOCK_DRAFT=false
if upload "$work/signed.tar" "$work/test.pub"; then exit 1; fi
[ "$(cat "$J15_GH_LOG")" = view ]
rm "$J15_GH_LOG"
MOCK_DRAFT=true
upload "$work/signed.tar" "$work/test.pub"
[ "$(cat "$J15_GH_LOG")" = "$(printf 'view\nupload')" ]
