//! Replay three installed acquisitions and compare the complete room setting with both encoders.
use super::*;
use crate::{
    Snapshot, decode, encode,
    simulator::{Machine, Scenario},
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

fn hex(text: &str) -> Vec<u8> {
    let (pairs, remainder) = text.trim().as_bytes().as_chunks::<2>();
    assert!(remainder.is_empty());
    pairs
        .iter()
        .map(|v| u8::from_str_radix(std::str::from_utf8(v).unwrap(), 16).unwrap())
        .collect()
}

#[test]
fn captured_room_command_acknowledgements_and_readbacks_match() {
    let mut status = None;
    let mut active = Vec::new();
    let mut home_exchange = Vec::new();
    let mut clear_times = Vec::new();
    let mut room_frames = Vec::new();
    let mut room_acks = Vec::new();
    for (frames, timeline, expected, work) in [
        (
            include_str!("../../../../../fixtures/captures/C9/first-run/room_start.jsonl"),
            include_str!("../../../../../fixtures/captures/C9/first-run/room_start.timeline.json"),
            (171, 64, 62, 2, 0, 0),
            vec!["docked"],
        ),
        (
            include_str!("../../../../../fixtures/captures/C9/first-run/return_home.jsonl"),
            include_str!("../../../../../fixtures/captures/C9/first-run/return_home.timeline.json"),
            (38, 15, 11, 1, 1, 0),
            vec!["docked"],
        ),
        (
            include_str!("../../../../../fixtures/captures/C9/second-run/room_start.jsonl"),
            include_str!("../../../../../fixtures/captures/C9/second-run/room_start.timeline.json"),
            (271, 104, 88, 6, 0, 0),
            vec!["docked", "cleaning"],
        ),
        (
            include_str!("../../../../../fixtures/captures/C9/second-run/return_home.jsonl"),
            include_str!(
                "../../../../../fixtures/captures/C9/second-run/return_home.timeline.json"
            ),
            (149, 68, 19, 14, 1, 0),
            vec!["cleaning", "returning", "docked"],
        ),
        (
            include_str!("../../../../../fixtures/captures/C9/third-run/room_start.jsonl"),
            include_str!("../../../../../fixtures/captures/C9/third-run/room_start.timeline.json"),
            (265, 101, 84, 6, 0, 1),
            vec!["docked", "cleaning"],
        ),
        (
            include_str!("../../../../../fixtures/captures/C9/third-run/return_home.jsonl"),
            include_str!("../../../../../fixtures/captures/C9/third-run/return_home.timeline.json"),
            (187, 87, 20, 18, 0, 1),
            vec!["cleaning", "returning", "docked"],
        ),
    ] {
        let mut pending = BTreeMap::new();
        let mut is_room_setting_window = false;
        let mut known = BTreeSet::new();
        let mut transitions = Vec::new();
        let (mut count, mut matched, mut states, mut selected, mut unpaired) = (0, 0, 0, 0, 0);
        for line in frames.lines() {
            let row: Value = serde_json::from_str(line).unwrap();
            let wire = hex(row["frame_hex"].as_str().unwrap());
            let f = decode(&wire).unwrap();
            let nonce = row["nonce"].as_str().unwrap();
            let op = f.payload[2];
            count += 1;
            assert_eq!(f.device, 0xb8);
            assert!(matches!(f.kind, 2..=4));
            let ms = row["ms"].as_u64().unwrap();
            if row["direction"] == "to-firmware" {
                if f.kind == 2 && op == 3 {
                    room_frames.push(wire.clone());
                    is_room_setting_window = true;
                } else if f.kind == 2 {
                    assert_eq!(wire, crate::work_command("home").unwrap());
                } else {
                    assert_eq!(f.kind, 3);
                    assert_eq!(wire, encode(3, &[0xaa, 1, op]).unwrap());
                }
                assert!(pending.insert(nonce.to_owned(), (f.kind, op, ms)).is_none());
                continue;
            }
            if f.kind != 4 {
                if let Some((kind, sent, sent_ms)) = pending.remove(nonce) {
                    assert_eq!((kind, sent), (f.kind, op));
                    matched += 1;
                    if kind == 2 && op == 3 {
                        assert_eq!((sent_ms, ms), (0, 303));
                        assert_eq!(f.payload, [0xaa, 1, 3, 0]);
                        room_acks.push(wire);
                        continue;
                    }
                    if kind == 2 {
                        assert_eq!(f.payload, [0xaa, 1, 1, 0, 1]);
                        home_exchange.push((sent_ms, ms));
                        continue;
                    }
                } else {
                    assert_eq!((f.kind, op), (3, 0x22));
                    unpaired += 1;
                }
            }
            match op {
                1 => {
                    let state = Snapshot::parse(&wire).unwrap();
                    let attrs = crate::robot::attributes(&state);
                    let attr = |class: &str| attrs.iter().find(|v| v["__class"] == class).unwrap();
                    let values = json!({"status":state.status,"battery":state.battery,"flag":attr("StatusStateAttribute")["flag"],"dock":attr("DockStatusStateAttribute")["value"]});
                    known.insert(values.to_string());
                    if transitions.last() != Some(&state.status) {
                        transitions.push(state.status.clone());
                    }

                    if is_room_setting_window {
                        status.get_or_insert(state);
                    }
                    states += 1;
                }
                0x30 => {
                    if f.payload == [0xaa, 1, 0x30, 0] {
                        assert_eq!(transitions.last().unwrap(), "docked");
                        clear_times.push(ms);
                    } else {
                        assert_eq!(f.payload, &[0xaa, 1, 0x30, 2, 5, 6]);
                        active.push(wire);
                    }
                    selected += 1;
                }
                0x24 => assert_eq!(f.payload, &[0xaa, 1, 0x24, 1, 1, 0, 2, 0, 0, 0]),
                0xa3 | 0xa8 => assert!(f.payload[3..].iter().all(|b| *b == 0)),
                0x22 | 0x27 | 0xab => (),
                _ => panic!("Unexpected capture opcode {op}"),
            }
        }
        assert!(
            pending
                .values()
                .all(|(kind, op, _)| (*kind, *op) == (3, 0x30))
        );
        assert_eq!(transitions, work);
        assert_eq!(
            (count, matched, states, selected, unpaired, pending.len()),
            expected
        );
        let rest: Vec<Value> = serde_json::from_str(timeline).unwrap();
        assert_eq!(rest[0]["http"], 200);
        for read in &rest[1..] {
            assert!(
                known.contains(&read["state"].to_string()),
                "{}",
                read["state"]
            );
        }
    }

    assert_eq!(home_exchange, [(817, 1125), (5475, 5632)]);
    assert_eq!(clear_times, [25746, 37394, 40094]);
    let map = MapSnapshot {
        left: 0,
        bottom: 0,
        width: 2,
        height: 2,
        json: Arc::new(json!({"layers":[
            {"type":"segment","metaData":{"segmentId":"5"}},{"type":"segment","metaData":{"segmentId":"6"}}
        ]})),
    };
    let status = status.unwrap();
    let mut setting = vec![0xaa, 1, 3];
    setting.extend(room_bytes(&map, &status.raw, &[(6, 2), (5, 2)]).unwrap());
    let expected = hex(include_str!(
        "../../../../../fixtures/source-derived/c9-room-command.hex"
    ));
    assert_eq!(encode(2, &setting).unwrap(), expected);
    assert_eq!(room_frames.as_slice(), std::slice::from_ref(&expected));
    let scenario: Scenario =
        serde_json::from_value(json!({"steps":[{"poll":1,"work_status":18,"battery":99}]}))
            .unwrap();
    let mut machine = Machine::new(scenario).unwrap();
    assert_eq!(room_acks, [machine.respond(&expected).unwrap().unwrap()]);
    let query = encode(3, &[0xaa, 1, 0x30]).unwrap();
    let reply = machine.respond(&query).unwrap().unwrap();
    assert!(active.iter().all(|captured| captured == &reply));
}
