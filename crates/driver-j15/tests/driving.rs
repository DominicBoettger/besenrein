#![forbid(unsafe_code)]
use besenrein_driver_j15::{
    Snapshot, decode, encode,
    simulator::{Machine, Scenario},
    work_command,
};

fn status(machine: &mut Machine) -> Snapshot {
    let request = encode(3, &[0xaa, 1, 1]).unwrap();
    Snapshot::parse(&machine.respond(&request).unwrap().unwrap()).unwrap()
}

#[test]
fn early_home_ack_preserves_prewash_and_pause_freezes_the_coverage_track() {
    let scenario =
        serde_json::from_str(include_str!("../../../fixtures/scenarios/docked.json")).unwrap();
    let mut m = Machine::new(scenario).unwrap();
    assert_eq!(status(&mut m).status, "docked");
    let apply =
        |m: &mut Machine, action| m.respond(&work_command(action).unwrap()).unwrap().unwrap();
    apply(&mut m, "start");
    assert_eq!(status(&mut m).status, "docked");
    apply(&mut m, "home");
    for _ in 1..27 {
        assert_eq!(status(&mut m).status, "docked");
    }
    assert_eq!(status(&mut m).status, "cleaning");
    status(&mut m);
    let moving = m.track_record().map(str::to_owned);
    apply(&mut m, "pause");
    assert_eq!(status(&mut m).status, "paused");
    assert_eq!(m.track_record(), moving.as_deref());
    apply(&mut m, "resume");
    assert_eq!(status(&mut m).status, "cleaning");
    assert_ne!(m.track_record(), moving.as_deref());
    apply(&mut m, "home");
    for _ in 0..10 {
        status(&mut m);
    }
    assert_eq!(status(&mut m).status, "docked");
    apply(&mut m, "start");
    apply(&mut m, "stop");
    assert_eq!(status(&mut m).status, "idle");
}
#[test]
fn dock_return_clears_the_selected_rooms_and_zones_once_the_robot_arrives() {
    for (op, args) in [
        (3, {
            let mut slots = vec![1, 2, 1];
            slots.resize(101, 0);
            slots
        }),
        (5, vec![1, 1, 4, 0, 4, 0, 11, 0, 12, 0, 1]),
    ] {
        let scenario =
            serde_json::from_str(include_str!("../../../fixtures/scenarios/docked.json")).unwrap();
        let mut m = Machine::new(scenario).unwrap();
        status(&mut m);
        let mut job = vec![0xaa, 1, op];
        job.extend(args);
        m.respond(&encode(2, &job).unwrap()).unwrap().unwrap();
        // Retain a selection throughout pre-wash even though REST still reports docked.
        assert_eq!(status(&mut m).status, "docked");
        let selected = |m: &mut Machine| {
            let opcode = if op == 3 { 0x30 } else { 0x27 };
            let reply = m
                .respond(&encode(3, &[0xaa, 1, opcode]).unwrap())
                .unwrap()
                .unwrap();
            decode(&reply).unwrap().payload[3]
        };
        assert_eq!(selected(&mut m), 1);
        for _ in 0..40 {
            status(&mut m);
        }
        m.respond(&work_command("home").unwrap()).unwrap().unwrap();
        for _ in 0..50 {
            status(&mut m);
        }
        assert_eq!(selected(&mut m), 0);
    }
}

#[test]
fn tank_fault_blocks_survey_progress_until_a_fresh_healthy_sample() {
    let mut scenario: Scenario = serde_json::from_str(include_str!(
        "../../../fixtures/scenarios/station-error.json"
    ))
    .unwrap();
    scenario.steps[1].work_status = 5;
    scenario.steps[2].work_status = 5;
    let mut m = Machine::new(scenario).unwrap();
    for _ in 0..5 {
        status(&mut m);
    }
    let before = m.track_record().map(str::to_owned);
    for _ in 6..12 {
        status(&mut m);
        assert_eq!(m.track_record(), before.as_deref());
    }
    status(&mut m);
    assert_ne!(m.track_record(), before.as_deref());
}

#[test]
fn water_tank_fault_and_recovery_reach_the_status_contract() {
    let scenario = serde_json::from_str(include_str!(
        "../../../fixtures/scenarios/station-error.json"
    ))
    .unwrap();
    let mut m = Machine::new(scenario).unwrap();
    for _ in 0..5 {
        assert_eq!(status(&mut m).status, "cleaning");
    }
    for _ in 6..12 {
        let s = status(&mut m);
        assert_eq!(s.status, "error");
        assert_eq!(s.raw[35], 106);
    }
    assert_eq!(status(&mut m).status, "docked");
}

#[test]
fn invalid_driving_scenarios_are_rejected_before_launch() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write;
    let base: Scenario =
        serde_json::from_str(include_str!("../../../fixtures/scenarios/docked.json")).unwrap();
    for (w, h, left, bottom, tick, dock) in [
        (64usize, 48usize, 0, 0, 0u16, 1),
        (64, 48, 0, 0, 61, 1),
        (65, 65, 0, 0, 1, 1),
        (64, 48, 1, 0, 1, 1),
        (64, 48, 0, 1, 1, 1),
        (2, 48, 0, 0, 1, 1),
        (64, 2, 0, 0, 1, 1),
        (64, 48, 0, 0, 1, 99),
    ] {
        let mut cells = vec![1; w * h];
        cells[0] = 170;
        cells[w + 1] = dock;
        let mut compressed = ZlibEncoder::new(Vec::new(), Compression::fast());
        compressed.write_all(&cells).unwrap();
        let mut scene = base.clone();
        scene.map_record = Some(format!(
            "info_map 1 {left} {bottom} {} {} {}",
            left + w - 1,
            bottom + h - 1,
            STANDARD.encode(compressed.finish().unwrap())
        ));
        scene.drive.as_mut().unwrap().seconds_per_poll = tick;
        assert!(Machine::new(scene).is_err());
    }
    let mut absent = base;
    absent.map_record = None;
    assert!(Machine::new(absent).is_err());
}
