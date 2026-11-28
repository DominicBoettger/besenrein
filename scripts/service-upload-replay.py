"""Compare complete native services on identical synthetic idle cloud traffic."""
import argparse
import contextlib
import importlib.util
import itertools
import json
import os
from pathlib import Path
import socket
import shutil
import statistics
import ssl
import subprocess
import sys
import tempfile
import time

REPO = Path(__file__).resolve().parents[1]
sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("broker", REPO / "scripts/broker-smoke.py")
broker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(broker)

def requests(cycles, grid_interval, health_only):
    grids = json.loads((REPO / "fixtures/synthetic/idle-upload-grids.json").read_bytes())
    prefix = "/v1/dev2pro/m7/map/"
    mix = [
        (1323, prefix+"part/upload", {"mapPart":"map"}), (259, prefix+"list/map", {}),
        (185, prefix+"list/mop/forbidden", {"data":"forbid_zone 1 1 2 2 1"}),
        (178, prefix+"list/forbidden", {"data":"forbid_zone 0 0 1 1 1"}),
        (177, "/v1/dev2pro/cruise/list/points", {}), (175, prefix+"list/virtual", {"data":"line 0 0 2 2 1"}),
        (65, prefix+"list/track", {"data":""}), (25, "/m7-server/actuator/health/ping", None),
        (20, "/v1/biz/file/device/uploadFileUrl", {}), (20, "/_valetudo/fileUpload?ts=1", b"x"*16384),
        (9, "/v3/dev2pro/robot/event", b"x"*1024), (3, prefix+"list/adjacent", {}),
        (2, prefix+"list/partition", {}), (1, prefix+"list/3d", {}), (1, prefix+"part/get", {})]
    cycle = [index for index,row in enumerate(mix) for _ in range(row[0])]
    for i in range(cycles*len(cycle)):
        _, path, body = mix[cycle[(i*101) % len(cycle)]]
        if health_only:
            path, body = "/m7-server/actuator/health/ping", None
        if path in (prefix+"part/upload", prefix+"list/map"):
            body = dict(body, data=grids[(i//grid_interval)%4 if grid_interval else 0])
        method = "GET" if body is None else "PUT" if isinstance(body,bytes) and path.startswith("/_") else "POST"
        payload = body if isinstance(body,bytes) else b"" if body is None else json.dumps(body).encode()
        yield (f"{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Length: {len(payload)}\r\n\r\n".encode()
               +payload)

def run(args):
    bins = args.bins.resolve()
    with tempfile.TemporaryDirectory() as work, contextlib.ExitStack() as stack:
        root = Path(work)
        broker.local_broker(work,stack)
        env = dict(os.environ,MIDEA_DEMO="1",J15_ROOT=work,MIDEA_EMBEDDED_ROOT=work,
                   MIDEA_TLS_DIR=work+"/tls",J15_HEALTH_FILE=work+"/health",
                   MQTT_TEST_HOST="127.0.0.1",MQTT_TEST_PORT=str(broker.test_port(18884)),
                   J15_HTTP_BIND=f"127.0.0.1:{broker.test_port(18080)}",
                   MIDEA_MQTT_BIND=f"127.0.0.1:{broker.test_port(18883)}",
                   MIDEA_HTTPS_BIND=f"127.0.0.1:{broker.test_port(18443)}")
        def start(argv):
            child=subprocess.Popen(argv,env=env)
            stack.callback(broker.stop,child)
            return child
        supervisor = None
        if args.supervised:
            install = root/"userdata/j15"
            release = install/"releases/1"
            release.mkdir(parents=True)
            (release/"service").symlink_to(bins/"besenrein-service")
            for path in ("usr/navi","proc/100","userdata/logs/iot"):
                (root/path).mkdir(parents=True)
            vendor = root/"usr/navi/iot_node"
            vendor.touch()
            (root/"proc/100/exe").symlink_to(vendor)
            (root/"proc/uptime").write_text("200 100")
            env["J15_ROOT"] = str(install)
            subprocess.run([bins/"besenrein-supervisor","initialize","1"],env=env,check=True)
        if args.disable_ha or args.disable_maps:
            config = {"mqtt": {"enabled": not args.disable_ha, "connection": {"host": "127.0.0.1", "port": broker.test_port(18884)}, "customizations": {"provideMapData": not args.disable_maps}}}
            (Path(env["J15_ROOT"])/"config.json").write_text(json.dumps(config))
        command = [bins/"besenrein-service"]
        if args.massif:
            command = [Path(shutil.which("valgrind") or "valgrind"), "--tool=massif", "--time-unit=ms",
                       "--detailed-freq=1", f"--massif-out-file={args.massif.resolve()}", *command]
        if args.supervised:
            supervisor=start([bins/"besenrein-supervisor","run"])
        service=supervisor or start(command)
        start([bins/"besenrein-sim",REPO/"fixtures/scenarios/docked.json"])
        until=time.monotonic()+(45 if args.massif else 12)
        while time.monotonic()<until:
            try:
                if service.poll() is not None:
                    raise RuntimeError(f"Service exited during startup with status {service.returncode}")
                if args.massif:
                    if broker.request("/system/firmware/diagnostics").get("firmwareFresh"):
                        break
                    time.sleep(.05)
                elif broker.request("/robot/state/map"):
                    break
            except OSError:
                time.sleep(.05)
        else:
            raise RuntimeError("Docked map unavailable")
        cert=json.loads((root/"tls/identity.json").read_bytes())["cert"]
        ctx=ssl.create_default_context(cadata=cert)
        ctx.verify_flags |= ssl.VERIFY_X509_PARTIAL_CHAIN
        service_pid = json.loads((root/"j15-running.json").read_bytes())["pid"] if supervisor else service.pid
        def sample():
            stat=Path(f"/proc/{service_pid}/stat").read_text().rsplit(")",1)[1].split()
            return (broker.rss(service_pid), int(stat[11])+int(stat[12]),
                    len(list(Path(f"/proc/{service_pid}/fd").iterdir())), broker.rss(supervisor.pid) if supervisor else 0)
        samples=[sample()]
        started=time.monotonic()
        traffic = requests(args.cycles, args.grid_interval, args.health_only)
        for n,req in enumerate(itertools.islice(traffic, args.max_requests),1):
            if (delay:=started+(n-1)/args.rate-time.monotonic())>0:
                time.sleep(delay)
            with socket.create_connection(("127.0.0.1",broker.test_port(18443)),timeout=5) as raw:
                with ctx.wrap_socket(raw,server_hostname="localhost") as conn:
                    assert not conn.session_reused
                    conn.sendall(req)
                    reply=b"".join(iter(lambda:conn.recv(4096),b""))
                    assert reply.startswith(b"HTTP/1.1 200")
            if n % (16 if args.max_requests else 256) == 0:
                samples.append(sample())
        samples.append(sample())
        rss = [row[0] for row in samples]
        steady_start = len(rss) // 3
        steady = rss[steady_start:]
        trend = statistics.linear_regression(range(len(steady)), steady).slope * (len(steady)-1) if len(steady)>1 else 0
        supervisor_rss = [row[3] for row in samples]
        combined = [row[0] + row[3] for row in samples[steady_start:]]
        combined_trend = statistics.linear_regression(range(len(combined)),combined).slope*(len(combined)-1) if len(combined)>1 else 0
        diagnostics = broker.request("/system/firmware/diagnostics")
        peak_kib = diagnostics.get("memoryKiB", {}).get("VmHWM")
        peak_bytes = int(peak_kib) * 1024 if peak_kib is not None else None
        print(json.dumps(dict(supervisor_steady_median=statistics.median(supervisor_rss[steady_start:]),
                              supervisor_peak=max(supervisor_rss), combined_steady_median=statistics.median(combined), combined_trend_bytes=round(combined_trend), peak_rss_bytes=peak_bytes, connections=n, rate=args.rate, elapsed_s=time.monotonic()-started,
                              process_ticks=samples[-1][1]-samples[0][1], rss_bytes=rss,
                              steady_median=statistics.median(steady), steady_trend_bytes=round(trend),
                              fd_range=[min(row[2] for row in samples), max(row[2] for row in samples)],
                              caches=diagnostics.get("caches"), service_caches=diagnostics.get("serviceCaches"),
                              runtime_tasks=diagnostics.get("performance",{}).get("runtimeTasks"))),flush=True)
        if args.check:
            if supervisor:
                assert diagnostics["vendorGuard"]["present"] is True
                assert max(supervisor_rss) <= 2_000_000, max(supervisor_rss)
                assert statistics.median(combined)<=8_500_000, statistics.median(combined)
                assert combined_trend<=256*1024, combined_trend
            # Detect sustained growth across the final two thirds while allowing
            # resident pages to oscillate as compression and TLS buffers are returned.
            assert peak_bytes is not None and max(max(rss), peak_bytes) <= 10_000_000, peak_bytes
            assert statistics.median(steady) <= 8_000_000, statistics.median(steady)
            assert trend <= 256*1024, trend
            assert max(row[2] for row in samples) - min(row[2] for row in samples) <= 8
            assert diagnostics["performance"]["runtimeTasks"] <= 24
            assert diagnostics["firmwareFresh"] and diagnostics["caches"]["mapSnapshots"] == 1
            assert diagnostics["serviceCaches"]["firmwareMqttClients"] == 2
            assert diagnostics["serviceCaches"]["uploadSignatures"] <= 7
            assert diagnostics["performance"]["stages"]["tlsFull"]["count"] >= n
            if not args.health_only:
                assert diagnostics["performance"]["mapPartsSkipped"] > n // 2
            assert diagnostics["caches"]["unknownRequests"] == 0
            assert diagnostics["caches"]["mapSseClients"] == 0


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bins",type=Path)
    parser.add_argument("--rate",type=float,default=50,help="Use 0.7 for the observed connection rate")
    parser.add_argument("--cycles",type=int,default=2,help="Complete repetitions of the recorded route proportions")
    parser.add_argument("--grid-interval",type=int,default=128,help="Requests per synthetic grid, zero for identical uploads")
    parser.add_argument("--health-only",action="store_true")
    parser.add_argument("--disable-ha",action="store_true",help="Disable the Home Assistant MQTT connection")
    parser.add_argument("--disable-maps",action="store_true",help="Keep HA connected and disable map publication")
    parser.add_argument("--supervised",action="store_true",help="Run the installed supervisor with a synthetic procfs and check combined RSS")
    parser.add_argument("--check",action="store_true",help="Check steady RSS, growth, task and file descriptor limits")
    parser.add_argument("--max-requests",type=int,help="Limit a wall-clock cadence measurement")
    parser.add_argument("--massif",type=Path,help="Record live heap for a native GNU service built with the system allocator")
    args=parser.parse_args()
    if args.massif and args.supervised:parser.error("profile the service directly with Massif")
    if args.massif and args.check:parser.error("Valgrind process RSS includes instrumentation")
    if args.max_requests is not None and (args.max_requests<1 or args.check):
        parser.error("the request limit must be positive and is only available for measurements")
    if args.check and args.cycles < 4:parser.error("the regression check requires at least four cycles")
    if args.grid_interval<0:parser.error("grid interval must be nonnegative")
    if args.rate<=0:parser.error("rate must be positive")
    if args.cycles<1:parser.error("cycles must be positive")
    run(args)
