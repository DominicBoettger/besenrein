"""Boot the packaged ARM supervisor against a synthetic interrupted release."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

def check(binary):
    with tempfile.TemporaryDirectory(dir=os.environ.get("CARGO_TARGET_DIR")) as folder:
        base = Path(folder)
        root = base / "userdata/j15"
        old = root / "releases/13"
        new = root / "releases/14"
        temp = base / "tmp"
        for path in (old, new, temp, base/"proc/123/fd", base/"usr/navi", base/"userdata/logs/iot"):
            path.mkdir(parents=True)
        installed = root / "supervisor"
        shutil.copyfile(binary, installed)
        installed.chmod(0o700)
        for path in (old, new):
            (path/"service").symlink_to("/bin/true")
        os.link(installed, old/"supervisor.target")
        os.link(installed, new/"supervisor.rollback")
        (new/"supervisor.target").write_bytes(b"unfinished test candidate")
        (new/"supervisor.started").write_text("1")
        vendor = base/"usr/navi/iot_node"
        vendor.touch()
        (base/"proc/123/exe").symlink_to(vendor)
        env = dict(os.environ, J15_ROOT=str(root), J15_HEALTH_FILE=str(temp/"health"))
        cmd = ["qemu-aarch64-static", str(installed)]
        assert subprocess.check_output(cmd+["ctl","protocol"],env=env).strip() == b"1"
        state = {"current":14,"previous":13,"pending":True,"high_water":14}
        (root/"state.json").write_text(json.dumps(state))
        proc = subprocess.Popen(cmd+["run"], env=env)
        try:
            deadline=time.monotonic()+12
            while time.monotonic()<deadline:
                state=json.loads((root/"state.json").read_bytes())
                if state["current"]==13 and (temp/"j15-vendor-guard.json").exists():
                    break
                assert proc.poll() is None, "ARM supervisor exited during recovery"
                time.sleep(0.05)
            assert state=={"current":13,"previous":None,"pending":False,"high_water":14}
            assert (root/"current").resolve()==old
            guard=json.loads((temp/"j15-vendor-guard.json").read_bytes())
            assert guard["present"] and guard["pid"]==123 and guard["restarts"]==guard["reboots"]==0
            print("Packaged ARM monitor recovered the interrupted ledger and observed the synthetic vendor PID")
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
                raise

if __name__=="__main__":
    check(Path(sys.argv[1]))
