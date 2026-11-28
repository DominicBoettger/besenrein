#![forbid(unsafe_code)]
use besenrein_driver_j15::{
    Command, Config, Snapshot, decode, encode, parse_map,
    simulator::{self, Machine, Scenario},
    work_command,
};
use proptest::prelude::*;
use std::{io, process::Command as Process, time::Duration};
use tokio::sync::oneshot;

const DEMO: &str = include_str!("../../../fixtures/source-derived/cleaning.json");
const STATUS: &str = include_str!("../../../fixtures/source-derived/status.hex");

proptest! {
    #[test]
    fn round_trips_payload(payload in prop::collection::vec(any::<u8>(),0..246),kind in any::<u8>()){
        let packet=encode(kind,&payload).unwrap();
        let frame=decode(&packet).unwrap();
        prop_assert_eq!(frame.payload,payload);prop_assert_eq!(frame.kind,kind);
        let mut changed=packet.clone();*changed.last_mut().unwrap()^=1;
        prop_assert!(decode(&changed).is_err());
    }
    #[test]
    fn arbitrary_inputs_are_bounded(bytes in prop::collection::vec(any::<u8>(),0..520)){
        let _=Snapshot::parse(&bytes);
        let _=parse_map(&String::from_utf8_lossy(&bytes));
    }
}

fn reference_library() -> std::path::PathBuf {
    std::env::var_os("J15_DIFFERENTIAL_REFERENCE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/valetudo")
        })
        .join("backend/lib")
}

#[test]
fn poll_is_identical_to_valetudo() {
    let upstream = reference_library();
    let result=Process::new("node").args(["-e",r#"
        const path=require('path');
        const lib=process.argv[1];
        const logger=require.resolve(path.join(lib,'Logger'));
        require.cache[logger]={exports:{warn(){}}};
        const Packet=require(path.join(lib,'msmart/MSmartPacket'));
        const Parser=require(path.join(lib,'msmart/BEightParser'));
        const poll=new Packet({messageType:Packet.MESSAGE_TYPE.ACTION,payload:Packet.buildPayload(1)});
        const status=Parser.PARSE(Packet.FROM_BYTES(Buffer.from(process.argv[2],'hex')));
        process.stdout.write(JSON.stringify([poll.toHexString(),status.battery_percent,status.work_status]));
    "#]).arg(upstream).arg(STATUS.trim()).output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let values: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(values[0], hex::encode(encode(3, &[0xaa, 1, 1]).unwrap()));
    let actual = Snapshot::parse(&hex::decode(STATUS.trim()).unwrap()).unwrap();
    assert_eq!(values[1], actual.battery);
    assert_eq!(values[2], actual.raw[3]);
    assert_eq!(actual.status, "docked");
}

#[test]
fn invalid_packets_and_states_are_rejected() {
    assert!(encode(1, &[0; 246]).is_err());
    assert!(decode(&[]).is_err());
    let mut v = hex::decode(STATUS.trim()).unwrap();
    v[0] = 1;
    assert!(decode(&v).is_err());
    let mut p = [0; 74];
    p[..3].copy_from_slice(&[0xaa, 1, 1]);
    p[3] = 250;
    assert!(Snapshot::parse(&encode(3, &p).unwrap()).is_err());
    p[3] = 5;
    p[13] = 101;
    assert!(Snapshot::parse(&encode(3, &p).unwrap()).is_err());
    p[13] = 58;
    p[35] = 106;
    assert_eq!(
        Snapshot::parse(&encode(3, &p).unwrap()).unwrap().status,
        "error"
    );
    assert!(work_command("invalid").is_err());
}

#[test]
fn map_layers_use_top_left_centimeters() {
    let scenario: Scenario = serde_json::from_str(DEMO).unwrap();
    let map = parse_map(&scenario.map_record.unwrap()).unwrap();
    assert_eq!(map.json["size"], serde_json::json!({"x":20,"y":20}));
    let layers = map.json["layers"].as_array().unwrap();
    assert_eq!(layers[1]["metaData"]["segmentId"], "1");
    assert_eq!(layers[1]["compressedPixels"], serde_json::json!([1, 2, 2]));
    assert_eq!(layers[1]["dimensions"]["x"]["avg"], 2);
    assert!(parse_map("info_map 1 0 0 65535 65535 AA==").is_err());
    assert!(parse_map("info_map 1 0 0 5 5 Q===").is_err());
}

#[test]
fn scenario_faults_and_control_transitions() {
    let mut machine=Machine::new(serde_json::from_str(r#"{"steps":[{"poll":1,"work_status":5,"battery":64,"drop_reply":true},{"poll":2,"work_status":2,"battery":63,"corrupt_checksum":true}]}"#).unwrap()).unwrap();
    let poll = encode(3, &[0xaa, 1, 1]).unwrap();
    assert!(machine.respond(&poll).unwrap().is_none());
    assert!(decode(&machine.respond(&poll).unwrap().unwrap()).is_err());
    for (action, state) in [
        ("start", "cleaning"),
        ("pause", "paused"),
        ("resume", "cleaning"),
        ("stop", "idle"),
        ("home", "returning"),
    ] {
        machine.respond(&work_command(action).unwrap()).unwrap();
        let snapshot = Snapshot::parse(&machine.respond(&poll).unwrap().unwrap()).unwrap();
        assert_eq!(snapshot.status, state);
    }
}

#[tokio::test]
async fn simulator_publishes_a_map_and_clears_availability_on_disconnect() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut cfg = Config {
        mqtt_bind: "127.0.0.1:0".parse().unwrap(),
        https_bind: "127.0.0.1:0".parse().unwrap(),
        tls_dir: tmp.path().into(),
        demo: true,
    };
    let mut link = besenrein_driver_j15::start(cfg.clone()).await?;
    cfg.mqtt_bind = link.mqtt_addr;
    cfg.https_bind = link.https_addr;
    let first_identity = std::fs::read(tmp.path().join("identity.json"))?;
    let sim =
        tokio::spawn(
            async move { simulator::run(&cfg, serde_json::from_str(DEMO).unwrap()).await },
        );
    tokio::time::timeout(Duration::from_secs(5), async {
        link.state.wait_for(|state| state.is_some()).await.unwrap();
        link.map.wait_for(|map| map.is_some()).await.unwrap();
        let (reply, rx) = oneshot::channel();
        let cmd = work_command("pause").unwrap();
        link.commands
            .send(Command {
                packet: cmd.clone(),
                reply,
            })
            .await
            .unwrap();
        let ack = rx.await.unwrap().unwrap();
        assert_eq!(decode(&ack).unwrap().payload, &[0xaa, 1, 1, 0, 5]);
        sim.abort();
        let _ = sim.await;
        link.state.wait_for(|s| s.is_none()).await.unwrap();
        assert!(link.map.borrow().is_none());
    })
    .await?;
    assert_eq!(
        std::fs::read(tmp.path().join("identity.json"))?,
        first_identity
    );
    Ok(())
}

#[test]
fn simulator_round_trips_dnd_and_carpet_without_overwriting_other_settings() {
    let mut machine = Machine::new(serde_json::from_str(DEMO).unwrap()).unwrap();
    for (set, query, body) in [
        (0x92, 0x90, &[1, 9, 15, 11, 45][..]),
        (0x5e, 0xab, &[1, 7]),
        (0x59, 0x93, &[0, 20, 4, 10, 2]),
    ] {
        let mut data = vec![0xaa, 1, set];
        data.extend(body);
        assert!(
            machine
                .respond(&encode(2, &data).unwrap())
                .unwrap()
                .is_some()
        );
        let reply = machine
            .respond(&encode(3, &[0xaa, 1, query]).unwrap())
            .unwrap()
            .unwrap();
        let decoded = decode(&reply).unwrap();
        assert_eq!(
            decoded.payload[..3],
            [0xaa, if query == 0x93 { 2 } else { 1 }, query]
        );
        assert_eq!(&decoded.payload[3..], body);
    }
    machine
        .respond(&encode(2, &[0xaa, 1, 0x9c, 0x26, 0]).unwrap())
        .unwrap();
    let status = machine
        .respond(&encode(3, &[0xaa, 1, 1]).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(decode(&status).unwrap().payload[65] & 32, 0);
}

#[test]
fn upstream_capabilities_drive_the_rust_simulator() {
    use std::{
        io::{BufRead, BufReader, Write},
        process::Stdio,
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let scenario = Scenario {
        drive: None,
        carpet_record: None,
        track_record: None,
        semantic_record: None,
        steps: vec![simulator::Step {
            poll: 1,
            work_status: 5,
            battery: 80,
            dock_status: None,
            station_error: None,
            drop_reply: false,
            corrupt_checksum: false,
        }],
        map_record: serde_json::from_str::<Scenario>(DEMO).unwrap().map_record,
    };
    let grid = scenario.map_record.clone().unwrap();
    let mut machine = Machine::new(scenario).unwrap();
    let mut node = Process::new("node")
        .arg(root.join("tests/reference.cjs"))
        .arg(reference_library())
        .arg(&grid)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = node.stdin.take().unwrap();
    let mut observed = Vec::new();
    let mut result = None;
    for line in BufReader::new(node.stdout.take().unwrap()).lines() {
        let msg: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
        if let Some(frame) = msg["frame"].as_str() {
            let frame = hex::decode(frame).unwrap();
            let reply = machine
                .respond(&frame)
                .unwrap()
                .expect("Supported capability");
            writeln!(input, "{}", hex::encode(reply)).unwrap();
            input.flush().unwrap();
        } else if let Some(state) = msg["observed"].as_array() {
            observed.push(state.clone());
        } else {
            result = msg.get("result").cloned();
        }
    }
    assert!(node.wait().unwrap().success());
    assert_eq!(
        serde_json::json!(observed),
        serde_json::json!([[5, 80], [6, 80], [5, 80], [7, 80], [1, 80]])
    );
    let result = result.unwrap();
    assert_eq!(
        result["dnd"]["start"],
        serde_json::json!({"hour":23,"minute":45})
    );
    assert_eq!(
        result["dnd"]["end"],
        serde_json::json!({"hour":7,"minute":10})
    );
    assert_eq!(result["carpet"], "off");
    assert_eq!(result["presets"], serde_json::json!([4, 101, 2]));
    let mut map = result["map"].clone();
    let rust_map = parse_map(&grid).unwrap().json;
    map["metaData"]["nonce"] = rust_map["metaData"]["nonce"].clone();
    assert_eq!(map, *rust_map);
}

#[test]
fn status_discriminates_header_and_length_boundaries() {
    let mut body = vec![0; 37];
    body[..3].copy_from_slice(&[0xaa, 1, 1]);
    body[13] = 100;
    for (state, expected) in [
        (1, "returning"),
        (2, "docked"),
        (5, "cleaning"),
        (6, "paused"),
        (7, "idle"),
        (9, "error"),
        (11, "moving"),
        (17, "manual_control"),
    ] {
        body[3] = state;
        for kind in [3, 4] {
            assert_eq!(
                Snapshot::parse(&encode(kind, &body).unwrap())
                    .unwrap()
                    .status,
                expected
            );
        }
    }
    assert!(Snapshot::parse(&encode(2, &body).unwrap()).is_err());
    assert!(Snapshot::parse(&encode(3, &body[..36]).unwrap()).is_err());
    let mut wrong = encode(3, &body).unwrap();
    wrong[2] -= 1;
    *wrong.last_mut().unwrap() = wrong.last().unwrap().wrapping_add(1);
    assert!(decode(&wrong).is_ok());
    assert!(Snapshot::parse(&wrong).is_err());
    body[2] = 0x27;
    assert!(Snapshot::parse(&encode(3, &body).unwrap()).is_err());
}

#[test]
fn scenario_limits_and_faults() {
    let mut s = serde_json::from_str::<Scenario>(DEMO).unwrap();
    s.steps.clear();
    assert!(s.validate().is_err());
    let step = simulator::Step {
        poll: 1,
        battery: 100,
        work_status: 23,
        dock_status: None,
        station_error: None,
        drop_reply: false,
        corrupt_checksum: false,
    };
    s.steps = vec![step.clone(); 1024];
    for (i, s) in s.steps.iter_mut().enumerate() {
        s.poll = i as u32 + 1;
    }
    assert!(s.validate().is_ok());
    let mut more = step.clone();
    more.poll = 1025;
    s.steps.push(more);
    assert!(s.validate().is_err());
    s.steps = vec![step.clone()];
    s.steps[0].poll = 2;
    assert!(s.validate().is_err());
    s.steps = vec![step.clone(), step.clone()];
    assert!(s.validate().is_err());
    s.steps = vec![step.clone()];
    s.steps[0].battery = 101;
    assert!(s.validate().is_err());
    s.steps[0] = step.clone();
    s.steps[0].work_status = 24;
    assert!(s.validate().is_err());
    s.steps[0] = step;
    s.steps[0].work_status = 0;
    assert!(s.validate().is_err());
    s.steps[0].work_status = 1;
    s.map_record = Some("unknown".into());
    assert!(s.validate().is_err());
}

#[test]
fn every_simulated_setting_mutates_the_corresponding_readback() {
    let mut m = Machine::new(serde_json::from_str(DEMO).unwrap()).unwrap();
    // (setting, payload, query, response offset, expected bits).
    let mut cases: Vec<(u8, Vec<u8>, u8, usize, u8, u8)> = vec![
        (0x50, vec![4], 1, 8, 255, 4),
        (0x51, vec![101], 1, 10, 255, 101),
        (0x58, vec![2], 1, 34, 255, 2),
        (0x93, vec![65], 1, 11, 255, 65),
        (0xc5, vec![1], 1, 55, 255, 1),
        (0xc7, vec![3], 1, 59, 255, 3),
        (0x63, vec![1], 1, 73, 8, 8),
        (0x56, vec![1, 3], 1, 28, 255, 3),
        (0x56, vec![2, 5], 1, 57, 255, 5),
        (0x9b, vec![7], 0x94, 3, 255, 7),
        (0x9c, vec![0x15, 1], 0xaa, 9, 255, 1),
    ];
    for (sel, offset, mask) in [
        (1, 45, 1),
        (8, 53, 1),
        (0xb, 53, 8),
        (0xe, 50, 128),
        (0x14, 56, 16),
        (0x1c, 63, 8),
        (0x26, 65, 32),
        (0x2c, 68, 8),
        (0x2e, 68, 16),
        (0x2f, 68, 32),
        (0x31, 68, 128),
        (0x33, 70, 2),
        (0x35, 70, 8),
        (0x3a, 70, 64),
    ] {
        for value in [1, 0] {
            cases.push((
                0x9c,
                vec![sel, value],
                1,
                offset,
                mask,
                if value == 1 { mask } else { 0 },
            ));
        }
    }
    for (sel, offset) in [(0, 3), (1, 4), (4, 7), (6, 10)] {
        cases.push((0xc9, vec![sel, 1], 0xaa, offset, 255, 1));
    }
    for (set, data, query, index, mask, value) in cases {
        let mut payload = vec![0xaa, 1, set];
        payload.extend(data);
        assert!(m.respond(&encode(2, &payload).unwrap()).unwrap().is_some());
        let response = m
            .respond(&encode(3, &[0xaa, 1, query]).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(decode(&response).unwrap().payload[index] & mask, value);
    }
    for op in [0x20, 0x22, 0x24, 0x27, 0x30, 0x57] {
        let body = [0xaa, 1, op];
        let result = m.respond(&encode(3, &body).unwrap()).unwrap().unwrap();
        assert!(decode(&result).unwrap().payload.starts_with(&body));
    }
    for body in [
        vec![0xaa, 1, 0x24, 2, 1],
        vec![0xaa, 1, 0x2d, 0],
        vec![0xaa, 1, 0x5a, 1, 1],
        vec![0xaa, 1, 0x5c, 1],
        vec![0xaa, 1, 0x9c, 0xf, 1],
        vec![0xaa, 1, 5, 1, 1, 1, 0, 4, 0, 2, 0, 3, 0, 1],
    ] {
        assert!(m.respond(&encode(2, &body).unwrap()).unwrap().is_some());
    }
    for body in [
        vec![0xaa, 1, 0x5a, 0, 1],
        vec![0xaa, 1, 0x9c, 0xff, 0],
        vec![0xaa, 1, 0xc9, 0xff, 0],
        vec![0xaa, 1, 0xee],
        vec![0xaa, 1, 3, 1],
    ] {
        assert!(m.respond(&encode(2, &body).unwrap()).unwrap().is_none());
    }
    assert!(
        m.respond(&encode(3, &[0xaa, 1, 0xf0]).unwrap())
            .unwrap()
            .is_none()
    );
    assert!(m.respond(&encode(3, &[]).unwrap()).is_err());
    assert!(m.respond(&encode(2, &[0xaa, 1, 1, 0xee]).unwrap()).is_err());
}

#[tokio::test]
async fn simulator_refuses_nonlocal_or_nondemo_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let base = Config {
        mqtt_bind: "127.0.0.1:0".parse().unwrap(),
        https_bind: "127.0.0.1:0".parse().unwrap(),
        tls_dir: dir.path().into(),
        demo: true,
    };
    for config in [
        Config {
            demo: false,
            ..base.clone()
        },
        Config {
            https_bind: "0.0.0.0:0".parse().unwrap(),
            ..base.clone()
        },
        Config {
            mqtt_bind: "0.0.0.0:0".parse().unwrap(),
            ..base.clone()
        },
    ] {
        let err = simulator::run(&config, serde_json::from_str(DEMO).unwrap())
            .await
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }
    let nonlocal = Config {
        https_bind: "0.0.0.0:0".parse().unwrap(),
        ..base
    };
    assert!(besenrein_driver_j15::start(nonlocal).await.is_err());
}

#[test]
fn simulator_distinguishes_device_type_and_corrupts_exactly_the_checksum() {
    let mut m = Machine::new(serde_json::from_str(DEMO).unwrap()).unwrap();
    let normal = encode(3, &[0xaa, 1, 1]).unwrap();
    let mut wrong = normal.clone();
    wrong[2] -= 1;
    *wrong.last_mut().unwrap() = wrong.last().unwrap().wrapping_add(1);
    assert!(m.respond(&wrong).is_err());
    assert!(m.respond(&encode(3, &[0xab, 1, 1]).unwrap()).is_err());
    assert!(m.respond(&encode(3, &[0xaa, 1]).unwrap()).is_err());
    for battery in [82, 83] {
        let mut scenario = serde_json::from_str::<Scenario>(DEMO).unwrap();
        scenario.steps[0].battery = battery;
        let mut valid = Machine::new(scenario.clone()).unwrap();
        scenario.steps[0].corrupt_checksum = true;
        let mut fault = Machine::new(scenario).unwrap();
        let corrupt = fault.respond(&normal).unwrap().unwrap();
        let mut expected = valid.respond(&normal).unwrap().unwrap();
        *expected.last_mut().unwrap() ^= 1;
        assert_eq!(corrupt, expected);
    }
    m.respond(&normal).unwrap();
    m.respond(&encode(2, &[0xaa, 1, 1, 10]).unwrap()).unwrap();
    let status = Snapshot::parse(&m.respond(&normal).unwrap().unwrap()).unwrap();
    assert_eq!(status.status, "moving");
}

#[test]
fn simulator_cli_rejects_invalid_scenarios_addresses_and_sizes() {
    use std::io::Write;
    let mut tmp = tempfile::NamedTempFile::new().unwrap();
    let run = |address: &str, path: Option<&std::path::Path>| {
        let mut command = Process::new(env!("CARGO_BIN_EXE_besenrein-sim"));
        command
            .env("MIDEA_DEMO", "0")
            .env("MIDEA_MQTT_BIND", address)
            .env("MIDEA_HTTPS_BIND", "127.0.0.1:0");
        if let Some(path) = path {
            command.arg(path);
        }
        String::from_utf8(command.output().unwrap().stderr).unwrap()
    };
    assert!(run("bad", None).contains("Invalid local cloud address"));
    assert!(run("0.0.0.0:0", None).contains("loopback"));
    assert!(run("127.0.0.1:0", None).contains("requires loopback demo"));
    tmp.write_all(br#"{"steps":[]}"#).unwrap();
    assert!(run("127.0.0.1:0", Some(tmp.path())).contains("Invalid simulator scenario steps"));
    tmp.as_file().set_len(2_097_153).unwrap();
    assert!(run("127.0.0.1:0", Some(tmp.path())).contains("Scenario exceeds size limit"));
}

#[test]
fn malformed_setting_writes_leave_the_simulated_map_count_unchanged() {
    let mut machine = Machine::new(serde_json::from_str(DEMO).unwrap()).unwrap();
    for bytes in [
        vec![0xaa, 1, 0x59, 0],
        vec![0xaa, 1, 0x5e, 1],
        vec![0xaa, 1, 0x92, 0],
        vec![0xaa, 1, 0x24, 2, 17],
    ] {
        assert!(
            machine
                .respond(&encode(2, &bytes).unwrap())
                .unwrap()
                .is_none()
        );
    }
    let q = encode(3, &[0xaa, 1, 0x20]).unwrap();
    assert_eq!(
        decode(&machine.respond(&q).unwrap().unwrap())
            .unwrap()
            .payload[5],
        1
    );
    machine
        .respond(&encode(2, &[0xaa, 1, 0x2d, 0]).unwrap())
        .unwrap();
    assert_eq!(
        decode(&machine.respond(&q).unwrap().unwrap())
            .unwrap()
            .payload[5],
        0
    );
}

#[path = "support/upload.rs"]
mod upload;

#[tokio::test]
async fn driving_client_restarts_after_fresh_maps_and_recovers_after_a_new_poll() -> io::Result<()>
{
    let temp = tempfile::tempdir()?;
    let mut config = Config {
        mqtt_bind: "127.0.0.1:0".parse().unwrap(),
        https_bind: "127.0.0.1:0".parse().unwrap(),
        tls_dir: temp.path().into(),
        demo: true,
    };
    let mut link = besenrein_driver_j15::start(config.clone()).await?;
    config.mqtt_bind = link.mqtt_addr;
    config.https_bind = link.https_addr;
    let scenario = serde_json::from_str(include_str!(
        "../../../fixtures/scenarios/client-restart.json"
    ))?;
    let sim = tokio::spawn(async move { simulator::run(&config, scenario).await });
    tokio::time::timeout(Duration::from_secs(16), async {
        link.state.wait_for(Option::is_some).await.unwrap();
        let position = |map: &Option<besenrein_driver_j15::MapSnapshot>| {
            map.as_ref()?.json["entities"]
                .as_array()?
                .iter()
                .find(|e| e["type"] == "robot_position")
                .map(|e| e["points"].clone())
        };
        let first = position(&link.map.wait_for(|m| position(m).is_some()).await.unwrap()).unwrap();
        // A read command on the production dispatcher forces its subsequent
        // correlated status poll. Advance the scenario without wall-clock sleeps.
        let commands = link.commands.clone();
        let poller = tokio::spawn(async move {
            loop {
                let (reply, rx) = oneshot::channel();
                if commands
                    .send(Command {
                        packet: encode(3, &[0xaa, 1, 0x93]).unwrap(),
                        reply,
                    })
                    .await
                    .is_err()
                {
                    break;
                }
                if !matches!(rx.await, Ok(Ok(_))) {
                    break;
                }
            }
        });
        link.map
            .wait_for(|m| position(m).is_some_and(|v| v != first))
            .await
            .unwrap();
        link.state.wait_for(Option::is_none).await.unwrap();
        poller.abort();
        link.state
            .wait_for(|s| s.as_ref().is_some_and(|s| s.status == "docked"))
            .await
            .unwrap();
    })
    .await?;
    sim.abort();
    Ok(())
}
