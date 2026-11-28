"""Exercise monitor handoff from a pre-staged ledger, using native binaries and a synthetic root."""
import contextlib
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time


def write(path, value):
    scratch = path.with_suffix(".next")
    scratch.write_text(json.dumps(value))
    scratch.replace(path)


def until(check, description):
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        if check():
            return
        time.sleep(0.05)
    raise AssertionError(description)


@contextlib.contextmanager
def monitor(binary, args, env):
    proc = subprocess.Popen([binary, *args], env=env, start_new_session=True)
    try:
        yield proc
    finally:
        # A promoted trial inherits the process group from its coordinator.
        with contextlib.suppress(ProcessLookupError):
            os.killpg(proc.pid, signal.SIGTERM)
        proc.wait(timeout=5)
        deadline = time.monotonic() + 3
        while time.monotonic() < deadline:
            try:
                os.killpg(proc.pid, 0)
            except ProcessLookupError:
                break
            time.sleep(0.05)
        with contextlib.suppress(ProcessLookupError):
            os.killpg(proc.pid, signal.SIGKILL)


def check(binary, base):
    root = base / "userdata/j15"
    health = base / "tmp/health"
    installed = root / "supervisor"
    env = dict(os.environ, J15_ROOT=str(root), J15_HEALTH_FILE=str(health))
    for folder in (root, health.parent, base / "usr/navi", base / "proc/123/fd",
                   base / "userdata/logs/iot", base / "oem"):
        folder.mkdir(parents=True)
    vendor = base / "usr/navi/iot_node"
    vendor.touch()
    (base / "proc/123/exe").symlink_to(vendor)
    (base / "oem/_root_postboot.sh").write_text("#!/bin/sh\n")
    shutil.copy(binary, installed)
    worker = base / "worker"
    sample = dict(firmware=True, mqtt=True, poll=True, idle=True, docked=True,
                  dnd=False, quietUntil=4102444800)
    worker.write_text("#!/bin/sh\nprintf '%s\\n' '" + json.dumps(sample)
                      + "' > \"$J15_HEALTH_FILE.next\"\nmv \"$J15_HEALTH_FILE.next\" \"$J15_HEALTH_FILE\"\nexec sleep 60\n")
    worker.chmod(0o700)
    old = root / "releases/14"
    old.mkdir(parents=True)
    (old / "service").symlink_to(worker)
    ledger = root / "state.json"
    ready = health.with_name("j15-supervisor-ready.json")
    confirmed = dict(current=14, previous=None, pending=False, high_water=14)
    write(ledger, confirmed)

    def command(*args):
        return subprocess.run([installed, *args], env=env, capture_output=True, timeout=4)

    candidate = base / "bootstrap"
    shutil.copy(binary, candidate)
    with monitor(candidate, ["bootstrap-monitor", str(os.getpid())], env) as proc:
        until(ready.exists, "bootstrap failed to observe the synthetic vendor process")
        assert command("bootstrap-ready", str(proc.pid), "15").returncode == 0
        assert command("bootstrap-ready", str(proc.pid), "14").returncode != 0
        assert command("bootstrap-ready", "1", "15").returncode != 0
        assert command("ctl", "eligible", "15").returncode == 0
        assert command("ctl", "eligible", "14").returncode != 0
        os.replace(candidate, installed)
        assert json.loads(ledger.read_text()) == confirmed

    # Model an interrupted launch after the updater has validated and staged both binaries.
    new = root / "releases/15"
    new.mkdir()
    (new / "service").symlink_to(worker)
    os.link(installed, old / "supervisor.target")
    os.link(installed, new / "supervisor.rollback")
    shutil.copy(binary, new / "supervisor.target")
    manifest = dict(sequence=15, version="0.1.14", channel="beta", supervisor_protocol=1,
                    service_sha256="", supervisor_sha256="", installer_sha256="", ui_sha256="")
    write(new / "manifest.json", manifest)
    write(ledger, dict(current=15, previous=14, pending=True, high_water=15))
    write(health, sample)
    with monitor(installed, ["run"], env) as proc:
        until(lambda: not json.loads(ledger.read_text())["pending"], "trial did not finish")
        assert proc.wait(timeout=4) == 0
        assert installed.samefile(new / "supervisor.target")
        assert (root / "supervisor.previous").samefile(old / "supervisor.target")
        assert json.loads(ledger.read_text())["current"] == 15
        assert command("ctl", "rollback").returncode == 0
        until(lambda: installed.samefile(old / "supervisor.target"), "rollback did not restore monitor")
        assert json.loads(ledger.read_text()) == dict(current=14, previous=None, pending=False, high_water=15)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=os.environ["CARGO_TARGET_DIR"]) as folder:
        check(Path(sys.argv[1]).resolve(), Path(folder))
    print("Installed bootstrap, trial promotion and operator rollback passed")
