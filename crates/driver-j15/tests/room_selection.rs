use besenrein_driver_j15::{
    decode, encode,
    simulator::{Machine, Scenario},
};
use serde_json::json;

fn setting(rooms: &[(u8, u8)]) -> Vec<u8> {
    let mut body = vec![0; 104];
    body[..4].copy_from_slice(&[0xaa, 1, 3, rooms.len() as u8]);
    for (index, (id, passes)) in rooms.iter().enumerate() {
        body[4 + index * 10] = *id;
        body[5 + index * 10] = *passes;
    }
    body
}

fn active(machine: &mut Machine) -> Vec<u8> {
    let reply = machine
        .respond(&encode(3, &[0xaa, 1, 0x30]).unwrap())
        .unwrap()
        .unwrap();
    decode(&reply).unwrap().payload[3..].to_owned()
}

#[test]
fn modeled_room_membership_is_atomic_bounded_and_reset_by_replacement_jobs() {
    let scenario: Scenario =
        serde_json::from_value(json!({"steps":[{"poll":1,"work_status":18,"battery":99}]}))
            .unwrap();
    let mut machine = Machine::new(scenario).unwrap();
    let send = |machine: &mut Machine, body: &[u8]| machine.respond(&encode(2, body).unwrap());
    let one = setting(&[(98, 3)]);
    let reverse = setting(&[(6, 2), (5, 2)]);
    let ack = send(&mut machine, &reverse).unwrap().unwrap();
    assert_eq!(decode(&ack).unwrap().payload, [0xaa, 1, 3, 0]);
    assert_eq!(active(&mut machine), [2, 5, 6]);
    for replacement in [
        &[0xaa, 1, 1, 4][..],
        &[0xaa, 1, 1, 7],
        &[0xaa, 1, 1, 10],
        &[0xaa, 1, 5, 1, 1, 1, 0, 4, 0, 2, 0, 3, 0, 1],
    ] {
        send(&mut machine, &one).unwrap().unwrap();
        assert_eq!(active(&mut machine), [1, 98]);
        send(&mut machine, replacement).unwrap().unwrap();
        assert_eq!(active(&mut machine), [0]);
    }
    let maximum = setting(&(1..=10).map(|i| (i, 1)).collect::<Vec<_>>());
    send(&mut machine, &maximum).unwrap().unwrap();
    let poll = encode(3, &[0xaa, 1, 1]).unwrap();
    machine.respond(&poll).unwrap().unwrap();
    send(&mut machine, &one).unwrap().unwrap();
    let status = machine.respond(&poll).unwrap().unwrap();
    assert_eq!(
        besenrein_driver_j15::Snapshot::parse(&status)
            .unwrap()
            .status,
        "cleaning"
    );
    send(&mut machine, &maximum).unwrap().unwrap();
    let expected = vec![10, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    assert_eq!(active(&mut machine), expected);
    for arg in [5, 6, 1] {
        send(&mut machine, &[0xaa, 1, 1, arg]).unwrap().unwrap();
        assert_eq!(active(&mut machine), expected);
    }
    for (id, passes) in [(0, 1), (99, 1), (1, 0), (1, 4)] {
        assert!(send(&mut machine, &setting(&[(id, passes)])).is_err());
        assert_eq!(active(&mut machine), expected);
    }
    assert!(send(&mut machine, &setting(&[(3, 2), (3, 2)])).is_err());
    for count in [0, 11] {
        let mut invalid = one.clone();
        invalid[3] = count;
        assert!(send(&mut machine, &invalid).unwrap().is_none());
    }
    let mut long = one.clone();
    long.push(0);
    for invalid in [&one[..one.len() - 1], long.as_slice()] {
        assert!(send(&mut machine, invalid).unwrap().is_none());
    }
    assert_eq!(active(&mut machine), expected);
}

#[test]
fn selected_rooms_survive_dock_preparation_and_return_then_clear_on_arrival() {
    let scenario: Scenario = serde_json::from_value(json!({"steps":[
        {"poll":1,"work_status":18,"battery":96},
        {"poll":2,"work_status":5,"battery":96},
        {"poll":3,"work_status":1,"battery":95},
        {"poll":4,"work_status":18,"battery":95},
    ]}))
    .unwrap();
    let mut machine = Machine::new(scenario).unwrap();
    let poll = encode(3, &[0xaa, 1, 1]).unwrap();
    machine
        .respond(&encode(2, &setting(&[(5, 2), (6, 2)])).unwrap())
        .unwrap()
        .unwrap();
    for expected in ["docked", "cleaning", "returning", "docked"] {
        if expected == "returning" {
            machine
                .respond(&besenrein_driver_j15::work_command("home").unwrap())
                .unwrap()
                .unwrap();
            assert_eq!(active(&mut machine), [2, 5, 6]);
        }
        let state =
            besenrein_driver_j15::Snapshot::parse(&machine.respond(&poll).unwrap().unwrap())
                .unwrap();
        assert_eq!(state.status, expected);
        let at_end = state.battery == 95 && expected == "docked";
        assert_eq!(
            active(&mut machine),
            if at_end { vec![0] } else { vec![2, 5, 6] }
        );
    }
}
