//! Modified Rust adaptation of Valetudo protocol or compatibility behavior. See NOTICE.
use axum::{Router, body::Body, http::Request};
use serde_json::{Value, json};
use tower::ServiceExt;

pub type Action = (String, Value);
pub const EVENT_INTERACTION: &str = "ValetudoEvents/valetudo_events/interact/set";

fn favorite(topic: &str, text: &str) -> Option<Action> {
    if let Some(key) = topic.strip_prefix("favorites/")?.strip_suffix("/start") {
        if key.len() == 36
            && key.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
            && text == "START"
        {
            return Some((format!("/api/v2/favorites/{key}/start"), Value::Null));
        }
        return None;
    }
    None
}

pub fn command(topic: &str, text: &str, id: &str) -> Option<Action> {
    if topic.starts_with("QuietVolume/") {
        let patch = match (topic, text) {
            ("QuietVolume/enabled/set", "ON") => json!({"enabled":true}),
            ("QuietVolume/enabled/set", "OFF") => json!({"enabled":false}),
            ("QuietVolume/volume/set", num) => {
                json!({"quietVolume":num.parse::<u8>().ok().filter(|v|*v<=100)?})
            }
            _ => return None,
        };
        return Some(("/api/v2/valetudo/config/quiet-volume".into(), patch));
    }
    if topic == EVENT_INTERACTION {
        let body: Value = serde_json::from_str(text).ok()?;
        let key = body["id"].as_str()?;
        if key.is_empty()
            || key.len() > 128
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return None;
        }
        return Some((
            format!("/api/v2/events/{key}/interact"),
            json!({"interaction":body["interaction"].as_str()?}),
        ));
    }
    if topic.starts_with("favorites/") {
        return favorite(topic, text);
    }
    let cap = "/api/v2/robot/capabilities";
    if topic == format!("hass/{id}_vacuum/command")
        || topic == "BasicControlCapability/operation/set"
    {
        if text == "LOCATE" {
            return Some((
                format!("{cap}/LocateCapability"),
                json!({"action":"locate"}),
            ));
        }
        if !matches!(text, "START" | "STOP" | "PAUSE" | "HOME") {
            return None;
        }
        return Some((
            format!("{cap}/BasicControlCapability"),
            json!({"action":text.to_ascii_lowercase()}),
        ));
    }
    let mut parts = topic.split('/');
    let name = parts.next()?;
    let prop = parts.next()?;
    if parts.next() != Some("set") || parts.next().is_some() {
        return None;
    }
    let mut path = format!("{cap}/{name}");
    let body = match (name, prop) {
        ("ZoneCleaningCapability", "start") => {
            let mut input: Value = serde_json::from_str(text).ok()?;
            if input.is_array() {
                input = json!({"zones":input});
            }
            input
                .as_object_mut()?
                .insert("action".into(), json!("clean"));
            input
        }
        ("MapSegmentationCapability", "clean") => {
            let mut input: Value = serde_json::from_str(text).ok()?;
            input
                .as_object_mut()?
                .insert("action".into(), json!("start_segment_action"));
            for id in input["segment_ids"].as_array_mut()? {
                if let Some(n) = id.as_u64() {
                    *id = json!(n.to_string());
                }
            }
            input
        }
        (
            "FanSpeedControlCapability"
            | "OperationModeControlCapability"
            | "WaterUsageControlCapability",
            "preset",
        ) => {
            path.push_str("/preset");
            json!({"name":text})
        }
        (
            "KeyLockCapability"
            | "ObstacleAvoidanceControlCapability"
            | "PetObstacleAvoidanceControlCapability"
            | "CarpetModeControlCapability",
            "enabled",
        ) => {
            let action = match text {
                "ON" => "enable",
                "OFF" => "disable",
                _ => return None,
            };
            json!({"action":action})
        }
        ("LocateCapability", "locate") if text == "PERFORM" => json!({"action":"locate"}),
        ("AutoEmptyDockManualTriggerCapability", "trigger") if text == "PERFORM" => {
            json!({"action":"trigger"})
        }
        ("SpeakerVolumeControlCapability", "value") => {
            json!({"action":"set_volume","value":text.parse::<u8>().ok()?})
        }
        ("CarpetSensorModeControlCapability", "mode") => json!({"mode":text}),
        _ => return None,
    };
    Some((path, body))
}

pub async fn dispatch(router: &Router, (path, body): Action) -> bool {
    let method = if path.starts_with("/api/v2/favorites/") {
        "POST"
    } else {
        "PUT"
    };
    let req = Request::builder()
        .extension(besenrein_api::BrokerCommand)
        .method(method)
        .uri(path)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .expect("validated command path");
    router
        .clone()
        .oneshot(req)
        .await
        .is_ok_and(|res| res.status().is_success())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_both_zone_contracts_and_segment_order() {
        let array = r#"[{"points":{"pA":{"x":12,"y":15}}}]"#;
        let wrapped = format!(r#"{{"zones":{array},"iterations":2}}"#);
        let a = command("ZoneCleaningCapability/start/set", array, "id").unwrap();
        let b = command("ZoneCleaningCapability/start/set", &wrapped, "id").unwrap();
        assert_eq!(a.1["zones"], b.1["zones"]);
        assert_eq!(b.1["iterations"], 2);
        let room = command(
            "MapSegmentationCapability/clean/set",
            r#"{"segment_ids":[3,"2"],"customOrder":true}"#,
            "id",
        )
        .unwrap();
        assert_eq!(room.1["segment_ids"], json!(["3", "2"]));
        assert_eq!(room.1["customOrder"], true);
        assert!(command("KeyLockCapability/enabled/set", "true", "id").is_none());
    }
}
