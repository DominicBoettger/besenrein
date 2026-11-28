use besenrein_driver_j15::{
    decode, encode,
    simulator::{Machine, Scenario},
};
use serde_json::json;

#[test]
fn reversible_setting_acks_match_installed_firmware() {
    let scenario: Scenario = serde_json::from_value(json!({
        "steps":[{"poll":1,"work_status":18,"battery":100}]
    }))
    .unwrap();
    let mut machine = Machine::new(scenario).unwrap();
    for (op, arguments, echo) in [
        (0x50, &[1][..], &[1][..]),
        (0x50, &[3], &[3]),
        (0x58, &[1], &[1]),
        (0x58, &[0], &[0]),
        (0x9c, &[0x33, 1], &[0x33, 1]),
        (0x9c, &[0x33, 0], &[0x33, 0]),
        (0x9c, &[1, 1], &[1, 1]),
        (0x9c, &[0x2c, 0], &[0x2c, 0]),
        (0x56, &[1, 1], &[]),
        (0x51, &[108], &[]),
        (0x51, &[115], &[]),
        (0x93, &[50], &[]),
        (0x93, &[100], &[]),
        (0x92, &[1, 22, 0, 9, 0], &[]),
        (0x92, &[1, 22, 0, 8, 0], &[]),
    ] {
        let request = [vec![0xaa, 1, op], arguments.to_vec()].concat();
        let ack = machine
            .respond(&encode(2, &request).unwrap())
            .unwrap()
            .unwrap();
        let parsed = decode(&ack).unwrap();
        assert_eq!(parsed.kind, 2);
        assert_eq!(
            parsed.payload,
            [vec![0xaa, 1, op, 0], echo.to_vec()].concat()
        );
    }
}
