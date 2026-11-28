#!/bin/sh
# Verify the exact unsigned release archive, then serve its assets with its ARM binary.
set -eu
bundle=${1:?Pass the unsigned release archive}
base=${CARGO_TARGET_DIR:-$PWD/target}
work=$(mktemp -d "$base/package-smoke.XXXXXX")
trap 'rm -rf "$work"' EXIT
python3 - "$bundle" "$work" <<'VERIFY'
import hashlib, json, pathlib, sys, tarfile
bundle, root=map(pathlib.Path,sys.argv[1:])
with tarfile.open(bundle) as archive:
    manifest=json.load(archive.extractfile('manifest.json'))
    (root/'manifest.json').write_text(json.dumps(manifest))
    for name, field in [('service','service'),('supervisor','supervisor'),('install.sh','installer'),('ui.tar','ui')]:
        member=archive.getmember(name)
        assert member.isfile() and 0 < member.size <= 10_000_000
        data=archive.extractfile(member).read()
        assert hashlib.sha256(data).hexdigest()==manifest[field+'_sha256'], name
        (root/name).write_bytes(data)
with tarfile.open(root/'ui.tar') as ui:
    for file in ui:
        path=pathlib.PurePosixPath(file.name)
        assert file.isfile() and not path.is_absolute() and '..' not in path.parts
        dest=root/'ui'/path
        dest.parent.mkdir(parents=True,exist_ok=True)
        dest.write_bytes(ui.extractfile(file).read())
assert (root/'ui/index.html').is_file()
print(json.dumps(manifest, sort_keys=True))
VERIFY
chmod +x "$work/service"
mkdir "$work/bin"
ln -s "$base/x86_64-unknown-linux-musl/release/besenrein-sim" "$work/bin/besenrein-sim"
cat > "$work/bin/besenrein-service" <<'WRAPPER'
#!/bin/sh
exec qemu-aarch64-static "$J15_PACKAGED_SERVICE" "$@"
WRAPPER
chmod +x "$work/bin/besenrein-service"
export J15_PACKAGED_SERVICE="$work/service" J15_UI_DIR="$work/ui"
# The QEMU media guard is exercised by the broker smoke test. It may shed the
# full-map HTTP endpoint used by the browser gate when emulator RSS exceeds 23 MB.
python3 scripts/broker-smoke.py "$work/bin" --instrumented --check-ui "$work/ui"
if python3 -c 'import json,sys; sys.exit(json.load(open(sys.argv[1])).get("supervisor_protocol") != 1)' "$work/manifest.json"; then
    python3 scripts/supervisor-package-smoke.py "$work/supervisor"
fi
