use super::*;
use axum::{
    Json,
    body::Body,
    http::{Request, StatusCode},
    routing::{get, post, put},
};
use besenrein_driver_j15::{MapSnapshot, Snapshot};
use rumqttc::{AsyncClient, QoS};
use std::collections::BTreeMap;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

fn load(doc: &Value) -> io::Result<Settings> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("config.json");
    fs::write(&path, serde_json::to_vec(doc)?)?;
    Settings::load(false, &path)
}

#[test]
fn configuration_preserves_identity_and_enforces_broker_boundaries() {
    let defaults = load(&json!({})).unwrap();
    assert!(!defaults.mqtt);
    assert_eq!(defaults.prefix, "valetudo");
    assert_eq!(defaults.port, 1883);
    assert!(defaults.credentials.is_none());
    assert!(matches!(defaults.transport, rumqttc::Transport::Tcp));
    let valid = json!({"mqtt":{"enabled":true,"identity":{"identifier":"Unit_1-2"},
        "customizations":{"topicPrefix":"group/robots"},"connection":{
        "host":"127.0.0.1","port":65535,"authentication":{"credentials":{
        "enabled":true,"username":"tester","password":"fixture"}}}},"valetudo":{"customizations":{"friendlyName":"Test robot"}}});
    let cfg = load(&valid).unwrap();
    assert_eq!(cfg.base(), "group/robots/Unit_1-2");
    assert_eq!(cfg.friendly_name, "Test robot");
    assert_eq!((cfg.port, cfg.host.as_str()), (65535, "127.0.0.1"));
    assert_eq!(cfg.credentials, Some(("tester".into(), "fixture".into())));
    for (pointer, invalid_value) in [
        ("/mqtt/identity/identifier", json!("x".repeat(97))),
        ("/mqtt/identity/identifier", json!("bad/identity")),
        ("/mqtt/customizations/topicPrefix", json!("x".repeat(129))),
        ("/mqtt/customizations/topicPrefix", json!("robots/+")),
        ("/mqtt/connection/port", json!(0)),
        ("/mqtt/connection/port", json!(65536)),
        ("/mqtt/connection/host", json!("")),
        (
            "/mqtt/connection/authentication/credentials/username",
            Value::Null,
        ),
        (
            "/mqtt/connection/authentication/credentials/password",
            Value::Null,
        ),
    ] {
        let mut doc = valid.clone();
        *doc.pointer_mut(pointer).unwrap() = invalid_value;
        assert!(load(&doc).is_err(), "{pointer}");
    }
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("config.json");
    assert!(Settings::load(false, &path).is_err());
    assert!(Settings::load(true, &path).unwrap().mqtt);
    fs::write(&path, "{").unwrap();
    assert!(Settings::load(false, &path).is_err());
    fs::write(&path, vec![b' '; 256 * 1024 + 1]).unwrap();
    assert!(Settings::load(false, &path).is_err());
}

#[test]
fn mqtt_tls_verifies_trust_and_client_key_material() {
    let rcgen::CertifiedKey { cert, signing_key } =
        rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let cert = cert.pem();
    let key = signing_key.serialize_pem();
    let tls = |ca: &str, client: Value| {
        json!({"mqtt":{"connection":{
        "tls":{"enabled":true,"ca":ca},"authentication":{"clientCertificate":client}}}})
    };
    for client in [
        Value::Null,
        json!({"enabled":true,"certificate":cert,"key":key}),
    ] {
        assert!(matches!(
            load(&tls(&cert, client)).unwrap().transport,
            rumqttc::Transport::Tls(_)
        ));
    }
    let broken = concat!(
        "-----BEGIN ",
        "CERTIFICATE-----\n&\n-----END CERTIFICATE-----"
    );
    let incomplete = concat!(
        "-----BEGIN ",
        "CERTIFICATE-----\nAQID\n-----END CERTIFICATE-----"
    );
    for ca in ["fixture", broken, incomplete] {
        assert!(load(&tls(ca, Value::Null)).is_err());
    }
    let other = rcgen::KeyPair::generate().unwrap().serialize_pem();
    for client in [
        json!({"enabled":true}),
        json!({"enabled":true,"certificate":cert}),
        json!({"enabled":true,"certificate":broken,"key":key}),
        json!({"enabled":true,"certificate":cert,"key":"invalid"}),
        json!({"enabled":true,"certificate":cert,"key":other}),
    ] {
        assert!(load(&tls(&cert, client)).is_err());
    }
}

#[test]
fn command_translation_preserves_paths_payloads_and_rejects_invalid_inputs() {
    let cmd = |topic, text| commands::command(topic, text, "robot");
    for (topic, text, cap, payload) in [
        (
            "hass/robot_vacuum/command",
            "HOME",
            "BasicControlCapability",
            json!({"action":"home"}),
        ),
        (
            "BasicControlCapability/operation/set",
            "LOCATE",
            "LocateCapability",
            json!({"action":"locate"}),
        ),
        (
            "WaterUsageControlCapability/preset/set",
            "high",
            "WaterUsageControlCapability/preset",
            json!({"name":"high"}),
        ),
        (
            "OperationModeControlCapability/preset/set",
            "mop",
            "OperationModeControlCapability/preset",
            json!({"name":"mop"}),
        ),
        (
            "FanSpeedControlCapability/preset/set",
            "max",
            "FanSpeedControlCapability/preset",
            json!({"name":"max"}),
        ),
        (
            "KeyLockCapability/enabled/set",
            "OFF",
            "KeyLockCapability",
            json!({"action":"disable"}),
        ),
        (
            "ObstacleAvoidanceControlCapability/enabled/set",
            "ON",
            "ObstacleAvoidanceControlCapability",
            json!({"action":"enable"}),
        ),
        (
            "PetObstacleAvoidanceControlCapability/enabled/set",
            "ON",
            "PetObstacleAvoidanceControlCapability",
            json!({"action":"enable"}),
        ),
        (
            "CarpetModeControlCapability/enabled/set",
            "OFF",
            "CarpetModeControlCapability",
            json!({"action":"disable"}),
        ),
        (
            "LocateCapability/locate/set",
            "PERFORM",
            "LocateCapability",
            json!({"action":"locate"}),
        ),
        (
            "AutoEmptyDockManualTriggerCapability/trigger/set",
            "PERFORM",
            "AutoEmptyDockManualTriggerCapability",
            json!({"action":"trigger"}),
        ),
        (
            "SpeakerVolumeControlCapability/value/set",
            "42",
            "SpeakerVolumeControlCapability",
            json!({"action":"set_volume","value":42}),
        ),
        (
            "CarpetSensorModeControlCapability/mode/set",
            "ignore",
            "CarpetSensorModeControlCapability",
            json!({"mode":"ignore"}),
        ),
    ] {
        assert_eq!(
            cmd(topic, text),
            Some((format!("/api/v2/robot/capabilities/{cap}"), payload))
        );
    }
    let id = "a0d2f47c-4ef8-49d3-949e-41c4490c5f79";
    let favorite = format!("favorites/{id}/start");
    assert_eq!(
        cmd(&favorite, "START"),
        Some((format!("/api/v2/favorites/{id}/start"), Value::Null))
    );
    for (topic, text) in [
        ("favorites/x/start", "START"),
        (&favorite, "STOP"),
        (
            "favorites/a0d2f47c-4ef8-49d3-949e-41c4490c5f7Z/start",
            "START",
        ),
        ("favorites/missing", "START"),
        ("", ""),
        ("a/b", ""),
        ("a/b/set/c", ""),
        ("a/b/set", ""),
        ("LocateCapability/locate/set", "OFF"),
        ("AutoEmptyDockManualTriggerCapability/trigger/set", "OFF"),
        ("BasicControlCapability/operation/set", "ON"),
        ("SpeakerVolumeControlCapability/value/set", "256"),
        ("ZoneCleaningCapability/start/set", "t"),
        ("ZoneCleaningCapability/start/set", "null"),
        ("MapSegmentationCapability/clean/set", "?"),
        ("MapSegmentationCapability/clean/set", "[]"),
        ("MapSegmentationCapability/clean/set", "{}"),
    ] {
        assert_eq!(cmd(topic, text), None, "{topic}");
    }
}

fn snapshot(status: &str, raw: Vec<u8>) -> Snapshot {
    Snapshot {
        battery: 72,
        status: status.into(),
        raw: raw.into(),
    }
}
#[test]
fn state_publications_follow_firmware_fields_and_remove_absent_fields() {
    let mut raw = vec![0; 69];
    for (idx, value) in [
        (3, 5),
        (8, 2),
        (9, 3),
        (10, 2),
        (11, 52),
        (14, 4),
        (18, 1),
        (22, 0x21),
        (45, 1),
        (50, 128),
        (68, 8),
    ] {
        raw[idx] = value;
    }
    let topics = status::topics(&snapshot("moving", raw.clone()), "robot");
    assert_eq!(topics["StatusStateAttribute/status"], "moving");
    let vacuum: Value = serde_json::from_str(&topics["hass/robot_vacuum/state"]).unwrap();
    assert_eq!(vacuum["state"], "cleaning");
    assert!(vacuum["fan_speed"].is_string());
    for (topic, value) in [
        ("CurrentStatisticsCapability/time", "30960"),
        ("CurrentStatisticsCapability/area", "2590000"),
        ("StatusStateAttribute/error_description", "No error"),
        ("BatteryStateAttribute/level", "72"),
        ("SpeakerVolumeControlCapability/value", "52"),
        ("AttachmentStateAttribute/mop", "true"),
        ("KeyLockCapability/enabled", "ON"),
        ("PetObstacleAvoidanceControlCapability/enabled", "ON"),
        ("ObstacleAvoidanceControlCapability/enabled", "ON"),
    ] {
        assert_eq!(topics[topic], value);
    }
    raw[3] = 9;
    raw[16] = 247;
    raw[17] = 248;
    raw[45] = 0;
    raw.truncate(46);
    let topics = status::topics(&snapshot("error", raw), "robot");
    assert_eq!(
        topics["StatusStateAttribute/error_description"],
        "Unknown error 247-248"
    );
    assert_eq!(topics["KeyLockCapability/enabled"], "OFF");
    assert!(!topics.contains_key("ObstacleAvoidanceControlCapability/enabled"));
    let short = status::topics(&snapshot("idle", vec![]), "robot");
    assert!(!short.contains_key("CurrentStatisticsCapability/time"));
}

#[tokio::test]
async fn router_commands_reports_and_access_policy() {
    let app = Router::new()
        .route(
            "/api/v2/favorites/demo/start",
            post(|| async { StatusCode::NO_CONTENT }),
        )
        .route(
            "/api/v2/robot/capabilities/Example",
            put(|Json(v): Json<Value>| async move {
                assert_eq!(v, json!({"action":"ok"}));
                StatusCode::ACCEPTED
            }),
        )
        .route("/ok", get(|| async { Json(json!({"value":2})) }))
        .route("/bad", get(|| async { "?" }))
        .route("/big", get(|| async { " ".repeat(128 * 1024 + 1) }));
    for path in [
        "/api/v2/favorites/demo/start",
        "/api/v2/robot/capabilities/Example",
    ] {
        assert!(commands::dispatch(&app, (path.to_owned(), json!({"action":"ok"}))).await);
    }
    assert!(!commands::dispatch(&app, ("/missing".into(), Value::Null)).await);
    assert_eq!(mqtt::read_api(&app, "/ok").await, Some(json!({"value":2})));
    for path in ["/missing", "/bad", "not a uri", "/big"] {
        assert_eq!(mqtt::read_api(&app, path).await, None);
    }
    assert!(access(&json!({})).unwrap().block_external);
    for auth in [
        json!({"enabled":true}),
        json!({"enabled":true,"username":"u"}),
    ] {
        assert!(access(&json!({"webserver":{"basicAuth":auth}})).is_err());
    }
    let cfg = json!({"webserver":{"basicAuth":{"enabled":true,"username":"u","password":"p"},"blockExternalAccess":false}});
    let policy = access(&cfg).unwrap();
    assert!(!policy.block_external);
    let secured = protect(app, policy);
    for (auth, status) in [("", 401), ("Basic dTpw", 200), ("Bearer dTpw", 401)] {
        let resp = secured
            .clone()
            .oneshot(
                Request::get("/ok")
                    .header("Authorization", auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), status);
    }
}

#[test]
fn daytime_and_invalid_dnd_windows() {
    let window = |h, m, end_h, end_m| json!({"enabled":true,"start":{"hour":h,"minute":m},"end":{"hour":end_h,"minute":end_m}});
    for (now, expected) in [(60, false), (61, true), (121, true), (122, false)] {
        assert_eq!(dnd_active(&window(1, 1, 2, 2), now), Some(expected));
    }
    assert_eq!(dnd_active(&window(8, 30, 8, 30), 0), Some(true));
    for bad in [
        window(24, 0, 4, 0),
        window(2, 60, 4, 0),
        window(2, 0, 4, 60),
        json!({"enabled":true}),
    ] {
        assert_eq!(dnd_active(&bad, 500), None);
    }
    assert_eq!(dnd_active(&json!({"enabled":false}), 500), Some(false));
}

#[tokio::test]
async fn update_reads_atomic_records_and_serves_both_states() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("update.json");
    let route = update::routes(path.clone());
    assert_eq!(update::latest(&path), None);
    for record in [
        json!({"available":true,"version":""}),
        json!({"available":true,"version":"v".repeat(65)}),
        json!({}),
    ] {
        write_atomic(&path, &serde_json::to_vec(&record).unwrap()).unwrap();
        assert_eq!(update::latest(&path), None);
    }
    fs::write(&path, b"?").unwrap();
    assert_eq!(update::latest(&path), None);
    fs::write(&path, vec![b' '; 4097]).unwrap();
    assert_eq!(update::latest(&path), None);
    for (available, want) in [
        (true, "ValetudoUpdaterApprovalPendingState"),
        (false, "ValetudoUpdaterIdleState"),
    ] {
        write_atomic(
            &path,
            &serde_json::to_vec(&json!({"available":available,"version":"v2"})).unwrap(),
        )
        .unwrap();
        assert_eq!(
            update::latest(&path).unwrap(),
            if available { "v2" } else { update::VERSION }
        );
        let body = mqtt::read_api(&route, "/api/v2/updater/state")
            .await
            .unwrap();
        assert_eq!(body["__class"], want);
        assert_eq!(body["busy"], false);
    }
    assert!(read_limited(&path, 1).is_err());
    assert!(write_atomic(tmp.path(), b"?").is_err());
}

#[test]
fn advertisement_builds_discovery_records_before_network_registration() {
    assert!(advertise::enabled(&json!({})));
    assert!(!advertise::enabled(
        &json!({"networkAdvertisement":{"enabled":false}})
    ));
    for (doc, expected) in [
        (json!({}), None),
        (
            json!({"valetudo":{"customizations":{"friendlyName":"J15"}}}),
            Some("J15"),
        ),
    ] {
        let cfg = load(&doc).unwrap();
        let records = advertise::records(&cfg, 8080).unwrap();
        assert_eq!(records.len(), 2);
        for (record, kind) in records
            .iter()
            .zip(["_http._tcp.local.", "_valetudo._tcp.local."])
        {
            assert_eq!(record.get_port(), 8080);
            assert_eq!(
                record.get_hostname(),
                format!("valetudo-{}.local.", cfg.id.to_ascii_lowercase())
            );
            assert_eq!(record.get_type(), kind);
            assert_eq!(record.get_property_val_str("name"), expected);
        }
    }
}

#[tokio::test]
async fn bounded_http_server_attaches_loopback_peer() {
    let app = protect(
        Router::new().route("/peer", get(|| async { "local client" })),
        access(&json!({})).unwrap(),
    );
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(web::serve(listener, app));
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(b"GET /peer HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut body = String::new();
    stream.read_to_string(&mut body).await.unwrap();
    assert!(body.starts_with("HTTP/1.1 200") && body.ends_with("local client"));
    task.abort();
}

struct Harness {
    _event_notifications: watch::Sender<()>,
    dir: tempfile::TempDir,
    ctx: mqtt::Context,
    state: watch::Sender<Option<Snapshot>>,
    map: watch::Sender<Option<MapSnapshot>>,
}

fn harness(router: Router) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let (state, rx) = watch::channel(None);
    let (map, mrx) = watch::channel(None);
    let settings = load(&json!({"mqtt":{"identity":{"identifier":"Robot"}}})).unwrap();
    let (event_notifications, event_updates) = watch::channel(());
    let ctx = mqtt::Context {
        quiet: besenrein_api::quiet::Quiet::open(
            dir.path(),
            rx.clone(),
            tokio::sync::mpsc::channel(1).0,
        )
        .unwrap(),
        event_updates,
        root: dir.path().to_owned(),
        update_file: dir.path().join("update.json"),
        config: Arc::new(settings),
        state: rx,
        map: mrx,
        router,
    };
    Harness {
        _event_notifications: event_notifications,
        dir,
        ctx,
        state,
        map,
    }
}

fn drain(rx: &flume::Receiver<rumqttc::Request>) -> BTreeMap<String, Vec<u8>> {
    rx.try_iter()
        .filter_map(|req| match req {
            rumqttc::Request::Publish(pubn) => {
                let map_image = pubn.topic.ends_with("MapData/map-data")
                    || pubn.topic.ends_with("MapData/map-data-hass");
                assert_eq!(pubn.retain, !map_image || pubn.payload.is_empty());
                if pubn.topic.ends_with("/$state") || map_image {
                    assert_eq!(pubn.qos, QoS::AtMostOnce);
                } else {
                    assert_eq!(pubn.qos, QoS::AtLeastOnce);
                }
                Some((pubn.topic, pubn.payload.to_vec()))
            }
            rumqttc::Request::Subscribe(s) => {
                for f in s.filters {
                    assert_eq!(f.qos, QoS::AtLeastOnce);
                    assert!(matches!(
                        f.path.as_str(),
                        "valetudo/Robot/+/+/set"
                            | "valetudo/Robot/hass/+/command"
                            | "valetudo/Robot/favorites/+/start"
                            | "valetudo/Robot/ValetudoEvents/valetudo_events/interact/set"
                            | "homeassistant/button/Robot/+/config"
                    ));
                }
                None
            }
            _ => panic!("Unexpected MQTT client request"),
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn retained_publications_follow_map_state_and_favorite_changes() {
    let favorites = Arc::new(std::sync::Mutex::new(json!([
        {"haButton":true,"id":"one","name":"Kitchen"},
        {"haButton":false,"id":"ignored","name":"Hidden"},
        {"haButton":true,"name":"Incomplete"}])));
    let list = favorites.clone();
    let h = harness(Router::new().route(
        "/api/v2/favorites",
        get(move || {
            let out = list.lock().unwrap().clone();
            async move { Json(out) }
        }),
    ));
    let inventory = h.dir.path().join("advertised-buttons.json");
    write_atomic(&inventory, br#"{"obsolete":"Removed"}"#).unwrap();
    let (tx, rx) = flume::bounded(200);
    let task = tokio::spawn(mqtt::publish(h.ctx.clone(), AsyncClient::from_senders(tx)));
    tokio::task::yield_now().await;
    time::advance(Duration::from_millis(1)).await;
    tokio::task::yield_now().await;
    let messages = drain(&rx);
    let prefix = "valetudo/Robot/";
    assert_eq!(messages[&format!("{prefix}$state")], b"lost");
    assert!(messages[&format!("{prefix}MapData/map-data")].is_empty());
    assert!(messages["homeassistant/button/Robot/obsolete/config"].is_empty());
    let cfg: Value =
        serde_json::from_slice(&messages["homeassistant/button/Robot/one/config"]).unwrap();
    assert_eq!(cfg["command_topic"], "valetudo/Robot/favorites/one/start");
    assert_eq!(cfg["name"], "Kitchen");
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&inventory).unwrap()).unwrap(),
        json!({"one":"Kitchen"})
    );
    assert!(messages[&format!("{prefix}update/latest")].is_empty());
    assert_eq!(
        messages[&format!("{prefix}update/installed")],
        update::VERSION.as_bytes()
    );

    let sample = json!({"layers":[{"type":"floor"},{"type":"segment","metaData":{"segmentId":1,"name":"Kitchen"}},{"type":"segment","metaData":{"segmentId":"2"}}]});
    let map = MapSnapshot {
        json: Arc::new(sample),
        left: 0,
        bottom: 0,
        width: 10,
        height: 10,
    };
    h.map.send_replace(Some(map.clone()));
    h.state.send_replace(Some(snapshot("docked", vec![0; 69])));
    tokio::task::yield_now().await;
    let messages = drain(&rx);
    assert_eq!(messages[&format!("{prefix}$state")], b"ready");
    assert_eq!(
        messages[&format!("{prefix}hass/Robot_sensor_MapSegments")],
        b"2"
    );
    let segments: Value =
        serde_json::from_slice(&messages[&format!("{prefix}MapData/segments")]).unwrap();
    assert_eq!(segments, json!({"1":"Kitchen","2":"2"}));

    h.map.send_replace(Some(map.clone()));
    h.state.send_replace(Some(snapshot("idle", vec![])));
    tokio::task::yield_now().await;
    let messages = drain(&rx);
    assert!(messages[&format!("{prefix}KeyLockCapability/enabled")].is_empty());
    assert!(!messages.contains_key(&format!("{prefix}MapData/map-data")));
    let mut moved = map.clone();
    Arc::make_mut(&mut moved.json)["entities"] = json!([]);
    h.map.send_replace(Some(moved));
    tokio::task::yield_now().await;
    assert!(!drain(&rx).contains_key(&format!("{prefix}MapData/map-data")));
    time::advance(Duration::from_millis(100)).await;
    tokio::task::yield_now().await;
    let messages = drain(&rx);
    assert!(messages.contains_key(&format!("{prefix}MapData/map-data")));
    assert!(!messages.contains_key(&format!("{prefix}MapData/segments")));

    let mut different = map;
    different.json = Arc::new(json!({"layers":[]}));
    h.map.send_replace(Some(different));
    time::advance(Duration::from_millis(100)).await;
    tokio::task::yield_now().await;
    assert_eq!(
        drain(&rx)[&format!("{prefix}hass/Robot_sensor_MapSegments")],
        b"0"
    );
    h.state.send_replace(None);
    tokio::task::yield_now().await;
    let messages = drain(&rx);
    assert_eq!(messages[&format!("{prefix}$state")], b"lost");
    assert!(messages[&format!("{prefix}MapData/map-data-hass")].is_empty());

    write_atomic(&h.ctx.update_file, br#"{"available":true,"version":"2"}"#).unwrap();
    *favorites.lock().unwrap() = json!([]);
    time::advance(Duration::from_secs(2)).await;
    tokio::task::yield_now().await;
    let messages = drain(&rx);
    assert!(messages["homeassistant/button/Robot/one/config"].is_empty());
    assert_eq!(messages[&format!("{prefix}update/latest")], b"2");
    time::advance(Duration::from_secs(2)).await;
    tokio::task::yield_now().await;
    assert!(drain(&rx).is_empty());
    drop(h.state);
    assert!(task.await.unwrap().is_err());
}

#[tokio::test(start_paused = true)]
async fn diagnostics_deduplicates_and_republishes_after_reconnect() {
    let values = Arc::new(std::sync::Mutex::new(json!({
        "CarpetModeControlCapability":{"enabled":true},
        "CarpetSensorModeControlCapability":{"mode":"avoid"},
        "WifiConfigurationCapability":{"details":{"signal":-45,"ssid":"fixture","frequency":5500,"ips":[]}}
    })));
    let caps = values.clone();
    let h=harness(Router::new()
        .route("/api/v2/robot/capabilities/{cap}",get(move |axum::extract::Path(cap):axum::extract::Path<String>|{
            let result=caps.lock().unwrap()[cap].clone();
            async move{Json(result)}
        }))
        .route("/api/v2/events",get(|| async{
            Json(json!([{"id":"active","processed":false},{"id":"old","processed":true},{"processed":false}]))
        })));
    let (tx, rx) = flume::bounded(30);
    let ctx = h.ctx.clone();
    let task =
        tokio::spawn(
            async move { diagnostics::publish(&ctx, AsyncClient::from_senders(tx)).await },
        );
    tokio::task::yield_now().await;
    time::advance(Duration::from_millis(1)).await;
    tokio::task::yield_now().await;
    let initial_events = drain(&rx);
    assert_eq!(initial_events.len(), 4);
    assert_eq!(initial_events["valetudo/Robot/QuietVolume/enabled"], b"ON");
    assert_eq!(initial_events["valetudo/Robot/QuietVolume/volume"], b"0");
    h.state.send_replace(Some(snapshot("idle", vec![])));
    tokio::task::yield_now().await;
    let tick = || async {
        time::advance(Duration::from_secs(30)).await;
        tokio::task::yield_now().await;
    };
    tick().await;
    let messages = drain(&rx);
    assert_eq!(
        messages["valetudo/Robot/CarpetModeControlCapability/enabled"],
        b"ON"
    );
    assert_eq!(
        messages["valetudo/Robot/CarpetSensorModeControlCapability/mode"],
        b"avoid"
    );
    assert_eq!(
        initial_events["valetudo/Robot/hass/Robot_sensor_ValetudoEvents"],
        b"1"
    );
    let wifi: Value = serde_json::from_slice(
        &messages["valetudo/Robot/hass/Robot_sensor_WifiConfigurationCapability"],
    )
    .unwrap();
    assert_eq!(wifi["state"], -45);
    let events: Value =
        serde_json::from_slice(&initial_events["valetudo/Robot/ValetudoEvents/valetudo_events"])
            .unwrap();
    assert_eq!(events, json!({"active":{"id":"active","processed":false}}));
    tick().await;
    assert!(drain(&rx).is_empty());
    *values.lock().unwrap() = json!({"CarpetModeControlCapability":{"enabled":false},"CarpetSensorModeControlCapability":{"mode":5}});
    tick().await;
    let messages = drain(&rx);
    assert_eq!(
        messages["valetudo/Robot/CarpetModeControlCapability/enabled"],
        b"OFF"
    );
    assert!(messages["valetudo/Robot/CarpetSensorModeControlCapability/mode"].is_empty());
    assert!(messages["valetudo/Robot/hass/Robot_sensor_WifiConfigurationCapability"].is_empty());
    h.state.send_replace(None);
    tokio::task::yield_now().await;
    tick().await;
    assert!(drain(&rx).is_empty());
    h.state.send_replace(Some(snapshot("idle", vec![])));
    tokio::task::yield_now().await;
    tick().await;
    assert_eq!(drain(&rx).len(), 4);
    drop(h.state);
    task.await.unwrap().unwrap();
}

// Sampling process RSS in a heartbeat updates the global media pressure level.
fn isolated_process(test: &str) -> Option<std::process::Command> {
    const MARKER: &str = "J15_SERVICE_UNIT_TEST";
    if env::var(MARKER).as_deref() == Ok(test) {
        return None;
    }
    let mut command = std::process::Command::new(env::current_exe().unwrap());
    command
        .args(["--exact", &format!("tests_extended::{test}")])
        .env(MARKER, test);
    Some(command)
}

#[tokio::test(start_paused = true)]
async fn heartbeat_requires_fresh_state_and_defaults_to_quiet_if_dnd_is_unknown() {
    if let Some(mut child) =
        isolated_process("heartbeat_requires_fresh_state_and_defaults_to_quiet_if_dnd_is_unknown")
    {
        assert!(child.status().unwrap().success());
        return;
    }
    let h = harness(Router::new().route(
        "/api/v2/robot/capabilities/DoNotDisturbCapability",
        get(|| async { Json(json!({"enabled":false})) }),
    ));
    let health = h.dir.path().join("health.json");
    let read = || {
        let mut v = serde_json::from_slice::<Value>(&fs::read(&health).unwrap()).unwrap();
        assert!(
            v.as_object_mut()
                .unwrap()
                .remove("quietUntil")
                .unwrap()
                .is_number()
        );
        v
    };
    let (send, connected) = watch::channel(false);
    let task = tokio::spawn(heartbeat(h.ctx.clone(), connected, health.clone()));
    let tick = || async {
        time::advance(Duration::from_secs(5)).await;
        tokio::task::yield_now().await;
    };
    tokio::task::yield_now().await;
    tick().await;
    assert_eq!(
        read(),
        json!({"firmware":false,"poll":false,"mqtt":false,"docked":false,"idle":false,"dnd":true})
    );
    h.state.send_replace(Some(snapshot("docked", vec![])));
    send.send_replace(true);
    tick().await;
    assert_eq!(
        read(),
        json!({"firmware":true,"poll":true,"mqtt":true,"docked":true,"idle":true,"dnd":false})
    );
    h.state.send_replace(Some(snapshot("moving", vec![])));
    tick().await;
    assert_eq!(read()["docked"], false);
    assert_eq!(read()["dnd"], true);
    task.abort();
    let mut ctx = h.ctx;
    ctx.router = Router::new();
    h.state.send_replace(Some(snapshot("docked", vec![])));
    let task = tokio::spawn(heartbeat(ctx, send.subscribe(), health.clone()));
    tokio::task::yield_now().await;
    tick().await;
    assert_eq!(read()["dnd"], true);
    task.abort();
}

async fn read_packet(stream: &mut tokio::net::TcpStream) -> (u8, Vec<u8>) {
    let head = stream.read_u8().await.unwrap();
    let mut len = 0;
    for shift in [0, 7, 14, 21] {
        let byte = stream.read_u8().await.unwrap();
        len |= usize::from(byte & 127) << shift;
        if byte & 128 == 0 {
            assert!(len <= 128 * 1024);
            let mut packet = vec![0; len];
            stream.read_exact(&mut packet).await.unwrap();
            return (head, packet);
        }
    }
    panic!("Invalid MQTT length");
}

async fn send_command(
    stream: &mut tokio::net::TcpStream,
    id: u16,
    topic: &str,
    body: &[u8],
    retained: bool,
    expect_tombstone: bool,
) {
    // QoS 1 acknowledgements provide a synchronization point across the socket.
    let mut size = 2 + topic.len() + 2 + body.len();
    let mut packet = vec![0x32 | u8::from(retained)];
    while size >= 128 {
        packet.push(0x80 | (size as u8 & 0x7f));
        size >>= 7;
    }
    packet.push(size as u8);
    packet.extend_from_slice(&(topic.len() as u16).to_be_bytes());
    packet.extend_from_slice(topic.as_bytes());
    packet.extend_from_slice(&id.to_be_bytes());
    packet.extend_from_slice(body);
    stream.write_all(&packet).await.unwrap();
    let mut ack = false;
    let mut removed = !expect_tombstone;
    while !ack || !removed {
        let (head, bytes) = read_packet(stream).await;
        match head >> 4 {
            4 if bytes == id.to_be_bytes() => ack = true,
            3 if head & 6 == 2 => {
                let end = 2 + usize::from(u16::from_be_bytes([bytes[0], bytes[1]]));
                removed |=
                    &bytes[2..end] == topic.as_bytes() && bytes.len() == end + 2 && head & 1 != 0;
                stream
                    .write_all(&[0x40, 2, bytes[end], bytes[end + 1]])
                    .await
                    .unwrap();
            }
            8 => {
                stream
                    .write_all(&[0x90, 3, bytes[0], bytes[1], 1])
                    .await
                    .unwrap();
            }
            _ => {}
        }
    }
}

#[tokio::test]
async fn broker_session_respects_freshness_retain_identity_and_credentials() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (applied, mut received) = tokio::sync::mpsc::channel(8);
    let mut h = harness(Router::new()
        .route("/api/v2/favorites",get(||async{Json(json!([
            {"id":"8877cb9a-fe0d-4385-a29c-281e5432aa1f","haButton":true,"name":"Active"}
        ]))}))
        .route(
        "/api/v2/robot/capabilities/BasicControlCapability",
        put(move |Json(v): Json<Value>| {
            let applied = applied.clone();
            async move {
                applied.send(v).await.unwrap();
                StatusCode::OK
            }
        }),
    ));
    h.ctx.config=Arc::new(load(&json!({"mqtt":{"enabled":true,"identity":{"identifier":"Robot"},"connection":{
        "host":"127.0.0.1","port":addr.port(),"authentication":{"credentials":{"enabled":true,"username":"fixture-user","password":"fixture-pass"}}
    }}})).unwrap());
    let (obsolete, payload) = discovery::favorite(
        &h.ctx.config,
        "7b475733-11f5-408c-a205-a77ede97ac0c",
        "Removed",
    );
    let obsolete_payload = serde_json::to_vec(&payload).unwrap();
    let (online, mut monitor) = watch::channel(false);
    let task = tokio::spawn(mqtt::run(h.ctx, online));
    let exchange = async {
        let (mut socket, _) = listener.accept().await.unwrap();
        let (head, connect) = read_packet(&mut socket).await;
        assert_eq!(head, 0x10);
        assert_eq!(connect[7] & 0xe4, 0xe4);
        for field in [
            b"fixture-user".as_slice(),
            b"fixture-pass",
            b"valetudo/Robot/$state",
            b"lost",
        ] {
            assert!(connect.windows(field.len()).any(|part| part == field));
        }
        socket.write_all(&[0x20, 2, 0, 0]).await.unwrap();
        monitor.changed().await.unwrap();
        assert!(*monitor.borrow_and_update());
        let topic = "valetudo/Robot/BasicControlCapability/operation/set";
        send_command(&mut socket, 1, topic, b"PAUSE", false, false).await;
        send_command(&mut socket, 7, &obsolete, &obsolete_payload, true, true).await;
        for (id, topic, body) in [
            (8, obsolete.as_str(), b"".as_slice()),
            (9, "homeassistant/button/Robot/not-a-favorite/config", b"{}"),
            (
                10,
                "homeassistant/button/Robot/8877cb9a-fe0d-4385-a29c-281e5432aa1f/config",
                b"{}",
            ),
        ] {
            send_command(&mut socket, id, topic, body, true, false).await;
        }
        h.state.send_replace(Some(snapshot("idle", vec![])));
        for (id, topic, payload, retain) in [
            (2, topic, b"PAUSE".as_slice(), true),
            (
                3,
                "other/Robot/BasicControlCapability/operation/set",
                b"PAUSE",
                false,
            ),
            (4, topic, &[255], false),
            (5, topic, b"invalid", false),
            (6, topic, b"START", false),
        ] {
            send_command(&mut socket, id, topic, payload, retain, false).await;
        }
        assert_eq!(received.recv().await.unwrap(), json!({"action":"start"}));
        assert!(received.try_recv().is_err());
        drop(socket);
        monitor.changed().await.unwrap();
        assert!(!*monitor.borrow_and_update());
    };
    time::timeout(Duration::from_secs(5), exchange)
        .await
        .unwrap();
    task.abort();
}

#[test]
fn map_publisher_bounds_compressed_payload_before_allocating_png() {
    // Deterministic noise avoids a trivially compressible oversized fixture.
    let mut bytes = String::with_capacity(2_000_000);
    let mut state = 1423u32;
    for _ in 0..2_000_000 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        bytes.push(char::from(33 + (state % 90) as u8));
    }
    assert_eq!(
        map::payloads(&json!(bytes), true).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
}

#[tokio::test(start_paused = true)]
async fn diagnostics_discards_reads_completed_after_firmware_loss() {
    let started = Arc::new(tokio::sync::Notify::new());
    let finish = Arc::new(tokio::sync::Notify::new());
    let read_started = started.clone();
    let read_finished = finish.clone();
    let h = harness(Router::new().route(
        "/api/v2/robot/capabilities/WifiConfigurationCapability",
        get(move || {
            let started = read_started.clone();
            let finish = read_finished.clone();
            async move {
                started.notify_one();
                finish.notified().await;
                StatusCode::SERVICE_UNAVAILABLE
            }
        }),
    ));
    h.state.send_replace(Some(snapshot("idle", vec![])));
    let (tx, rx) = flume::bounded(20);
    let ctx = h.ctx.clone();
    let task =
        tokio::spawn(
            async move { diagnostics::publish(&ctx, AsyncClient::from_senders(tx)).await },
        );
    started.notified().await;
    h.state.send_replace(None);
    finish.notify_one();
    tokio::task::yield_now().await;
    assert!(
        drain(&rx)
            .keys()
            .all(|k| k.starts_with("valetudo/Robot/QuietVolume/"))
    );
    drop(h.state);
    task.await.unwrap().unwrap();
}

#[tokio::test(start_paused = true)]
async fn unavailable_files_and_closed_clients_end_publishers_with_errors() {
    if let Some(mut child) =
        isolated_process("unavailable_files_and_closed_clients_end_publishers_with_errors")
    {
        assert!(child.status().unwrap().success());
        return;
    }
    let h = harness(Router::new());
    let temp = h.dir.path().join("missing").join("health.json");
    let error = heartbeat(h.ctx.clone(), watch::channel(false).1, temp)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    let (tx, rx) = flume::bounded(1);
    drop(rx);
    assert!(
        mqtt::publish(h.ctx.clone(), AsyncClient::from_senders(tx.clone()))
            .await
            .is_err()
    );
    h.state.send_replace(Some(snapshot("idle", vec![])));
    assert!(
        diagnostics::publish(&h.ctx, AsyncClient::from_senders(tx))
            .await
            .is_err()
    );
    let ca_from_root = load(&json!({"mqtt":{"connection":{"tls":{"enabled":true}}}}));
    if !Path::new("/etc/ssl/cacert.pem").exists() {
        assert!(matches!(ca_from_root,Err(e) if e.kind()==io::ErrorKind::NotFound));
    }
}

#[test]
fn demo_startup_requires_a_loopback_bind_address_before_opening_sockets() {
    if let Some(mut child) =
        isolated_process("demo_startup_requires_a_loopback_bind_address_before_opening_sockets")
    {
        let root = tempfile::tempdir().unwrap();
        let status = child
            .env("MIDEA_DEMO", "1")
            .env("J15_ROOT", root.path())
            .env_remove("J15_SUPERVISOR_PID")
            .env("J15_HTTP_BIND", "0.0.0.0:0")
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
        return;
    }
    assert_eq!(
        main().unwrap_err().to_string(),
        "Demo HTTP must bind loopback"
    );
}

#[tokio::test]
async fn normal_control_remains_reachable_under_media_pressure() {
    let app = Router::new()
        .route(
            "/api/v2/robot/state/attributes",
            get(|| async { "available" }),
        )
        .layer(axum::middleware::from_fn(pressure::guard));
    let resp = app
        .oneshot(
            Request::get("/api/v2/robot/state/attributes")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let value = json!({"layers":[]});
    let (raw, png) = map::payloads(&value, false).unwrap();
    assert!(!raw.is_empty() && png.is_empty());
}

#[path = "c4_replay.rs"]
mod c4_replay;

#[path = "c13_replay.rs"]
mod c13_replay;

#[test]
fn retained_favorite_cleanup_requires_the_owners_command_topic_and_id() {
    let cfg = load(&json!({"mqtt":{"identity":{"identifier":"Robot"}}})).unwrap();
    let id = "7b475733-11f5-408c-a205-a77ede97ac0c";
    let prefix = "homeassistant/button/Robot/";
    let (topic, body) = discovery::favorite(&cfg, id, "Evening");
    let mut payload = body.clone();
    let bytes = |v: &Value| serde_json::to_vec(v).unwrap();
    assert_eq!(
        mqtt::owned_favorite(&cfg, prefix, &topic, &bytes(&payload)),
        Some(id)
    );
    for other in [
        "homeassistant/button/Elsewhere/x/config",
        "homeassistant/button/Robot/not-uuid/config",
        "homeassistant/button/Robot/x/state",
    ] {
        assert_eq!(
            mqtt::owned_favorite(&cfg, prefix, other, &bytes(&payload)),
            None
        );
    }
    assert_eq!(mqtt::owned_favorite(&cfg, prefix, &topic, b"invalid"), None);
    payload["command_topic"] = json!("other/control");
    assert_eq!(
        mqtt::owned_favorite(&cfg, prefix, &topic, &bytes(&payload)),
        None
    );
    payload = body;
    payload["unique_id"] = json!("foreign");
    assert_eq!(
        mqtt::owned_favorite(&cfg, prefix, &topic, &bytes(&payload)),
        None
    );
}

#[tokio::test]
async fn rollback_cleanup_skips_disabled_mqtt_and_reports_denied_subscription() {
    let disabled = load(&json!({"mqtt":{"enabled":false}})).unwrap();
    mqtt::clear_extensions(&disabled).await.unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let cfg=load(&json!({"mqtt":{"enabled":true,"connection":{"host":"127.0.0.1","port":listener.local_addr().unwrap().port()}}})).unwrap();
    let broker = async {
        let (mut stream, _) = listener.accept().await.unwrap();
        assert_eq!(read_packet(&mut stream).await.0, 0x10);
        stream.write_all(&[0x20, 2, 0, 0]).await.unwrap();
        let (kind, request) = read_packet(&mut stream).await;
        assert_eq!(kind, 0x82);
        stream
            .write_all(&[0x90, 3, request[0], request[1], 0x80])
            .await
            .unwrap();
        let mut end = [0];
        assert_eq!(stream.read(&mut end).await.unwrap(), 0);
    };
    let (result, ()) = tokio::join!(mqtt::clear_extensions(&cfg), broker);
    let error = result.unwrap_err();
    assert!(error.to_string().contains("subscription denied"), "{error}");
}
