use crate::config::Settings;
use besenrein_firmware::{Driver, RobotDriver};
use mdns_sd::{ServiceDaemon, ServiceInfo};
use std::collections::HashMap;

pub(crate) fn enabled(config: &serde_json::Value) -> bool {
    config
        .pointer("/networkAdvertisement/enabled")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(true)
}

pub(crate) fn records(settings: &Settings, port: u16) -> mdns_sd::Result<Vec<ServiceInfo>> {
    let mut txt = HashMap::from([
        ("id".to_string(), settings.id.clone()),
        ("model".into(), Driver::MODEL.into()),
        ("manufacturer".into(), Driver::MANUFACTURER.into()),
        ("version".into(), besenrein_api::SERVICE_VERSION.into()),
    ]);
    if settings.friendly_name != settings.id {
        txt.insert("name".into(), settings.friendly_name.clone());
    }
    let host = format!("valetudo-{}.local.", settings.id.to_ascii_lowercase());
    [("_http._tcp.local.", " Web"), ("_valetudo._tcp.local.", "")]
        .iter()
        .map(|(kind, suffix)| {
            let instance = format!("Valetudo {}{suffix}", settings.id);
            let mut service =
                ServiceInfo::new(kind, &instance, &host, "", port, txt.clone())?.enable_addr_auto();
            service.set_requires_probe(false);
            Ok(service)
        })
        .collect()
}

pub struct Advertisement(ServiceDaemon);

impl Advertisement {
    pub fn start(settings: &Settings, port: u16) -> mdns_sd::Result<Self> {
        let records = records(settings, port)?;
        let handle = Self(ServiceDaemon::new()?);
        for record in records {
            handle.0.register(record)?;
        }
        Ok(handle)
    }
}
impl Drop for Advertisement {
    fn drop(&mut self) {
        let _ = self.0.shutdown();
    }
}
