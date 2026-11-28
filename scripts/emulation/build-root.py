"""Assemble a private guest from staged ELF inputs, never from device configuration."""
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

repo = Path(__file__).resolve().parents[2]
if len(sys.argv) != 3:
    sys.exit("Usage: build-private-root.sh INPUT_VENDOR_DIR NEW_OUTPUT_ROOT")
source, dest = (Path(arg).resolve() for arg in sys.argv[1:])
if any(p.is_relative_to(repo) or repo.is_relative_to(p) for p in (source, dest)):
    sys.exit("Use private directories outside the checkout")
if not source.is_dir() or dest.exists() or (dest.is_relative_to(source) and dest != source / "guest-root") or source.is_relative_to(dest):
    sys.exit("Expected separate private input and new output")
os.umask(0o077)


library_name = re.compile(r"[\w+.-]+\.so(?:\.[\w.-]+)?")


def staged(path):
    # Resolve only library links, including guest-absolute loader symlinks.
    for _ in range(32):
        if path.parent.resolve() != path.parent or not path.is_relative_to(source):
            sys.exit("Indirect or external vendor directory")
        if not path.is_symlink():
            return path
        target = Path(os.readlink(path))
        path = Path(os.path.normpath(source / target.relative_to("/") if target.is_absolute() else path.parent / target))
        if path.parent not in (source / "lib", source / "usr/lib") or not library_name.fullmatch(path.name):
            sys.exit("Library symlink leaves approved directories")
    sys.exit("Library symlink loop")


with tempfile.TemporaryDirectory(dir=dest.parent) as temp:
    root = Path(temp) / "root"
    root.mkdir()
    pending = [Path("usr/navi/iot_node")]
    for directory in ("lib", "usr/lib"):
        folder = source / directory
        if folder.resolve() != folder:
            sys.exit("Indirect library directory")
        pending.extend(p.relative_to(source) for p in folder.glob("*.so*")
                       if library_name.fullmatch(p.name))
    for rel in pending:
        path = staged(source / rel)
        if not path.is_file():
            sys.exit(f"Missing staged ELF: {rel}")
        info = subprocess.check_output(["readelf", "-hldW", path], text=True, env={**os.environ, "LC_ALL":"C"})
        if not re.search(r"Machine:\s+AArch64", info):
            sys.exit(f"Expected AArch64 ELF: {rel}")
        for dep in re.findall(r"\(NEEDED\).*?\[([^]]+)\]", info):
            if not any(Path(d) / dep in pending for d in ("lib", "usr/lib")):
                sys.exit(f"Missing library: {dep}")
        for loader in re.findall(r"Requesting program interpreter: ([^]]+)\]", info):
            if not loader.startswith("/") or Path(loader[1:]) not in pending:
                sys.exit(f"Missing interpreter: {loader}")
        out = root / rel
        out.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, out)
        out.chmod(0o700)
    for directory in ("etc/ssl/valetudo", "etc/ssl/certs", "dev", "proc", "run", "tmp", "userdata", "sys", "oem"):
        (root / directory).mkdir(parents=True, exist_ok=True)
    aliases = os.environ.get("EMU_CLOUD_NAMES", "euprod.mzrobo.com mqtt-eu-prod.mzrobo.com device-eu.mzrobo.com").split()
    if not aliases or not all(re.fullmatch(r"[a-zA-Z0-9.-]{1,253}", a) for a in aliases):
        sys.exit("Expected space-separated cloud DNS aliases")
    (root/"etc/hosts").write_text("127.0.0.1 localhost\n127.0.13.37 " + " ".join(aliases) + "\n")
    (root/"etc/nsswitch.conf").write_text("hosts: files\n")
    (root/"usr/navi/config.ini").write_text("[device]\nid=synthetic-j15\n")
    (root/"usr/navi/device-id").write_text("synthetic-j15\n")
    ca = root / "etc/ssl/valetudo"
    subprocess.run(["openssl","req","-x509","-newkey","ec","-pkeyopt","ec_paramgen_curve:P-256",
                    "-nodes","-days","30","-subj","/CN=Synthetic emulation CA",
                    "-addext","basicConstraints=critical,CA:TRUE","-keyout",ca/"ca.key","-out",ca/"ca.pem"],check=True)
    for bundle in ("etc/ssl/cacert.pem","etc/ssl/certs/ca-certificates.crt"):
        shutil.copyfile(ca/"ca.pem",root/bundle)
    subprocess.run(["mv","-Tn",root,dest],check=True)
    if root.exists():
        sys.exit("Destination appeared during build")
