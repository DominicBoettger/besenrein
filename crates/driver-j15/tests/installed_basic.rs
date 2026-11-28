//! Read the command byte across overlapping capture windows instead of inferring actions from their filenames.
use besenrein_driver_j15::{
    Snapshot, decode, encode,
    simulator::{Machine, Scenario},
    work_command,
};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    ms: u64,
    direction: String,
    topic: String,
    nonce: String,
    frame_hex: String,
}

#[test]
fn all_basic_windows_correlate_settings_separately_from_reported_work() {
    let mut frames = 0;
    let mut actions = Vec::new();
    let mut work_reports = 0;
    let mut map_replies = 0;
    let mut first_ack = None;
    let mut dock_states = std::collections::BTreeSet::new();
    for (window, input) in [
        (
            "start",
            include_str!("../../../fixtures/captures/C8/start.jsonl"),
        ),
        (
            "pause",
            include_str!("../../../fixtures/captures/C8/pause.jsonl"),
        ),
        (
            "resume",
            include_str!("../../../fixtures/captures/C8/resume.jsonl"),
        ),
        (
            "home",
            include_str!("../../../fixtures/captures/C8/home.jsonl"),
        ),
    ] {
        let mut requests = BTreeMap::new();
        let mut last_ms = 0;
        for line in input.lines() {
            frames += 1;
            let row: Row = serde_json::from_str(line).unwrap();
            assert!(row.ms >= last_ms);
            last_ms = row.ms;
            let wire = hex::decode(&row.frame_hex).unwrap();
            let frame = decode(&wire).unwrap();
            assert_eq!(frame.device, 0xb8);
            assert_eq!(frame.payload[..2], [0xaa, 1]);
            if row.direction == "to-firmware" {
                assert_eq!(row.topic, "device/DEVICE_ID/down");
                if frame.kind == 2 {
                    let action = match frame.payload[3] {
                        1 => "home",
                        4 => "start",
                        5 => "pause",
                        _ => panic!("Unexpected captured argument"),
                    };
                    assert_eq!(wire, work_command(action).unwrap());
                } else {
                    assert_eq!(frame.kind, 3);
                    assert_eq!(frame.payload.len(), 3);
                }
                assert!(requests.insert(row.nonce, (row.ms, wire)).is_none());
                continue;
            }
            assert_eq!(
                (row.direction.as_str(), row.topic.as_str()),
                ("from-firmware", "device/DEVICE_ID/up")
            );
            match (frame.kind, frame.payload[2]) {
                (3 | 4, 1) => {
                    let snap = Snapshot::parse(&wire).unwrap();
                    assert_eq!(
                        (snap.status.as_str(), snap.battery, snap.raw[3]),
                        ("docked", 100, 18)
                    );
                    dock_states.insert((snap.raw[36], snap.raw[37]));
                    work_reports += 1;
                }
                (3, 0x22) => {
                    map_replies += 1;
                    assert_eq!(frame.payload, &[0xaa, 1, 0x22, 0]);
                }
                (3, 0x24) => assert_eq!(frame.payload, &[0xaa, 1, 0x24, 1, 1, 0, 2, 0, 0, 0]),
                (2, 1) => assert!(Snapshot::parse(&wire).is_err()),
                (3, 0xab | 0x27 | 0x30) | (4, 0x22 | 0x90 | 0xa8) => {}
                _ => panic!("Unexpected opcode"),
            }
            if frame.kind == 4 {
                assert!(!requests.contains_key(&row.nonce));
                continue;
            }
            if let Some((sent, request)) = requests.remove(&row.nonce) {
                let request = decode(&request).unwrap();
                assert_eq!(
                    (frame.kind, frame.payload[2]),
                    (request.kind, request.payload[2])
                );
                if frame.kind == 2 {
                    let arg = request.payload[3];
                    assert_eq!(frame.payload, &[0xaa, 1, 1, 0, arg]);
                    actions.push((window, arg, row.ms - sent));
                }
            } else {
                assert_eq!((window, row.nonce.as_str()), ("start", "n1"));
                first_ack = Some(frame.payload.to_vec());
            }
        }
        assert!(requests.is_empty());
    }
    assert_eq!(frames, 129);
    assert_eq!(work_reports, 44);
    assert_eq!(map_replies, 2);
    assert_eq!(
        actions,
        [("start", 5, 64), ("pause", 4, 99), ("resume", 1, 72)]
    );
    assert_eq!(first_ack, Some(vec![0xaa, 1, 1, 0, 4]));
    assert_eq!(
        dock_states.into_iter().collect::<Vec<_>>(),
        [(2, 1), (3, 1), (8, 0), (8, 1)]
    );
}

#[test]
fn scripted_dock_preparation_returns_the_captured_ack_and_stays_docked_on_the_next_poll() {
    let scenario: Scenario = serde_json::from_value(json!({"steps":[
        {"poll":1,"work_status":18,"battery":100},{"poll":2,"work_status":18,"battery":100}
    ]}))
    .unwrap();
    let mut machine = Machine::new(scenario).unwrap();
    let poll = encode(3, &[0xaa, 1, 1]).unwrap();
    machine.respond(&poll).unwrap();
    let ack = machine
        .respond(&work_command("start").unwrap())
        .unwrap()
        .unwrap();
    let captured: Row = serde_json::from_str(
        include_str!("../../../fixtures/captures/C8/start.jsonl")
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(hex::encode(&ack), captured.frame_hex);
    assert!(Snapshot::parse(&ack).is_err());
    assert_eq!(
        Snapshot::parse(&machine.respond(&poll).unwrap().unwrap())
            .unwrap()
            .status,
        "docked"
    );
    assert_eq!(
        decode(
            &machine
                .respond(&encode(3, &[0xaa, 1, 0x22]).unwrap())
                .unwrap()
                .unwrap()
        )
        .unwrap()
        .payload,
        [0xaa, 1, 0x22, 0]
    );
}
