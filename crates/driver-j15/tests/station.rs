use besenrein_driver_j15::{
    Snapshot, encode,
    simulator::{Machine, Scenario},
};
use serde_json::{Value, json};
use std::time::Duration;

fn machine(extra_steps: Value) -> Machine {
    let mut steps = vec![json!({"poll":1,"work_status":18,"battery":96})];
    steps.extend(extra_steps.as_array().unwrap().iter().cloned());
    let scenario: Scenario = serde_json::from_value(json!({"steps":steps})).unwrap();
    Machine::new(scenario).unwrap()
}
fn poll(machine: &mut Machine) -> Snapshot {
    let reply = machine
        .respond(&encode(3, &[0xaa, 1, 1]).unwrap())
        .unwrap()
        .unwrap();
    Snapshot::parse(&reply).unwrap()
}
fn set(machine: &mut Machine, payload: &[u8]) {
    let reply = machine
        .respond(&encode(2, payload).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(reply, encode(2, &[0xaa, 1, payload[2], 0]).unwrap());
}

#[tokio::test(start_paused = true)]
async fn dust_collection_ack_has_separate_timed_status_and_completion() {
    let mut machine = machine(json!([]));
    assert_eq!(poll(&mut machine).status, "docked");
    set(&mut machine, &[0xaa, 1, 0x5a, 2, 1]);
    assert_eq!(poll(&mut machine).raw[36], 10);
    tokio::time::advance(Duration::from_millis(20_999)).await;
    assert_eq!(poll(&mut machine).raw[36], 10);
    tokio::time::advance(Duration::from_millis(1)).await;
    let last = poll(&mut machine);
    assert_eq!(last.raw[36], 1);
    assert_eq!(last.status, "docked");
}

#[test]
fn station_readbacks_replay_wash_fault_dry_recovery_and_explicit_stop() {
    let mut machine = machine(json!([
        {"poll":3,"work_status":18,"battery":97,"station_error":106},
        {"poll":4,"work_status":18,"battery":97,"dock_status":1},
        {"poll":6,"work_status":18,"battery":97,"station_error":0}
    ]));
    poll(&mut machine);
    set(&mut machine, &[0xaa, 1, 0x5a, 1, 1]);
    assert_eq!(poll(&mut machine).raw[36], 3);
    let fault = poll(&mut machine);
    assert_eq!(fault.raw[35..37], [106, 3]);
    assert_eq!(fault.status, "error");
    assert_eq!(poll(&mut machine).raw[35..37], [106, 1]);
    set(&mut machine, &[0xaa, 1, 0x5c, 1]);
    assert_eq!(poll(&mut machine).raw[35], 106); // A command alone does not establish recovery.
    let recovered = poll(&mut machine);
    assert_eq!(recovered.raw[35..37], [0, 4]);
    assert_eq!(recovered.status, "docked");
    set(&mut machine, &[0xaa, 1, 0x5c, 0]);
    assert_eq!(poll(&mut machine).raw[36], 1);
    set(&mut machine, &[0xaa, 1, 0x5a, 1, 1]);
    set(&mut machine, &[0xaa, 1, 0x5a, 0, 0]);
    assert_eq!(poll(&mut machine).raw[36], 1);
    for payload in [vec![0xaa, 1, 0x5a, 2, 0], vec![0xaa, 1, 0x5c, 3]] {
        assert!(
            machine
                .respond(&encode(2, &payload).unwrap())
                .unwrap()
                .is_none()
        );
    }
}
