//! Modified Rust adaptation of Valetudo protocol or compatibility behavior. See NOTICE.
use besenrein_firmware::{Driver, RobotDriver, Snapshot};
use serde_json::json;
use std::collections::BTreeMap;

pub fn topics(state: &Snapshot, id: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut put = |key: &str, value: String| {
        out.insert(key.to_owned(), value);
    };
    let ha_state = match Driver::status(state) {
        "manual_control" | "moving" => "cleaning",
        other => other,
    };
    let mut vacuum = json!({"state":ha_state});
    for a in besenrein_api::attributes(state) {
        match a["__class"].as_str() {
            Some("BatteryStateAttribute") => {
                put("BatteryStateAttribute/level", a["level"].to_string())
            }
            Some("StatusStateAttribute") => {
                put(
                    "StatusStateAttribute/status",
                    Driver::status(state).to_owned(),
                );
                put(
                    "StatusStateAttribute/flag",
                    a["flag"].as_str().unwrap_or("none").into(),
                );
                let error = match a.get("error") {
                    Some(e) => {
                        json!({"severity":e["severity"], "subsystem":e["subsystem"], "message":e["message"]})
                    }
                    None => {
                        json!({"severity":{"kind":"none","level":"none"},"subsystem":"none","message":""})
                    }
                };
                let description = if Driver::status(state) == "error" {
                    a["error"]["message"].as_str().unwrap_or("Unknown error")
                } else {
                    "No error"
                };
                put("StatusStateAttribute/error_description", description.into());
                put("StatusStateAttribute/error", error.to_string());
            }
            Some("DockStatusStateAttribute") => put(
                "DockStatusStateAttribute/status",
                a["value"].as_str().unwrap_or("error").into(),
            ),
            Some("AttachmentStateAttribute") => {
                put("AttachmentStateAttribute/mop", a["attached"].to_string())
            }
            Some("PresetSelectionStateAttribute") => {
                let suffix = match a["type"].as_str() {
                    Some("fan_speed") => {
                        vacuum["fan_speed"] = a["value"].clone();
                        "FanSpeedControlCapability/preset"
                    }
                    Some("water_grade") => "WaterUsageControlCapability/preset",
                    Some("operation_mode") => "OperationModeControlCapability/preset",
                    _ => continue,
                };
                if let Some(value) = a["value"].as_str() {
                    put(suffix, value.into());
                }
            }
            _ => (),
        }
    }
    Driver::status_topics(state, &mut put);
    put(&format!("hass/{id}_vacuum/state"), vacuum.to_string());
    out
}
