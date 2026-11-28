//! Audit the sanitized installed frames and compare their interpreted fields with the simulator.
use besenrein_driver_j15::{
    Snapshot, decode, encode,
    simulator::{Machine, Scenario},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn fixture() -> Value {
    serde_json::from_str(include_str!("data/installed-idle.json")).unwrap()
}

fn status_fields(wire: &[u8]) -> Value {
    let status = Snapshot::parse(wire).unwrap();
    assert_eq!(status.status, "docked");
    let r = &status.raw;
    json!({"payloadLength":r.len(),"battery":status.battery,"work":r[3],"station":r[36],"stationError":r[35],
        "mop":r[18]&1,"fan":r[8],"water":r[10],"mode":r[34]})
}

#[test]
fn simulated_idle_polls_match_installed_status_and_carpet_fields() {
    let capture = fixture();
    let scenario: Scenario =
        serde_json::from_value(json!({"steps":[{"poll":1,"work_status":18,"battery":100}]}))
            .unwrap();
    let mut machine = Machine::new(scenario).unwrap();
    let mut pending = BTreeMap::new();
    let mut latency = Vec::new();
    for row in capture["frames"].as_array().unwrap() {
        let nonce = row[2].as_u64().unwrap();
        let op = row[3].as_u64().unwrap() as u8;
        let ms = row[0].as_u64().unwrap();
        match row[1].as_str().unwrap() {
            "request" => {
                let request = encode(3, &[0xaa, 1, op]).unwrap();
                pending.insert(nonce, (ms, machine.respond(&request).unwrap().unwrap()));
            }
            "reply" if nonce == 1 => {} // The collection began during an earlier exchange.
            "reply" => {
                let (sent, wire) = pending.remove(&nonce).unwrap();
                latency.push(ms - sent);
                if op == 1 {
                    assert_eq!(status_fields(&wire), capture["status"]);
                } else {
                    assert_eq!(
                        json!(decode(&wire).unwrap().payload[3..]),
                        capture["carpetReply"]
                    );
                }
            }
            "report" => assert_eq!(nonce, 7),
            _ => panic!("Unknown recording entry"),
        }
    }
    assert!(pending.is_empty());
    assert_eq!(latency, [72, 79, 73, 741, 92]);
}

#[test]
fn audit_all_owner_returned_frames() {
    let text = include_str!("../../../fixtures/captures/C7/idle-polls.jsonl");
    let capture = fixture();
    let rows = capture["frames"].as_array().unwrap();
    assert_eq!(text.lines().count(), rows.len());
    for (line, row) in text.lines().zip(rows) {
        let event: Value = serde_json::from_str(line).unwrap();
        assert!(event.get("productId").is_none());
        let wire = hex::decode(event["frame_hex"].as_str().unwrap()).unwrap();
        let frame = decode(&wire).unwrap();
        let expected = row[1].as_str().unwrap();
        let op = row[3].as_u64().unwrap() as u8;
        assert_eq!(frame.device, 0xb8);
        assert_eq!(event["ms"], row[0]);
        assert_eq!(event["nonce"], format!("n{}", row[2]));
        assert_eq!(frame.payload[..3], [0xaa, 1, op]);
        assert_eq!(frame.kind, if expected == "report" { 4 } else { 3 });
        if expected == "request" {
            assert_eq!(event["direction"], "to-firmware");
            assert_eq!(wire, encode(3, &[0xaa, 1, op]).unwrap());
        } else {
            assert_eq!(event["direction"], "from-firmware");
            if op == 1 {
                // Keep only decoded state and C2/C3 settings, including the individual option bits.
                for (offset, value) in frame.payload.iter().enumerate().skip(3) {
                    let mask = match offset {
                        3 | 8 | 10 | 11 | 13 | 16 | 17 | 28 | 34..=37 | 55 | 57 | 59 => 0xff,
                        18 | 45 => 1,
                        50 => 128,
                        53 => 9,
                        56 => 16,
                        63 | 73 => 8,
                        65 => 32,
                        68 => 184,
                        70 => 74,
                        _ => 0,
                    };
                    assert_eq!(value & !mask, 0, "Unexpected status bits at {offset}");
                }
                assert_eq!(status_fields(&wire), capture["status"]);
            } else {
                assert_eq!(json!(frame.payload[3..]), capture["carpetReply"]);
            }
        }
    }
}
