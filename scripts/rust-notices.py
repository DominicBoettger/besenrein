"""Collect redistribution notices for the locked Linux release dependencies."""
import io
import json
from pathlib import Path
import subprocess
import sys
import tarfile
import gzip

TARGET = "aarch64-unknown-linux-musl"
metadata = json.loads(subprocess.check_output([
    "cargo", "metadata", "--locked", "--filter-platform", TARGET, "--format-version", "1"
]))
names = subprocess.check_output([
    "cargo", "tree", "--locked", "-p", "besenrein-service", "-p", "besenrein-supervisor",
    "--target", TARGET, "--edges", "normal", "--prefix", "none", "--format", "{p}",
], text=True).splitlines()
versions = {tuple(line.split()[:2]) for line in names}
with open(sys.argv[1], "wb") as output, gzip.GzipFile(fileobj=output, mode="wb", mtime=0, filename="") as gz, tarfile.open(fileobj=gz, mode="w|") as archive:
    def append(name, data):
        info = tarfile.TarInfo(name)
        info.size = len(data)
        archive.addfile(info, io.BytesIO(data))

    for package in sorted(metadata["packages"], key=lambda p: (p["name"], p["version"])):
        name, version = package["name"], package["version"]
        if package["source"] is None or (name, "v" + version) not in versions:
            continue
        root = Path(package["manifest_path"]).parent
        prefix = name + "-" + version + "/"
        append(prefix + "origin.json", json.dumps({key: package[key] for key in
               ("name","version","authors","license","repository")}, indent=2).encode())
        found=False
        for path in sorted(root.rglob("*")):
            if path.is_file() and (path.name.upper().startswith(("LICENSE","COPYING","NOTICE","COPYRIGHT")) or path.name == package.get("license_file")):
                append(prefix + path.relative_to(root).as_posix(), path.read_bytes())
                found=True
        if not found:
            # These packages declare Apache 2.0 but omit its text from their crates.io archive.
            if (name,version) not in {("mqttbytes","0.6.0"),("battalion-rumqttc","0.27.0"),("asn1-rs-impl","0.2.0")} or "Apache-2.0" not in package["license"]:
                sys.exit("Missing redistribution notice for "+name+" "+version)
            append(prefix+"LICENSE-APACHE",(Path(__file__).resolve().parents[1]/"LICENSE").read_bytes())
