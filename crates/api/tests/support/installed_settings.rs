use super::*;
use besenrein_driver_j15::simulator::{Machine, Scenario};
use serde::Deserialize;

#[derive(Deserialize)]
struct Window {
    setting: String,
    requested: Value,
    initial: Value,
    readback: Value,
    http: u16,
    response: String,
    settings: Vec<Frame>,
    preparation: Vec<Page>,
    samples: Vec<Sample>,
    ai_recognition_enabled: Option<bool>,
    quirk_id: Option<String>,
    read_field: Option<ReadField>,
}

#[derive(Deserialize)]
struct ReadField {
    page: u8,
    index: usize,
    mask: u8,
}

#[derive(Deserialize)]
struct Frame {
    ms: u64,
    direction: String,
    nonce: String,
    hex: String,
}

#[derive(Deserialize)]
struct Page {
    page: String,
    prefix_byte: Option<u8>,
    hex: Option<String>,
    values: Vec<u8>,
}

#[derive(Deserialize)]
struct Sample {
    ms: u64,
    value: Value,
}

fn request(window: &Window) -> (String, Value) {
    let value = &window.requested;
    let (name, json) = match window.setting.as_str() {
        "fan_speed" => ("FanSpeedControlCapability/preset", json!({"name":value})),
        "water_grade" => ("WaterUsageControlCapability/preset", json!({"name":value})),
        "operation_mode" => (
            "OperationModeControlCapability/preset",
            json!({"name":value}),
        ),
        "speaker_volume" => (
            "SpeakerVolumeControlCapability",
            json!({"action":"set_volume","value":value}),
        ),
        "do_not_disturb" => ("DoNotDisturbCapability", value.clone()),
        "CarpetSensorModeControl" => ("CarpetSensorModeControlCapability", json!({"mode":value})),
        "MopDockMopWashTemperatureControl" => (
            "MopDockMopWashTemperatureControlCapability",
            json!({"temperature":value}),
        ),
        "MopDockMopDryingTimeControl" => (
            "MopDockMopDryingTimeControlCapability",
            json!({"duration":value}),
        ),
        "AutoEmptyDockAutoEmptyIntervalControl" => (
            "AutoEmptyDockAutoEmptyIntervalControlCapability",
            json!({"interval":value}),
        ),
        "AutoEmptyDockAutoEmptyDurationControl" => (
            "AutoEmptyDockAutoEmptyDurationControlCapability",
            json!({"duration":value}),
        ),
        "CleanRouteControl" => ("CleanRouteControlCapability", json!({"route":value})),
        setting if window.http == 500 => {
            return (format!("{setting}Capability"), json!({"enabled":value}));
        }
        _ if window.http == 404 => {
            let path = window
                .response
                .strip_prefix("Cannot PUT /api/v2/robot/capabilities/")
                .unwrap();
            return (path.to_owned(), json!({"value": value}));
        }
        _ if window.quirk_id.is_some() => (
            "QuirksCapability",
            json!({"id":window.quirk_id,"value":value}),
        ),
        setting if value.is_boolean() => {
            return (
                format!("{setting}Capability"),
                json!({"action":if value == true { "enable" } else { "disable" }}),
            );
        }
        unknown => panic!("Unknown setting {unknown}"),
    };
    (name.to_owned(), json)
}

fn unhex(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn modeled_value(machine: &mut Machine, window: &Window) -> Value {
    let setting = window.setting.as_str();
    if let Some(field) = &window.read_field {
        let reply = machine
            .respond(&encode(3, &[0xaa, 1, field.page]).unwrap())
            .unwrap()
            .unwrap();
        let value = decode(&reply).unwrap().payload[field.index];
        return json!(if field.mask == 0 {
            value
        } else {
            u8::from(value & field.mask != 0)
        });
    }
    let (page, index) = match setting {
        "fan_speed" => (1, 8),
        "water_grade" => (1, 10),
        "operation_mode" => (1, 34),
        "speaker_volume" => (1, 11),
        "do_not_disturb" => (0x90, 3),
        "CarpetSensorModeControl" => (0xab, 3),
        "MopDockMopWashTemperatureControl" => (1, 55),
        "MopDockMopDryingTimeControl" => (0x94, 3),
        "AutoEmptyDockAutoEmptyIntervalControl" => (1, 28),
        "AutoEmptyDockAutoEmptyDurationControl" => (1, 59),
        "CleanRouteControl" => (0xaa, 3),
        _ => panic!("Unknown setting {setting}"),
    };
    let reply = machine
        .respond(&encode(3, &[0xaa, 1, page]).unwrap())
        .unwrap()
        .unwrap();
    let raw = decode(&reply).unwrap().payload;
    match setting {
        "do_not_disturb" => json!(&raw[index..index + 5]),
        "CarpetSensorModeControl" => json!(&raw[index..index + 2]),
        "AutoEmptyDockAutoEmptyIntervalControl" => json!([raw[index], u8::from(raw[70] & 2 != 0)]),
        _ => json!(raw[index]),
    }
}

async fn verify_modeled_rest_readback(r: &Rig, machine: &mut Machine, window: &Window, name: &str) {
    let poll = machine
        .respond(&encode(3, &[0xaa, 1, 1]).unwrap())
        .unwrap()
        .unwrap();
    r.state.send_replace(Some(Snapshot::parse(&poll).unwrap()));
    for page in [0x90, 0x93, 0x94, 0xaa, 0xab] {
        let bytes = machine
            .respond(&encode(3, &[0xaa, 1, page]).unwrap())
            .unwrap()
            .unwrap();
        r.pages
            .lock()
            .unwrap()
            .insert(page, decode(&bytes).unwrap().payload.to_vec());
    }
    let observed = if name.ends_with("/preset") {
        let (_, attrs) = r
            .request(Method::GET, "/api/v2/robot/state/attributes", Value::Null)
            .await;
        attrs
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["type"] == window.setting)
            .unwrap()["value"]
            .clone()
    } else {
        let response = r.get(name).await;
        if let Some(id) = &window.quirk_id {
            response
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["id"] == *id)
                .unwrap()["value"]
                .clone()
        } else if name == "DoNotDisturbCapability" {
            json!({"enabled":response["enabled"],"start":response["start"],"end":response["end"]})
        } else {
            assert_eq!(response.as_object().unwrap().len(), 1);
            response
                .as_object()
                .unwrap()
                .values()
                .next()
                .unwrap()
                .clone()
        }
    };
    assert_eq!(observed, window.readback, "{name}");
}

#[tokio::test]
async fn replay_installed_setting_windows_through_rest_and_firmware() {
    let archive = include_str!("../../../../fixtures/captures/C12/first-run/windows.jsonl");
    assert_eq!(
        replay(archive).await,
        (
            24,
            17,
            std::collections::BTreeMap::from([(200, 22), (404, 26), (500, 20)])
        )
    );
}

async fn replay(archive: &str) -> (usize, usize, std::collections::BTreeMap<u16, usize>) {
    let scenario: Scenario =
        serde_json::from_value(json!({"steps":[{"poll":1,"work_status":18,"battery":99}]}))
            .unwrap();
    let mut machine = Machine::new(scenario).unwrap();
    let mut frame_pairs = 0;
    let mut firmware_readbacks = 0;
    let mut response_counts = std::collections::BTreeMap::new();
    for line in archive.lines() {
        let window: Window = serde_json::from_str(line).unwrap();
        *response_counts.entry(window.http).or_insert(0) += 1;
        let r = Rig::new();
        if let Some(enabled) = window.ai_recognition_enabled {
            r.status_byte(53, u8::from(enabled) * 32);
        }
        for page in &window.preparation {
            let id = u8::from_str_radix(&page.page, 16).unwrap();
            let mut payload = vec![0xaa, page.prefix_byte.unwrap_or(1), id];
            payload.extend_from_slice(&page.values);
            if let Some(original) = &page.hex {
                assert_eq!(encode(3, &payload).unwrap(), unhex(original));
            }
            r.pages.lock().unwrap().insert(id, payload);
        }
        let (name, body) = request(&window);
        let url = format!("/api/v2/robot/capabilities/{name}");
        let (code, result) = r.request(Method::PUT, &url, body).await;
        assert_eq!(code.as_u16(), window.http, "{name}");
        tokio::task::yield_now().await;
        let packets = r.packets.lock().unwrap().clone();
        if window.http != 200 {
            assert!(packets.is_empty() && window.settings.is_empty(), "{name}");
            assert_eq!(window.readback, window.initial, "{name}");
            if window.http == 500 {
                assert_eq!(result, json!("Invalid action"));
            }
            continue;
        }
        assert_eq!(window.readback, window.requested, "{name}");
        let writes: Vec<_> = packets.iter().filter(|p| p.len() > 3).collect();
        let captured: Vec<_> = window
            .settings
            .iter()
            .filter(|f| f.direction == "to-firmware")
            .collect();
        assert_eq!(writes.len(), captured.len(), "{name}");
        assert_eq!(window.settings.len(), writes.len() * 2, "{name}");
        let mut last_ack = 0;
        for (payload, frame) in writes.into_iter().zip(captured) {
            frame_pairs += 1;
            let encoded = encode(2, payload).unwrap();
            assert_eq!(encoded, unhex(&frame.hex), "{name}");
            let ack = window
                .settings
                .iter()
                .find(|f| f.direction == "from-firmware" && f.nonce == frame.nonce)
                .unwrap();
            assert!(ack.ms >= frame.ms);
            last_ack = ack.ms;
            assert_eq!(
                machine.respond(&encoded).unwrap().unwrap(),
                unhex(&ack.hex),
                "{name}"
            );
        }
        verify_modeled_rest_readback(&r, &mut machine, &window, &name).await;
        if let Some(sample) = window.samples.iter().rev().find(|s| s.ms > last_ack) {
            firmware_readbacks += 1;
            assert_eq!(modeled_value(&mut machine, &window), sample.value, "{name}");
        }
    }
    (frame_pairs, firmware_readbacks, response_counts)
}

#[tokio::test]
async fn replay_corrected_switch_requests() {
    let archive = include_str!("../../../../fixtures/captures/C12/corrected-run/switches.jsonl");
    assert_eq!(
        replay(archive).await,
        (20, 19, std::collections::BTreeMap::from([(200, 20)]))
    );
}

#[tokio::test]
async fn replay_corrected_quirk_requests() {
    let archive = include_str!("../../../../fixtures/captures/C12/corrected-run/quirks.jsonl");
    assert_eq!(
        replay(archive).await,
        (26, 10, std::collections::BTreeMap::from([(200, 26)]))
    );
}
