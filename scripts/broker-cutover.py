"""Compare retained discovery as February's MQTT controller hands off to Rust and back."""
import argparse
import contextlib
import importlib.util
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time
import sys
from urllib.error import HTTPError, URLError

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("broker", ROOT / "scripts/broker-smoke.py")
broker = importlib.util.module_from_spec(spec)
sys.dont_write_bytecode = True
spec.loader.exec_module(broker)
NODE = "SyntheticCaptureRobot"
BASE = "valetudo/" + NODE


def retained(port, filters):
    with (
        socket.create_connection(("127.0.0.1", port), timeout=3) as sock,
        sock.makefile("rb", buffering=0) as stream,
    ):
        broker.connect(sock, stream, "-inventory")
        subscriptions = b"".join(broker.field(topic) + b"\0" for topic in filters)
        broker.send(sock, 130, b"\0\1" + subscriptions)
        assert broker.read_packet(stream)[0] == 144
        broker.send(sock, 192, b"")
        values = {}
        while True:
            header, data = broker.read_packet(stream)
            if header == 208:
                return values
            assert header >> 4 == 3
            if header & 1:
                end = 2 + int.from_bytes(data[:2], "big")
                values[data[2:end].decode()] = data[end:]


def await_state(port, expected, original, extensions=(), state=b"ready"):
    filters = ["homeassistant/+/" + NODE + "/+/config", BASE + "/$state"]
    deadline = time.monotonic() + 15
    while True:
        values = retained(port, filters)
        availability = values.pop(BASE + "/$state", None)
        configs = {key: json.loads(value) for key, value in values.items()}
        versions = {configs[key]["device"]["sw_version"] for key in expected if key in configs}
        phase = versions == {"2026.02.0"} if original else len(versions) == 1 and "2026.02.0" not in versions
        if availability == state and phase and set(configs) == set(expected).union(extensions):
            for key, value in expected.items():
                actual = configs[key]
                actual["device"]["sw_version"] = value["device"]["sw_version"]
                assert actual == value, (key, actual, value)
            return
        if time.monotonic() >= deadline:
            raise AssertionError((availability, state, versions, set(expected).difference(configs), set(configs).difference(expected)))
        time.sleep(0.05)


def assert_guard_while_absent(port, directory):
    report = {"present": False, "sequence": 1, "lastAction": "restart"}
    with socket.create_connection(("127.0.0.1", port), timeout=10) as sock, sock.makefile("rb", buffering=0) as stream:
        broker.connect(sock, stream, "-guard")
        broker.send(sock, 130, b"\0\1" + broker.field(BASE + "/VendorGuard/#") + b"\0")
        assert broker.read_packet(stream)[0] == 144
        (directory / "j15-vendor-guard.json").write_text(json.dumps(report))
        received = {}
        deadline = time.monotonic() + 12
        while len(received) < 2 and time.monotonic() < deadline:
            header, data = broker.read_packet(stream)
            assert header >> 4 == 3 and not header & 1
            end = 2 + int.from_bytes(data[:2], "big")
            received[data[2:end].decode()] = data[end:]
        assert received[BASE + "/VendorGuard/healthy"] == b"OFF"
        assert json.loads(received[BASE + "/VendorGuard/event"]) == report


def assert_quiet_settings(port):
    route = "/valetudo/config/quiet-volume"
    expected = broker.request(route)
    assert expected == {"enabled": True, "quietStart":"20:00", "quietEnd":"08:00", "quietVolume":0}
    with socket.create_connection(("127.0.0.1", port), timeout=5) as sock, sock.makefile("rb", buffering=0) as stream:
        broker.connect(sock, stream, "-quiet")
        for key,value in (("enabled","OFF"),("volume","9")):
            broker.send(sock, 48, broker.field(BASE+"/QuietVolume/"+key+"/set") + value.encode())
        broker.send(sock, 192, b"")
        assert broker.read_packet(stream)[0] == 208
    expected.update(enabled=False, quietVolume=9)
    deadline = time.monotonic() + 10
    while broker.request(route) != expected:
        if time.monotonic() > deadline:
            raise AssertionError("Quiet settings commands did not reach the REST settings")
        time.sleep(0.05)
    try:
        broker.request(route,"PUT",{"quietStart":"08:00"})
    except HTTPError as err:
        assert err.code == 400
    else:
        raise AssertionError("Equal schedule endpoints accepted")
    assert broker.request(route) == expected


def run(bins, reference, derive=False):
    global NODE, BASE
    vector = json.loads((ROOT / "fixtures/source-derived/identity-vectors.json").read_text())[0]
    NODE = vector["identifier"] if derive else "SyntheticCaptureRobot"
    BASE = "valetudo/" + NODE
    port = broker.test_port(18884)
    expected = {}
    for line in (ROOT / "fixtures/captures/C4/messages.jsonl").read_text().splitlines():
        item = json.loads(line.replace("SyntheticCaptureRobot", NODE).replace("syntheticcapturerobot", NODE.lower()))
        if item["topic"].startswith("homeassistant/"):
            expected[item["topic"]] = item["payload"]
    assert len(expected) == 23
    with tempfile.TemporaryDirectory() as tmp, contextlib.ExitStack() as stack:
        path = Path(tmp)
        root = path / "root/userdata/j15"
        root.mkdir(parents=True)
        broker.local_broker(tmp, stack)
        capabilities = json.loads((ROOT / "fixtures/captures/C2/capabilities.json").read_text())
        cfg = {
            "mqtt": {
                "enabled": True,
                "identity": {"identifier": "" if derive else NODE},
                "connection": {
                    "host": "127.0.0.1",
                    "port": port,
                    "tls": {"enabled": False},
                    "authentication": {
                        "credentials": {"enabled": False},
                        "clientCertificate": {"enabled": False},
                    },
                },
                "interfaces": {"homeassistant": {"enabled": True}, "homie": {"enabled": False}},
                "customizations": {"topicPrefix": "valetudo", "provideMapData": True},
                "optionalExposedCapabilities": capabilities["ordered_ids"],
            },
            "valetudo": {"customizations": {"friendlyName": "Robot"}},
        }
        config = root / "config.json"
        config.write_text(json.dumps(cfg))
        env = dict(
            os.environ,
            J15_ROOT=str(root),
            MIDEA_DEMO="1",
            VALETUDO_HUMAN_READABLE_SYSTEM_ID=NODE,
            MIDEA_TLS_DIR=str(path / "tls"),
            J15_HEALTH_FILE=str(path / "health.json"),
            MIDEA_EMBEDDED_ROOT=str(path / "platform"),
            MIDEA_MQTT_BIND=f"127.0.0.1:{broker.test_port(18883)}",
            MIDEA_HTTPS_BIND=f"127.0.0.1:{broker.test_port(18443)}",
            J15_HTTP_BIND=f"127.0.0.1:{broker.test_port(18080)}",
        )

        def start(args):
            process = subprocess.Popen(args, env=env)
            stack.callback(broker.stop, process)
            return process

        if derive:
            net = path / "net"
            for name, mac in vector["interfaces"].items():
                interface = net / name
                interface.mkdir(parents=True)
                (interface / "address").write_text(mac)
            env["J15_SYS_CLASS_NET"] = str(net)
            del env["VALETUDO_HUMAN_READABLE_SYSTEM_ID"]
        reference_args = [Path("node"),ROOT / "scripts/cutover-reference.cjs", reference,config]
        if derive:
            empty = path / "empty-net"
            empty.mkdir()
            failed_env = dict(env, J15_SYS_CLASS_NET=str(empty))
            binary = bins / "besenrein-service"
            failed = subprocess.run([binary, "migrate-identity"], env=failed_env, capture_output=True)
            assert failed.returncode and b"MQTT identity unavailable" in failed.stderr
            assert json.loads(config.read_text()) == cfg
            with subprocess.Popen([binary], env=failed_env) as unavailable:
                try:
                    deadline = time.monotonic() + 8
                    while True:
                        try:
                            status = broker.request("/mqtt/status")
                            break
                        except URLError:
                            if time.monotonic() >= deadline:
                                raise
                            time.sleep(0.05)
                    assert "MQTT identity unavailable" in status["error"]
                    assert status["stats"]["connection"]["connects"] == 0
                    assert not retained(port, ["homeassistant/#", "valetudo/#"])
                finally:
                    broker.stop(unavailable)
        ref = start(reference_args)
        await_state(port, expected, True)
        ref.kill()
        ref.wait()
        await_state(port, expected, True, state=b"lost")
        # Other integrations can associate their own buttons with the same HA device.
        # A UUID-shaped discovery topic alone does not establish ownership.
        foreign_id = "6b7000ad-3a18-41e2-804e-70b0f43d93ff"
        foreign_topic = f"homeassistant/button/{NODE}/{foreign_id}/config"
        foreign = json.dumps({"unique_id": foreign_id, "command_topic": "other/control"}).encode()
        with socket.create_connection(("127.0.0.1", port), timeout=3) as sock, sock.makefile("rb", buffering=0) as stream:
            broker.connect(sock, stream, "-foreign")
            broker.send(sock, 49, broker.field(foreign_topic) + foreign)
            broker.send(sock, 192, b"")
            assert broker.read_packet(stream)[0] == 208
        (root / "current").mkdir()
        (root / "current/service").symlink_to((bins / "besenrein-service").resolve())
        if derive:
            subprocess.run([root / "current/service", "migrate-identity"], env=env, check=True)
            assert json.loads(config.read_text())["mqtt"]["identity"]["identifier"] == NODE
        service = start([root / "current/service"])
        sim = start([bins / "besenrein-sim", ROOT / "fixtures/scenarios/docked.json"])
        guard = f"homeassistant/binary_sensor/{NODE}/{NODE}_iot_node_healthy/config"
        quiet = [f"homeassistant/{kind}/{NODE}/{NODE}_quiet_{key}/config" for kind,key in (("switch","enabled"),("number","volume"))]
        update = f"homeassistant/update/{NODE}/{NODE}_update/config"
        await_state(port, expected, False, [update, guard, *quiet, foreign_topic])
        deadline = time.monotonic() + 10
        while True:
            try:
                if broker.request("/robot/state/map"):
                    break
            except HTTPError as error:
                if error.code != 503:
                    raise
            if time.monotonic() >= deadline:
                raise AssertionError("No fresh simulator map after Rust cutover")
            time.sleep(0.05)
        selection = {
            "name": "Cutover room",
            "kind": "rooms",
            "items": [{"segmentId": "1", "iterations": 1}],
            "haButton": True,
        }
        favorite = broker.request("/favorites", "POST", selection)["id"]
        favorite_topic = f"homeassistant/button/{NODE}/{favorite}/config"
        await_state(port, expected, False, [update, guard, *quiet, favorite_topic, foreign_topic])
        broker.stop(sim)
        assert_quiet_settings(port)
        assert_guard_while_absent(port, path)
        service.kill()
        service.wait()
        await_state(port, expected, False, [update, guard, *quiet, favorite_topic, foreign_topic], b"lost")
        if derive:
            renamed = "RenamedSyntheticRobot"
            changed = json.loads(config.read_text())
            changed["mqtt"]["identity"]["identifier"] = renamed
            config.write_text(json.dumps(changed))
            replacement = start([root / "current/service"])
            deadline = time.monotonic() + 15
            while True:
                old = retained(port, [f"homeassistant/+/{NODE}/+/config"])
                new = retained(port, [f"homeassistant/+/{renamed}/+/config"])
                if old == {foreign_topic: foreign} and len(new) == len(expected) + 5:
                    break
                if time.monotonic() >= deadline:
                    raise AssertionError("Retained discovery incomplete after identity change")
                time.sleep(0.1)
            replacement.kill()
            replacement.wait()
        broker.stop(sim)
        # Exercise the installer restoration path against a disposable rooted filesystem.
        data = root.parent
        backup = data / "valetudo-backup-ci"
        backup.mkdir()
        (root / "backup").write_text(str(backup))
        subprocess.run(["busybox", "sh", ROOT / "install.sh", "--target", "uninstall", path / "root", "unused"],
                       env=dict(env, J15_INSTALL_LOCKED="1"), check=True)
        config = path / "original.json"
        config.write_text(json.dumps(cfg))
        start(reference_args[:-1] + [config])
        await_state(port, expected, True, [foreign_topic])
        assert retained(port, [foreign_topic]) == {foreign_topic: foreign}
        print(json.dumps({"captured_discovery_records":len(expected), "february_to_rust_to_february":True,
                          "retained_lwt_observed_on_both_publishers":True, "rust_only_discovery_removed":5}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bins", type=Path)
    parser.add_argument("reference", type=Path)
    parser.add_argument("--prepare-reference", action="store_true")
    args = parser.parse_args()
    if args.prepare_reference:
        with tempfile.TemporaryDirectory() as work:
            with subprocess.Popen(["git", "-C", args.reference, "archive", "HEAD"], stdout=subprocess.PIPE) as archive:
                subprocess.run(["tar", "-x", "-C",work], stdin=archive.stdout, check=True)
                if archive.wait():
                    raise RuntimeError("Failed to export the February reference")
            subprocess.run(["npm", "ci", "--legacy-peer-deps", "--ignore-scripts", "--omit=dev", "--workspace=backend", "--no-audit", "--no-fund"], cwd=work, check=True)
            for derive in (False, True):
                run(args.bins.resolve(), Path(work), derive)
    else:
        for derive in (False, True):
            run(args.bins.resolve(), args.reference.resolve(), derive)
