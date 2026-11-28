//! Modified Rust adaptation of Valetudo protocol or compatibility behavior. See NOTICE.
use crate::config::Settings;
use serde_json::{Value, json};
use std::collections::BTreeMap;

use besenrein_firmware::{Driver, RobotDriver};
const TEMPLATE: &str = Driver::DISCOVERY_TEMPLATE;
pub(crate) const OPTIONAL: &[&str] = Driver::OPTIONAL_CAPABILITIES;
pub fn exposed(cfg: &Settings, topic: &str) -> bool {
    if (topic.starts_with("hass/") || topic.starts_with("homeassistant/")) && !cfg.home_assistant()
    {
        return false;
    }
    let Some(list) = cfg
        .document
        .pointer("/mqtt/optionalExposedCapabilities")
        .and_then(Value::as_array)
    else {
        return true;
    };
    let capability = topic.split(['/', '_']).find(|part| OPTIONAL.contains(part));
    capability.is_none_or(|name| list.iter().any(|v| v == name))
}

/// Include previously enabled entities when retiring an entire identity.
pub fn all_topics(settings: &Settings) -> impl Iterator<Item = String> + '_ {
    let catalog: BTreeMap<String, Value> =
        serde_json::from_str(TEMPLATE).expect("validated discovery catalog");
    catalog
        .into_keys()
        .map(|topic| topic.replace("FixtureRobot", &settings.id))
}

pub fn discovery(settings: &Settings) -> BTreeMap<String, Value> {
    let mut templates: BTreeMap<String, Value> =
        serde_json::from_str(TEMPLATE).expect("validated discovery catalog");
    let instantiate = |s: &str| {
        s.replace("fixtureprefix", &settings.prefix)
            .replace("fixturerobot", &settings.id.to_ascii_lowercase())
            .replace("FixtureRobot", &settings.id)
    };
    let mut output = BTreeMap::new();
    for (topic, payload) in &mut templates {
        if !exposed(settings, topic) {
            continue;
        }
        for val in payload
            .as_object_mut()
            .expect("discovery object")
            .values_mut()
        {
            if let Some(s) = val.as_str() {
                *val = json!(instantiate(s));
            }
        }
        payload["device"] = json!({"identifiers":[settings.id],"manufacturer":"Valetudo","model":Driver::DISCOVERY_MODEL,
            "name":settings.friendly_name,"sw_version":besenrein_api::SERVICE_VERSION,"configuration_url":format!("http://valetudo-{}.local",settings.id.to_ascii_lowercase())});
        output.insert(instantiate(topic), payload.take());
    }
    output
}

pub fn quiet(cfg: &Settings) -> [(String, Value); 2] {
    [("switch","enabled","Night volume schedule"),("number","volume","Night volume")].map(|(kind,key,name)|{
        let id=format!("{}_quiet_{key}",cfg.id);
        let topic=format!("{}/QuietVolume/{key}",cfg.base());
        let mut body=json!({"name":name,"unique_id":id,"device":{"identifiers":[cfg.id]},"entity_category":"config","state_topic":topic,"command_topic":format!("{topic}/set")});
        if kind=="number"{body["min"]=json!(0);body["max"]=json!(100);body["step"]=json!(1);body["unit_of_measurement"]=json!("%");}
        (format!("homeassistant/{kind}/{}/{id}/config",cfg.id),body)
    })
}
pub fn vendor_guard(cfg: &Settings) -> (String, Value) {
    let (suffix, name) = Driver::GUARD_SENSOR;
    let id = format!("{}_{suffix}", cfg.id);
    (
        format!("homeassistant/binary_sensor/{}/{id}/config", cfg.id),
        json!({"name":name,"unique_id":id,"device":{"identifiers":[cfg.id]},"device_class":"connectivity","entity_category":"diagnostic","expire_after":35,"state_topic":format!("{}/VendorGuard/healthy",cfg.base())}),
    )
}

pub fn favorite(settings: &Settings, id: &str, name: &str) -> (String, Value) {
    let topic = format!("homeassistant/button/{}/{id}/config", settings.id);
    (
        topic,
        json!({"name":name,"unique_id":id,"device":{"identifiers":[settings.id]},
        "availability_topic":format!("{}/$state",settings.base()),"payload_available":"ready","payload_not_available":"lost",
        "command_topic":format!("{}/favorites/{id}/start",settings.base()),"payload_press":"START"}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_optional_list_filters_discovery_and_commands() {
        let mut cfg = Settings::load(true, "".as_ref()).unwrap();
        cfg.document["mqtt"]["optionalExposedCapabilities"] = json!(["KeyLockCapability"]);
        let catalog = discovery(&cfg);
        assert!(catalog.keys().any(|k| k.contains("KeyLockCapability")));
        assert!(
            !catalog
                .keys()
                .any(|k| k.contains("CarpetModeControlCapability"))
        );
        assert!(exposed(&cfg, "KeyLockCapability/enabled/set"));
        assert!(!exposed(&cfg, "CarpetModeControlCapability/enabled/set"));
        assert!(exposed(&cfg, "BasicControlCapability/operation/set"));
    }
}
