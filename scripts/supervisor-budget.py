"""Measure the resident monitor with a simulated healthy child, including one memory sample."""

import argparse
import json
import os
from pathlib import Path
import signal
import subprocess
import tempfile
import time


def main():
    parser = argparse.ArgumentParser(__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--seconds", type=int, default=12)
    args = parser.parse_args()
    if args.seconds < 2:
        parser.error("Measurement requires at least two seconds")

    executable = args.binary.resolve(strict=True)
    staging = Path(os.environ.get("CARGO_TARGET_DIR", "/cache/target"))
    with tempfile.TemporaryDirectory(dir=staging) as directory:
        root = Path(directory)
        release = root / "releases/1"
        release.mkdir(parents=True)
        robot = release / "service"
        heartbeat = dict(firmware=True, mqtt=True, poll=True, idle=True, docked=True, dnd=False)
        robot.write_text(
            "#!/bin/sh\n"
            f"echo '{json.dumps(heartbeat)}' > \"$J15_HEALTH_FILE.new\"\n"
            'mv "$J15_HEALTH_FILE.new" "$J15_HEALTH_FILE"\n'
            'read -r ignored < "$J15_ROOT/events"\n'
        )
        robot.chmod(0o700)
        os.mkfifo(root / "events")
        env = dict(os.environ, J15_ROOT=directory, J15_HEALTH_FILE=str(root / "health"))
        subprocess.run([executable, "initialize", "1"], env=env, check=True)
        daemon = subprocess.Popen([executable, "run"], env=env)
        samples = []
        try:
            deadline = time.monotonic() + args.seconds
            while time.monotonic() < deadline:
                if daemon.poll() is not None:
                    raise RuntimeError("Monitor exited during measurement")
                if (root / "health").exists() and (root / "memory.log").exists():
                    status = Path(f"/proc/{daemon.pid}/status").read_text().splitlines()
                    kib = next(int(line.split()[1]) for line in status if line.startswith("VmRSS:"))
                    samples.append(kib * 1024)
                time.sleep(0.1)
        finally:
            daemon.send_signal(signal.SIGTERM)
            daemon.wait(timeout=5)

    if not samples:
        raise RuntimeError("Monitor never reached steady operation")
    print(json.dumps(dict(architecture=os.uname().machine, binary_bytes=executable.stat().st_size,
                          sample_count=len(samples), duration_seconds=args.seconds,
                          min_rss_bytes=min(samples), max_rss_bytes=max(samples),
                          rss_limit_bytes=2000000)))
    return int(max(samples) > 2_000_000)


if __name__ == "__main__":
    raise SystemExit(main())
