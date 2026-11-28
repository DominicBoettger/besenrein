use besenrein_driver_j15::{
    Snapshot, decode, encode,
    simulator::{Machine, Scenario},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Row {
    ms: u64,
    direction: String,
    topic: String,
    nonce: String,
    frame_hex: String,
}
const SINGLE: &str = include_str!("../../../fixtures/captures/C10/single-run/zone_single.jsonl");
const SINGLE_HOME: &str =
    include_str!("../../../fixtures/captures/C10/single-run/zone_single_home.jsonl");
const SINGLE_TIMELINE: &str =
    include_str!("../../../fixtures/captures/C10/single-run/zone_single.timeline.json");
const SINGLE_HOME_TIMELINE: &str =
    include_str!("../../../fixtures/captures/C10/single-run/zone_single_home.timeline.json");

fn zone_read(machine: &mut Machine) -> Vec<u8> {
    let result = machine
        .respond(&encode(3, &[0xaa, 1, 0x27]).unwrap())
        .unwrap()
        .unwrap();
    decode(&result).unwrap().payload[3..].to_vec()
}

fn replay(start: &str, home: &str, count: u8, passes: u8, expected_frames: usize) {
    let scenario: Scenario =
        serde_json::from_value(json!({"steps":[{"poll":1,"work_status":18,"battery":96}]}))
            .unwrap();
    let mut machine = Machine::new(scenario).unwrap();
    let mut simulated_read = Vec::new();
    let mut no_zone_after_return = false;
    let mut command_ack = false;
    let mut frames = 0;
    let mut work = Vec::new();
    let mut active_query = false;
    let mut active_report = false;
    for (input, returning) in [(start, false), (home, true)] {
        let mut pending = BTreeMap::new();
        for line in input.lines() {
            frames += 1;
            let row: Row = serde_json::from_str(line).unwrap();
            let wire = hex::decode(row.frame_hex).unwrap();
            let frame = decode(&wire).unwrap();
            assert_eq!(frame.device, 0xb8);
            assert_eq!(&frame.payload[..2], &[0xaa, 1]);
            let op = frame.payload[2];
            let args = &frame.payload[3..];
            if row.direction == "to-firmware" {
                assert_eq!(row.topic, "device/DEVICE_ID/down");
                if (frame.kind, op) == (2, 5) {
                    assert!(!returning);
                    assert_eq!(args[0], count);
                    assert_eq!(args.len(), 1 + 10 * usize::from(count));
                    for (i, slot) in args[1..].as_chunks::<10>().0.iter().enumerate() {
                        assert_eq!(slot[0], i as u8 + 1);
                        assert_eq!(slot[9], passes);
                        assert_eq!(
                            &slot[1..9],
                            &[11 + 3 * i as u8, 0, 78, 0, 13 + 3 * i as u8, 0, 75, 0]
                        );
                    }
                    let response = machine.respond(&wire).unwrap().unwrap();
                    assert_eq!(decode(&response).unwrap().payload, [0xaa, 1, 5, 0]);
                    simulated_read = zone_read(&mut machine);
                }
                assert!(
                    pending
                        .insert(row.nonce, (frame.kind, op, row.ms))
                        .is_none()
                );
                continue;
            }
            assert_eq!(
                (row.direction.as_str(), row.topic.as_str()),
                ("from-firmware", "device/DEVICE_ID/up")
            );
            if frame.kind == 4 {
                assert!(!pending.contains_key(&row.nonce));
            } else if let Some((kind, request_op, sent)) = pending.remove(&row.nonce) {
                assert_eq!((frame.kind, op), (kind, request_op));
                assert!(row.ms >= sent);
                if (kind, op) == (2, 5) {
                    assert_eq!(args, [0]);
                    assert!(!command_ack);
                    command_ack = true;
                }
            }
            match (frame.kind, op) {
                (3 | 4, 1) => {
                    let status = Snapshot::parse(&wire).unwrap();
                    if work.last() != Some(&status.status) {
                        work.push(status.status);
                    }
                }
                (3, 0x27) | (4, 0x22) => {
                    if args == [0] {
                        no_zone_after_return |= returning;
                    } else {
                        assert_eq!(args, simulated_read);
                        active_query |= frame.kind == 3;
                        active_report |= frame.kind == 4;
                    }
                }
                _ => {}
            }
        }
    }
    assert_eq!(frames, expected_frames);
    assert!(active_report && active_query && no_zone_after_return && command_ack);
    assert_eq!(work, ["docked", "cleaning", "returning", "docked"]);
}

fn rest_timeline(input: &str, from: &str, to: &str) -> f64 {
    let samples: Vec<Value> = serde_json::from_str(input).unwrap();
    assert_eq!(samples[0], json!({"s":0,"http":200,"resp":"OK"}));
    assert_eq!(samples[1]["state"]["status"], from);
    samples.iter().find(|r| r["state"]["status"] == to).unwrap()["s"]
        .as_f64()
        .unwrap()
}

#[test]
fn replay_single_zone_and_followup_return() {
    replay(SINGLE, SINGLE_HOME, 1, 1, 372);
    assert_eq!(rest_timeline(SINGLE_TIMELINE, "docked", "cleaning"), 165.0);
    assert_eq!(
        rest_timeline(SINGLE_HOME_TIMELINE, "returning", "docked"),
        17.3
    );
}

#[test]
fn replay_two_zones_with_the_observed_single_wire_pass() {
    let start = include_str!("../../../fixtures/captures/C10/multi-run/zone_double.jsonl");
    let home = include_str!("../../../fixtures/captures/C10/multi-run/zone_double_home.jsonl");
    replay(start, home, 2, 1, 537);
    assert_eq!(
        rest_timeline(
            include_str!("../../../fixtures/captures/C10/multi-run/zone_double.timeline.json"),
            "docked",
            "cleaning"
        ),
        169.1
    );
    assert_eq!(
        rest_timeline(
            include_str!("../../../fixtures/captures/C10/multi-run/zone_double_home.timeline.json"),
            "returning",
            "docked"
        ),
        53.4
    );
}

#[test]
fn modeled_zone_selection_is_atomic_and_clears_after_docking() {
    let scenario:Scenario=serde_json::from_value(json!({"steps":[
        {"poll":1,"work_status":18,"battery":96},{"poll":2,"work_status":1,"battery":96},{"poll":3,"work_status":18,"battery":96}
    ]})).unwrap();
    let mut machine = Machine::new(scenario).unwrap();
    let mut zone = vec![0xaa, 1, 5, 1, 1, 11, 0, 78, 0, 13, 0, 75, 0, 2];
    let set = |m: &mut Machine, body: &[u8]| m.respond(&encode(2, body).unwrap());
    machine.respond(&encode(3, &[0xaa, 1, 1]).unwrap()).unwrap();
    set(&mut machine, &zone).unwrap().unwrap();
    let expected = zone_read(&mut machine);
    assert_eq!(expected, [1, 0, 2, 11, 0, 78, 0, 13, 0, 75, 0]);
    for (i, value) in [
        (3, 0),
        (3, 6),
        (3, 2),
        (4, 0),
        (13, 0),
        (13, 4),
        (5, 13),
        (7, 75),
    ] {
        let prior = zone[i];
        zone[i] = value;
        assert!(set(&mut machine, &zone).is_err());
        zone[i] = prior;
        assert_eq!(zone_read(&mut machine), expected);
    }
    assert!(set(&mut machine, &zone[..3]).is_err());
    set(&mut machine, &[0xaa, 1, 1, 1]).unwrap().unwrap();
    machine.respond(&encode(3, &[0xaa, 1, 1]).unwrap()).unwrap();
    assert_eq!(zone_read(&mut machine), expected);
    machine.respond(&encode(3, &[0xaa, 1, 1]).unwrap()).unwrap();
    assert_eq!(zone_read(&mut machine), [0]);
}
