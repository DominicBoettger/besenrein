use crate::mqtt::{Context, read_api};
use besenrein_firmware::{Driver, RobotDriver};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use tokio::time::{Duration, interval};

/// Auxiliary requests have their own publisher so a slow read cannot delay loss of availability.
pub async fn publish(
    ctx: &Context,
    client: rumqttc::AsyncClient,
) -> Result<(), rumqttc::ClientError> {
    tokio::select! {
        result=publish_guard(ctx,client.clone())=>result,
        result=publish_events(ctx,client.clone())=>result,
        result=publish_firmware_diagnostics(ctx,client)=>result,
    }
}

async fn publish_guard(
    ctx: &Context,
    client: rumqttc::AsyncClient,
) -> Result<(), rumqttc::ClientError> {
    let client = crate::mqtt::Publisher(client);
    let base = ctx.config.base();
    let mut timer = interval(Duration::from_secs(5));
    let mut previous = None;
    let mut quiet_state = None;
    loop {
        timer.tick().await;
        let next = Driver::quiet_settings(&ctx.quiet);
        if quiet_state != Some(next) {
            for (k, v) in [
                ("enabled", if next.0 { "ON" } else { "OFF" }.to_owned()),
                ("volume", next.1.to_string()),
            ] {
                client
                    .publish(
                        format!("{base}/QuietVolume/{k}"),
                        rumqttc::QoS::AtLeastOnce,
                        true,
                        v,
                    )
                    .await?;
            }
            quiet_state = Some(next);
        }
        let Some(report) = besenrein_api::vendor_guard_report() else {
            continue;
        };
        if let Some(present) = report["present"].as_bool() {
            client
                .publish(
                    format!("{base}/VendorGuard/healthy"),
                    rumqttc::QoS::AtLeastOnce,
                    false,
                    if present { "ON" } else { "OFF" },
                )
                .await?;
        }
        let seq = report["sequence"].as_u64().unwrap_or(0);
        if seq > 0 && previous != Some(seq) {
            client
                .publish(
                    format!("{base}/VendorGuard/event"),
                    rumqttc::QoS::AtLeastOnce,
                    false,
                    report.to_string(),
                )
                .await?;
        }
        previous = Some(seq);
    }
}

pub(crate) async fn publish_events(
    ctx: &Context,
    client: rumqttc::AsyncClient,
) -> Result<(), rumqttc::ClientError> {
    let client = crate::mqtt::Publisher(client);
    let mut updates = ctx.event_updates.clone();
    let base = ctx.config.base();
    let count_topic = format!("hass/{}_sensor_ValetudoEvents", ctx.config.id);
    let mut previous = None;
    loop {
        updates.borrow_and_update();
        if let Some(Value::Array(events)) = read_api(&ctx.router, "/api/v2/events").await {
            let pending: BTreeMap<_, _> = events
                .iter()
                .filter(|e| e["processed"] != true)
                .filter_map(|e| Some((e["id"].as_str()?, e)))
                .collect();
            let count = pending.len();
            let encoded = json!(pending).to_string();
            if previous.as_ref() != Some(&encoded) {
                client
                    .publish(
                        format!("{base}/ValetudoEvents/valetudo_events"),
                        rumqttc::QoS::AtLeastOnce,
                        true,
                        encoded.clone(),
                    )
                    .await?;
                if crate::discovery::exposed(&ctx.config, &count_topic) {
                    client
                        .publish(
                            format!("{base}/{count_topic}"),
                            rumqttc::QoS::AtLeastOnce,
                            true,
                            count.to_string(),
                        )
                        .await?;
                }
                previous = Some(encoded);
            }
        }
        if updates.changed().await.is_err() {
            return Ok(());
        }
    }
}

async fn publish_firmware_diagnostics(
    ctx: &Context,
    client: rumqttc::AsyncClient,
) -> Result<(), rumqttc::ClientError> {
    let client = crate::mqtt::Publisher(client);
    let mut timer = interval(Duration::from_secs(30));
    let mut prev = BTreeMap::new();
    let mut fresh = ctx.state.clone();
    loop {
        tokio::select! {
            _=timer.tick()=>{},
            changed=fresh.changed()=>{
                if changed.is_err(){return Ok(());}
                if fresh.borrow_and_update().is_none(){prev.clear();timer.reset_immediately();}
                continue;
            }
        }
        if fresh.borrow().is_none() {
            continue;
        }
        let base = ctx.config.base();
        let mut topics = BTreeMap::new();
        let mut read = |key: &str, v: Option<String>| {
            topics.insert(key.to_owned(), v.unwrap_or_default());
        };
        let limit = Duration::from_secs(3);
        for (cap, suffix, key) in [
            ("CarpetModeControlCapability", "enabled", "enabled"),
            ("CarpetSensorModeControlCapability", "mode", "mode"),
        ] {
            let body = tokio::time::timeout(
                limit,
                read_api(&ctx.router, &format!("/api/v2/robot/capabilities/{cap}")),
            )
            .await
            .ok()
            .flatten();
            let value = body.and_then(|b| match b.get(key)? {
                Value::Bool(on) => Some(if *on { "ON" } else { "OFF" }.into()),
                v => v.as_str().map(str::to_owned),
            });
            read(&format!("{cap}/{suffix}"), value);
        }
        let wifi = tokio::time::timeout(
            limit,
            read_api(
                &ctx.router,
                "/api/v2/robot/capabilities/WifiConfigurationCapability",
            ),
        )
        .await
        .ok()
        .flatten();
        let details = wifi.as_ref().and_then(|v| v["details"].as_object());
        let signal = details
            .and_then(|d| d.get("signal"))
            .and_then(Value::as_i64);
        read(
            "WifiConfigurationCapability/signal",
            signal.map(|dbm| dbm.to_string()),
        );
        let wifi_state = signal.zip(details).map(|(dbm, d)| json!({
            "state": dbm,
            "attributes":{"signal":dbm,"ssid":d.get("ssid"),"ips":d.get("ips"),"frequency":d.get("frequency")}
        }).to_string());
        read(
            &format!("hass/{}_sensor_WifiConfigurationCapability", ctx.config.id),
            wifi_state,
        );
        if fresh.borrow().is_none() {
            continue;
        }
        for (topic, value) in &topics {
            if crate::discovery::exposed(&ctx.config, topic) && prev.get(topic) != Some(value) {
                client
                    .publish(
                        format!("{base}/{topic}"),
                        rumqttc::QoS::AtLeastOnce,
                        true,
                        value.clone(),
                    )
                    .await?;
            }
        }
        prev = topics;
    }
}
