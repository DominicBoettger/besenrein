//! Replay installed HA protocol observations through the actual MQTT publishers.
use super::*;

const NODE: &str = "SyntheticCaptureRobot";
const BROKER_CAPTURE: &str = include_str!("../../../fixtures/captures/C4/messages.jsonl");
const FIRMWARE_CAPTURE: &str = include_str!("../../../fixtures/captures/C7/idle-polls.jsonl");

fn records(text: &str) -> Vec<Value> {
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}
fn idle_state() -> Snapshot {
    let frame = records(FIRMWARE_CAPTURE)
        .into_iter()
        .find(|v| v["direction"] == "from-firmware")
        .unwrap();
    let wire = frame["frame_hex"]
        .as_str()
        .unwrap()
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect::<Vec<_>>();
    Snapshot::parse(&wire).unwrap()
}

fn synthetic_map() -> MapSnapshot {
    let layers = (1..=9)
        .map(|id| {
            let mut meta = json!({"segmentId":id.to_string()});
            if id != 9 {
                meta["name"] = json!(format!("Room {id}"));
            }
            json!({"type":"segment","metaData":meta})
        })
        .collect::<Vec<_>>();
    MapSnapshot {
        json: Arc::new(json!({"layers":layers})),
        left: 0,
        bottom: 0,
        width: 10,
        height: 10,
    }
}

fn publications(rx: &flume::Receiver<rumqttc::Request>) -> BTreeMap<String, Value> {
    rx.try_iter()
        .filter_map(|r| {
            if let rumqttc::Request::Publish(p) = r {
                if p.topic.contains("/MapData/map-data") {
                    return None;
                }
                assert!(p.retain, "{}", p.topic);
                let json = serde_json::from_slice(&p.payload).unwrap_or(Value::Null);
                Some((p.topic, json))
            } else {
                None
            }
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn captured_discovery_and_docked_state_match_the_publishers() {
    let capture = records(BROKER_CAPTURE);
    let replayed: Vec<_> = capture
        .iter()
        .filter(|r| r["kind"] == "broker_replay_on_subscribe")
        .collect();
    let live: Vec<_> = capture.iter().filter(|r| r["kind"] == "live").collect();
    assert_eq!((replayed.len(), live.len()), (36, 4));
    let wifi_topic = format!("valetudo/{NODE}/hass/{NODE}_sensor_WifiConfigurationCapability");
    let wifi = Arc::new(std::sync::Mutex::new(
        replayed.iter().find(|r| r["topic"] == wifi_topic).unwrap()["payload"]["attributes"]
            .clone(),
    ));
    let api_wifi = wifi.clone();
    let mut h = harness(
        Router::new()
            .route("/api/v2/events", get(|| async { Json(json!([])) }))
            .route("/api/v2/favorites", get(|| async { Json(json!([])) }))
            .route(
                "/api/v2/robot/capabilities/WifiConfigurationCapability",
                get(move || {
                    let details = api_wifi.lock().unwrap().clone();
                    async move { Json(json!({"details":details})) }
                }),
            ),
    );
    // A retained broker record alone cannot identify the active optional capability list.
    // Exercise the full catalog here, and verify the migration filter separately.
    h.ctx.config=Arc::new(load(&json!({"mqtt":{"identity":{"identifier":NODE},"optionalExposedCapabilities":discovery::OPTIONAL},
        "valetudo":{"customizations":{"friendlyName":"Robot"}}})).unwrap());
    h.state.send_replace(Some(idle_state()));
    h.map.send_replace(Some(synthetic_map()));
    let (tx, rx) = flume::bounded(200);
    let client = AsyncClient::from_senders(tx);
    let publisher = tokio::spawn(mqtt::publish(h.ctx.clone(), client.clone()));
    let ctx = h.ctx.clone();
    let diagnostics = tokio::spawn(async move { diagnostics::publish(&ctx, client).await });
    tokio::task::yield_now().await;
    let mut actual = publications(&rx);
    let mut configs = 0;
    for record in replayed {
        assert_eq!(record["retain"], true);
        let key = record["topic"].as_str().unwrap();
        let mut expected = record["payload"].clone();
        if key.starts_with("homeassistant/") {
            configs += 1;
            assert_eq!(expected["device"]["sw_version"], "2026.02.0");
            expected["device"]["sw_version"] = json!(update::VERSION);
        }
        assert_eq!(actual.remove(key).as_ref(), Some(&expected), "{key}");
    }
    assert_eq!(configs, 23);
    assert_eq!(
        actual
            .remove(&format!(
                "homeassistant/binary_sensor/{NODE}/{NODE}_iot_node_healthy/config"
            ))
            .unwrap(),
        json!({"name":"Firmware client (iot_node) healthy","device_class":"connectivity","entity_category":"diagnostic","expire_after":35,"unique_id":format!("{NODE}_iot_node_healthy"),"device":{"identifiers":[NODE]},"state_topic":format!("{}/VendorGuard/healthy",h.ctx.config.base())})
    );
    for (kind, key, name) in [
        ("switch", "enabled", "Night volume schedule"),
        ("number", "volume", "Night volume"),
    ] {
        let id = format!("{NODE}_quiet_{key}");
        let state = format!("{}/QuietVolume/{key}", h.ctx.config.base());
        let mut gold = json!({"name":name,"unique_id":id,"device":{"identifiers":[NODE]},"entity_category":"config","state_topic":state,"command_topic":format!("{state}/set")});
        if kind == "number" {
            gold["min"] = json!(0);
            gold["max"] = json!(100);
            gold["step"] = json!(1);
            gold["unit_of_measurement"] = json!("%");
        }
        assert_eq!(
            actual.remove(&format!("homeassistant/{kind}/{NODE}/{id}/config")),
            Some(gold)
        );
    }
    let extras: Vec<_> = actual
        .keys()
        .filter(|s| s.starts_with("homeassistant/"))
        .collect();
    assert_eq!(
        extras,
        vec![&format!("homeassistant/update/{NODE}/{NODE}_update/config")]
    );
    for pair in live.as_chunks::<2>().0.iter() {
        let change = &pair[0]["payload"];
        assert_eq!(pair[0]["topic"], wifi_topic);
        wifi.lock().unwrap()["signal"] = change["state"].clone();
        time::advance(Duration::from_secs(30)).await;
        tokio::task::yield_now().await;
        let messages = publications(&rx);
        for record in pair {
            let key = record["topic"].as_str().unwrap();
            assert_eq!(record["retain"], false);
            assert_eq!(messages.get(key), Some(&record["payload"]), "{key}");
        }
    }
    publisher.abort();
    diagnostics.abort();
}

#[tokio::test(start_paused = true)]
async fn migrated_visibility_and_map_controls_apply_to_publications() {
    for (ha, maps) in [(false, true), (true, false)] {
        let mut h =
            harness(Router::new().route("/api/v2/favorites", get(|| async { Json(json!([])) })));
        h.ctx.config=Arc::new(load(&json!({"mqtt":{"interfaces":{"homeassistant":{"enabled":ha}},
            "customizations":{"provideMapData":maps},"optionalExposedCapabilities":["SpeakerVolumeControlCapability"]}})).unwrap());
        h.state.send_replace(Some(idle_state()));
        h.map.send_replace(Some(synthetic_map()));
        let (tx, rx) = flume::bounded(200);
        let task = tokio::spawn(mqtt::publish(h.ctx.clone(), AsyncClient::from_senders(tx)));
        tokio::task::yield_now().await;
        let messages: BTreeMap<_, _> = rx
            .try_iter()
            .filter_map(|r| match r {
                rumqttc::Request::Publish(p) => Some((p.topic, p.payload)),
                _ => None,
            })
            .collect();
        let base = h.ctx.config.base();
        assert_eq!(
            !messages[&format!("{base}/MapData/map-data")].is_empty(),
            maps
        );
        assert!(messages.contains_key(&format!("{base}/SpeakerVolumeControlCapability/value")));
        assert!(!messages.contains_key(&format!("{base}/KeyLockCapability/enabled")));
        assert_eq!(messages.keys().any(|s| s.starts_with("homeassistant/")), ha);
        assert_eq!(messages.keys().any(|s| s.contains("/hass/")), ha);
        assert_eq!(
            messages.contains_key(&format!("{base}/MapData/map-data-hass")),
            ha
        );
        task.abort();
    }
}
