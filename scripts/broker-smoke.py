"""Exercise the compiled service and simulator through an isolated MQTT broker."""
import argparse
import contextlib
import json
import os
from pathlib import Path
import shutil
import select
import signal
import socket
import struct
import subprocess
import tempfile
import time
import urllib.request
import urllib.error
import zlib

ROOT = Path(__file__).resolve().parents[1]
IDENTITY = "SyntheticDemoRobot"
BASE = "valetudo/" + IDENTITY


def test_port(port):
    return port + int(os.environ.get("J15_TEST_PORT_OFFSET", "1000"))


def field(value):
    data = value.encode()
    return struct.pack(">H", len(data)) + data


def send(sock, kind, payload):
    length = len(payload)
    header = bytearray([kind])
    while length >= 128:
        header.append(128 + length % 128)
        length //= 128
    sock.sendall(header + bytes([length]) + payload)


def read_packet(stream):
    first = stream.read(1)
    if not first:
        raise EOFError("Broker closed the connection")
    length = 0
    for shift in range(0, 28, 7):
        byte = stream.read(1)[0]
        length += (byte & 127) << shift
        if byte < 128:
            break
    if length > 2_097_152:
        raise ValueError("Oversized MQTT test packet")
    result = bytearray()
    while len(result) < length:
        part = stream.read(length-len(result))
        if not part:
            raise EOFError("Truncated MQTT packet")
        result.extend(part)
    return first[0], bytes(result)


def connect(sock, stream, suffix=""):
    send(sock, 16, field("MQTT") + b"\x04\x02\x00\x3c" + field(f"j15-test-{os.getpid()}{suffix}"))
    assert read_packet(stream) == (32, b"\0\0")


def listen(sock, stream):
    connect(sock, stream)
    topics = field(BASE + "/#") + b"\0" + field("homeassistant/+/" + IDENTITY + "/+/config") + b"\0"
    send(sock, 130, b"\0\1" + topics)
    assert read_packet(stream)[0] == 144


def map_shape(payload, capture):
    assert capture["encoding"].startswith("zlib (78 9c") and payload[:2] == bytes.fromhex("78 9c")
    value = json.loads(zlib.decompress(payload).decode("utf-8"))
    fields = capture["json_top_level_fields"]
    assert value.keys() == fields.keys()
    for key, expected in fields.items():
        assert type(value[key]).__name__ == expected.split("[")[0]
    assert value["metaData"]["version"] == 2 and value["layers"]
    for layer in value["layers"]:
        assert set(layer) == set(capture["layer_fields"])


def camera_shape(payload, capture, raw_capture):
    assert payload[:8] == b"\x89PNG\r\n\x1a\n" and payload[12:16] == b"IHDR"
    assert list(struct.unpack(">II", payload[16:24])) == capture["png_size_px"]
    pos = 8
    while pos < len(payload):
        size = int.from_bytes(payload[pos:pos+4], "big")
        chunk = payload[pos+4:pos+8+size]
        assert zlib.crc32(chunk) == int.from_bytes(payload[pos+8+size:pos+12+size], "big")
        if chunk.startswith(b"zTXtValetudoMap\0\0"):
            map_shape(chunk[len(b"zTXtValetudoMap\0\0"):], raw_capture)
            return
        pos += size + 12
    raise AssertionError("Camera PNG has no ValetudoMap text chunk")


def check_map_replay(host, port, expected):
    with socket.create_connection((host, port), timeout=5) as sock, sock.makefile("rb", buffering=0) as stream:
        connect(sock, stream, "-late")
        send(sock, 130, b"\0\1" + field(BASE + "/MapData/#") + b"\0")
        assert read_packet(stream)[0] == 144
        # Mosquitto queues subscription replays before it handles this PINGREQ.
        send(sock, 192, b"")
        retained = set()
        while True:
            header, packet = read_packet(stream)
            if header == 208:
                break
            assert header >> 4 == 3
            if header & 1:
                end = 2 + int.from_bytes(packet[:2], "big")
                topic = packet[2:end].decode().replace(BASE, "valetudo/<id>", 1)
                retained.add(topic)
                assert isinstance(json.loads(packet[end:]), dict)
        assert retained == {topic for topic, shape in expected.items() if shape["retain"]}


def rss(pid):
    status = Path(f"/proc/{pid}/status").read_text()
    return int(next(line.split()[1] for line in status.splitlines() if line.startswith("VmRSS:"))) * 1024


def stop(process):
    if process.poll() is None:
        process.send_signal(signal.SIGINT) if process.args[0].name == "besenrein-service" else process.terminate()
    try:
        process.wait(timeout=3)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()


def request(path, method="GET", body=None):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(f"http://127.0.0.1:{test_port(18080)}/api/v2" + path, data=data, method=method,
                                 headers={"Content-Type":"application/json"})
    with urllib.request.urlopen(req, timeout=4) as res:
        return json.loads(res.read() or b"null") if res.headers.get_content_type() == "application/json" else None


def local_broker(work, stack):
    exe = os.environ.get("MOSQUITTO_BIN") or shutil.which("mosquitto", path=os.defpath + ":/usr/sbin:/usr/local/sbin:" + os.environ.get("PATH",""))
    if not exe:
        raise FileNotFoundError("The broker restart scenario needs the Mosquitto server executable")
    conf = Path(work) / "mosquitto.conf"
    conf.write_text(f"listener {test_port(18884)} 127.0.0.1\nallow_anonymous true\npersistence false\n")
    broker = subprocess.Popen([Path(exe), "-c", conf], stderr=subprocess.DEVNULL)
    stack.callback(stop, broker)
    deadline = time.monotonic()+5
    while time.monotonic() < deadline and broker.poll() is None:
        try:
            with socket.create_connection(("127.0.0.1", test_port(18884)), timeout=0.25):
                return broker
        except OSError:
            continue
    raise RuntimeError("Isolated broker failed to start")


def run(args):
    with tempfile.TemporaryDirectory() as work, contextlib.ExitStack() as stack:
        host, port = "127.0.0.1", test_port(18884)
        broker = local_broker(work, stack)
        sock = stack.enter_context(socket.create_connection((host, port), timeout=10))
        stream = stack.enter_context(sock.makefile("rb", buffering=0))
        listen(sock, stream)
        orphan_id = "bf3ee95e-529b-45b2-a7fc-23da0add03bf"
        orphan_topic = f"homeassistant/button/{IDENTITY}/{orphan_id}/config"
        if args.restart:
            # Simulate discovery that outlived a service crash before its inventory was saved.
            send(sock, 49, field(orphan_topic) + json.dumps({"unique_id":orphan_id, "command_topic":f"{BASE}/favorites/{orphan_id}/start"}).encode())
            for suffix in ("map-data", "map-data-hass"):
                send(sock, 49, field(BASE + "/MapData/" + suffix) + b"legacy-retained-image")
        c5 = json.loads((ROOT / "fixtures/captures/C5/map-mqtt-shape.json").read_text())["topics"]
        raw_capture = c5["valetudo/<id>/MapData/map-data"]
        camera_capture = c5["valetudo/<id>/MapData/map-data-hass"]
        camera_seen = segments_seen = replay_checked = camera_shed = False
        orphan_removed = False
        env = dict(os.environ, MIDEA_DEMO="1", MQTT_TEST_HOST=host, MQTT_TEST_PORT=str(port), J15_ROOT=work, MIDEA_EMBEDDED_ROOT=work + "/platform",
                   MIDEA_TLS_DIR=work + "/tls", MIDEA_MQTT_BIND=f"127.0.0.1:{test_port(18883)}",
                   MIDEA_HTTPS_BIND=f"127.0.0.1:{test_port(18443)}", J15_HTTP_BIND=f"127.0.0.1:{test_port(18080)}",
                   J15_HEALTH_FILE=work + "/health.json")
        start = time.monotonic()
        service = subprocess.Popen([args.bins / "besenrein-service"], env=env)
        stack.callback(stop, service)
        sim = subprocess.Popen([args.sim or args.bins / "besenrein-sim"], env=env)
        stack.callback(stop, sim)
        transitions, configs, samples = set(), set(), []
        ready = delay = None
        map_seen = paused = commanded = False
        offline_test = restarted = False
        favorite = None
        favorite_phase = 0
        deadline = start + 25 + args.soak
        while time.monotonic() < deadline:
            topic, data = "", b""
            if select.select([sock], [], [], 1)[0]:
                header, packet = read_packet(stream)
                if header >> 4 == 3 and not header & 1:
                    n = int.from_bytes(packet[:2], "big")
                    topic, data = packet[2:2+n].decode(), packet[2+n:]
            else:
                send(sock, 192, b"")
            if topic == orphan_topic:
                orphan_removed |= not data
            elif topic.startswith("homeassistant/") and data:
                configs.add(json.loads(data)["unique_id"])
            if topic == BASE + "/$state":
                if data == b"ready" and ready is None:
                    ready = time.monotonic()
                    delay = ready - start
                if data == b"lost" and offline_test:
                    break
            if topic == BASE + "/StatusStateAttribute/status":
                transitions.add(data)
                paused |= commanded and data == b"paused"
            if data == b"legacy-retained-image":
                continue
            if topic == BASE + "/MapData/map-data-hass" and data:
                assert (header >> 1) & 3 == camera_capture["qos"]
                camera_shape(data, camera_capture, raw_capture)
                camera_seen = True
            if topic == BASE + "/MapData/segments" and data:
                segments_seen = True
            if topic == BASE + "/MapData/map-data" and data:
                assert (header >> 1) & 3 == raw_capture["qos"]
                map_shape(data, raw_capture)
                if args.map:
                    args.map.write_bytes(data)
                map_seen = True
            if map_seen and segments_seen and not replay_checked:
                if args.instrumented and not camera_seen:
                    # Under QEMU the service reads emulator RSS. Verify its media guard on the HTTP path.
                    try:
                        request("/robot/capabilities/ObstacleImagesCapability/img/1")
                    except urllib.error.HTTPError as error:
                        camera_shed = error.code == 503 and error.headers.get("retry-after") == "5"
                if camera_seen or camera_shed:
                    check_map_replay(host, port, c5)
                    replay_checked = True
            if ready and not samples and args.check_ui:
                origin = f"http://127.0.0.1:{test_port(18080)}"
                for asset in sorted(args.check_ui.rglob("*")):
                    if not asset.is_file():
                        continue
                    name = asset.relative_to(args.check_ui).as_posix()
                    headers = {}
                    if name.endswith(".gz") and asset.with_suffix("").is_file():
                        headers["Accept-Encoding"] = "gzip"
                        name = name[:-3]
                    req = urllib.request.Request(origin + "/" + name, headers=headers)
                    with urllib.request.urlopen(req, timeout=3) as reply:
                        assert reply.read() == asset.read_bytes(), name
                        if headers:
                            assert reply.headers.get("content-encoding") == "gzip", name
            if ready:
                samples.append(rss(service.pid))
            if ready and b"cleaning" in transitions and map_seen and not commanded:
                send(sock, 48, field(BASE + "/BasicControlCapability/operation/set") + b"PAUSE")
                commanded = True
            if paused and favorite is None:
                favorite = request("/favorites", "POST", {"name":"Test selection","kind":"rooms",
                                   "items":[{"segmentId":"1","iterations":1}],"haButton":True})["id"]
            if favorite and topic == f"homeassistant/button/{IDENTITY}/{favorite}/config":
                if favorite_phase == 0 and data:
                    assert json.loads(data)["name"] == "Test selection"
                    request("/favorites/"+favorite, "PUT", {"name":"Renamed selection"})
                    favorite_phase = 1
                elif favorite_phase == 1 and data:
                    assert json.loads(data)["name"] == "Renamed selection"
                    request("/favorites/"+favorite, "DELETE")
                    favorite_phase = 2
                elif favorite_phase == 2 and not data:
                    favorite_phase = 3
            if favorite_phase == 3 and orphan_removed and broker and not restarted:
                stop(broker)
                broker = local_broker(work, stack)
                stream.close()
                sock.close()
                sock = stack.enter_context(socket.create_connection((host,port), timeout=10))
                stream = stack.enter_context(sock.makefile("rb", buffering=0))
                listen(sock,stream)
                configs.clear()
                restarted = True
                continue
            if favorite_phase == 3 and (not args.restart or restarted) and len(configs) >= 22 and time.monotonic() - ready >= args.soak and not offline_test:
                url = f"http://127.0.0.1:{test_port(18080)}/api/v2/robot/capabilities"
                with urllib.request.urlopen(url, timeout=2) as response:
                    assert len(json.load(response)) == 40
                stop(sim)
                offline_test = True
        else:
            raise AssertionError(f"Scenario incomplete: {transitions}, map={map_seen}, paused={paused}")
        try:
            request("/robot/state/attributes")
            raise AssertionError("HTTP returned live state while firmware was offline")
        except urllib.error.HTTPError as error:
            assert error.code == 503
        assert {b"docked", b"cleaning", b"paused"} <= transitions
        assert replay_checked
        assert IDENTITY + "_vacuum" in configs and len(configs) >= 22
        result = {"start_to_first_ready_seconds": round(delay, 4), "rss_peak_bytes": max(samples),
                  "rss_first_bytes": samples[0], "rss_last_bytes": samples[-1], "samples": len(samples),
                  "observed_seconds": round(time.monotonic()-start, 2), "discovery_entities":len(configs),
                  "c5_map_replay_verified": replay_checked, "camera_png_verified": camera_seen,
                  "camera_shedding_verified": camera_shed, "stale_availability_observed": True, "favorite_discovery_lifecycle": True, "broker_restart": restarted,
                  "orphan_discovery_removed": orphan_removed if args.restart else None}
        print(json.dumps(result))
        if not args.instrumented:
            assert delay <= 5 and max(samples) <= 25_000_000
            if args.soak >= 60:
                assert max(samples[len(samples)//2:])-min(samples[len(samples)//2:]) <= 1_000_000, "RSS increased during steady workload"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bins", type=Path)
    parser.add_argument("--sim", type=Path)
    parser.add_argument("--map", type=Path)
    parser.add_argument("--check-ui", type=Path, help="Compare HTTP responses with unpacked release assets")
    parser.add_argument("--restart", action="store_true", help="Launch, stop and restart a separate loopback broker")
    parser.add_argument("--soak", type=int, default=0)
    parser.add_argument("--instrumented", "--measure-only", action="store_true", help="Report measurements without enforcing the production budgets")
    run(parser.parse_args())
