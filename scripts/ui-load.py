"""Measure the native service under idle, five-browser and driving loads."""
import contextlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request


def ticks(pid):
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return int(fields[11]) + int(fields[12])


def measure(service, label):
    start = time.monotonic()
    before = ticks(service.pid)
    peak = 0
    while time.monotonic() - start < 8:
        status = Path(f"/proc/{service.pid}/status").read_text()
        peak = max(peak, int(status.split("VmRSS:")[1].split()[0]) * 1024)
        time.sleep(0.1)
    cpu = (ticks(service.pid) - before) / os.sysconf("SC_CLK_TCK")
    print(json.dumps(dict(load=label, cpu_seconds_per_minute=60 * cpu / (time.monotonic() - start),
                          peak_rss_bytes=peak)), flush=True)
    assert peak <= 25_000_000


def stop(process):
    process.terminate()
    try:
        process.wait(timeout=3)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()


def run(bins, scenario):
    with tempfile.TemporaryDirectory() as work, contextlib.ExitStack() as resources:
        env = dict(os.environ, MIDEA_DEMO="1", MIDEA_TLS_DIR=work + "/tls",
                   MQTT_TEST_HOST="127.0.0.1", MQTT_TEST_PORT="28884",
                   J15_ROOT=work, MIDEA_EMBEDDED_ROOT=work, J15_HEALTH_FILE=work + "/health",
                   J15_HTTP_BIND="127.0.0.1:28080", MIDEA_MQTT_BIND="127.0.0.1:28883",
                   MIDEA_HTTPS_BIND="127.0.0.1:28443")
        config = Path(work) / "mosquitto.conf"
        config.write_text("listener 28884 127.0.0.1\nallow_anonymous true\npersistence false\n")
        broker = subprocess.Popen(["mosquitto", "-c", config], stderr=subprocess.DEVNULL)
        resources.callback(stop, broker)
        service = subprocess.Popen([bins / "besenrein-service"], env=env)
        resources.callback(stop, service)
        sim = subprocess.Popen([bins / "besenrein-sim", f"fixtures/scenarios/{scenario}.json"], env=env)
        resources.callback(stop, sim)
        url = "http://127.0.0.1:28080/api/v2/robot/state"
        deadline = time.monotonic() + 5
        while True:
            try:
                with urllib.request.urlopen(url + "/map", timeout=1) as response:
                    if json.load(response).get("layers"):
                        break
            except (OSError, ValueError):
                pass
            if time.monotonic() > deadline:
                raise RuntimeError("Simulator map unavailable")
            time.sleep(0.05)
        if scenario == "docked":
            measure(service, scenario)
        clients = [resources.enter_context(urllib.request.urlopen(url + "/sse", timeout=3))
                   for _ in range(5)]
        try:
            with urllib.request.urlopen(url + "/sse", timeout=2):
                raise AssertionError("Sixth SSE subscription succeeded")
        except urllib.error.HTTPError as exc:
            assert exc.code == 503
        measure(service, scenario + "-five-sse")
        clients.pop().close()
        deadline = time.monotonic() + 8
        while True:
            try:
                with urllib.request.urlopen(url + "/sse", timeout=2):
                    break
            except urllib.error.HTTPError as exc:
                if exc.code != 503 or time.monotonic() > deadline:
                    raise
                time.sleep(0.1)


for workload in ("docked", "driving"):
    run(Path(sys.argv[1]), workload)
