// C13 captured the pending REST event. The MQTT messages and dismissal below exercise
// the installed source contract locally using the C11 status frames around that event.
use super::*;

const WASH: &str = include_str!("../../../fixtures/captures/C11/corrected-run/mop_wash.jsonl");
const DRY: &str = include_str!("../../../fixtures/captures/C11/corrected-run/mop_dry.jsonl");
const OBSERVED: &str = include_str!("../../../fixtures/captures/C13/confirmed-event/events.json");

fn status_at(source: &str, ms: u64) -> Snapshot {
    let row = source
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|r| r["ms"] == ms)
        .unwrap();
    let hex = row["frame_hex"].as_str().unwrap();
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect::<Vec<_>>();
    Snapshot::parse(&bytes).unwrap()
}

#[tokio::test(start_paused = true)]
async fn clean_water_fault_keeps_one_pending_event_through_recovery_and_local_dismissal() {
    let observation: Value = serde_json::from_str(OBSERVED).unwrap();
    let captured = &observation["GET /api/v2/events"];
    let expected = &captured["body"][0];
    let mut h = harness(Router::new());
    let dir = h.dir.path();
    let addr = "127.0.0.1:1".parse().unwrap();
    let (commands, mut firmware) = tokio::sync::mpsc::channel(4);
    let model = dir.join("userdata/ai_models");
    fs::create_dir_all(&model).unwrap();
    fs::write(model.join("cod-detect-large.bin"), b"").unwrap();
    let (router, updates) = besenrein_api::router_with_platform_and_event_updates(
        besenrein_driver_j15::Link {
            commands,
            state: h.state.subscribe(),
            map: h.map.subscribe(),
            mqtt_addr: addr,
            https_addr: addr,
        },
        dir,
        dir.join("ui"),
        dir.to_owned(),
        addr,
    )
    .unwrap();
    h.ctx.router = router;
    h.ctx.event_updates = updates;
    let (tx, rx) = flume::bounded(180);
    let client = AsyncClient::from_senders(tx);
    let publisher = tokio::spawn(mqtt::publish(h.ctx.clone(), client.clone()));
    tokio::task::yield_now().await;
    let interaction_topic = format!("valetudo/Robot/{}", commands::EVENT_INTERACTION);
    assert!(rx.try_iter().any(|request| {
        match request {
            rumqttc::Request::Subscribe(sub) => sub
                .filters
                .iter()
                .any(|filter| filter.path == interaction_topic && filter.qos == QoS::AtLeastOnce),
            _ => false,
        }
    }));
    let ctx = h.ctx.clone();
    let events = tokio::spawn(async move { diagnostics::publish_events(&ctx, client).await });
    tokio::task::yield_now().await;
    let count = "valetudo/Robot/hass/Robot_sensor_ValetudoEvents";
    let pending = "valetudo/Robot/ValetudoEvents/valetudo_events";
    let error = "valetudo/Robot/StatusStateAttribute/error";
    let description = "valetudo/Robot/StatusStateAttribute/error_description";
    let status = "valetudo/Robot/StatusStateAttribute/status";
    let first = drain(&rx);
    assert_eq!(first[count], b"0");
    assert_eq!(first[pending], b"{}");
    h.state.send_replace(Some(status_at(WASH, 30_203)));
    tokio::task::yield_now().await;
    assert_eq!(drain(&rx)[description], b"No error");

    h.state.send_replace(Some(status_at(WASH, 31_770)));
    tokio::task::yield_now().await;
    let messages = drain(&rx);
    let response = h
        .ctx
        .router
        .clone()
        .oneshot(Request::get("/api/v2/events").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(json!(response.status().as_u16()), captured["status"]);
    let body = axum::body::to_bytes(response.into_body(), 16_384)
        .await
        .unwrap();
    let records: Vec<Value> = serde_json::from_slice(&body).unwrap();
    assert_eq!(records.len(), 1);
    let actual = &records[0];
    let id = actual["id"].as_str().unwrap();
    assert_eq!(uuid::Uuid::parse_str(id).unwrap().get_version_num(), 4);
    let stamp = actual["timestamp"].as_str().unwrap();
    let shape = |s: &str| {
        s.chars()
            .map(|c| if c.is_ascii_digit() { '#' } else { c })
            .collect::<String>()
    };
    assert_eq!(shape(stamp), shape(expected["timestamp"].as_str().unwrap()));
    let mut normalized = actual.clone();
    normalized["id"] = expected["id"].clone();
    normalized["timestamp"] = expected["timestamp"].clone();
    assert_eq!(&normalized, expected);
    assert_eq!(messages[count], b"1");
    assert_eq!(
        serde_json::from_slice::<Value>(&messages[pending]).unwrap(),
        json!({id:actual})
    );
    assert_eq!(messages[status], b"error");
    assert_eq!(
        std::str::from_utf8(&messages[description]).unwrap(),
        expected["message"]
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&messages[error]).unwrap(),
        json!({"severity":{"kind":"permanent","level":"warning"},"subsystem":"dock","message":expected["message"]})
    );

    for state in [
        status_at(WASH, 32_417),
        status_at(DRY, 0),
        status_at(DRY, 983),
    ] {
        h.state.send_replace(Some(state));
        tokio::task::yield_now().await;
        assert_eq!(
            mqtt::read_api(&h.ctx.router, "/api/v2/events")
                .await
                .unwrap(),
            json!(records)
        );
    }
    let messages = drain(&rx);
    assert_eq!(messages[description], b"No error");
    assert_eq!(messages[status], b"docked");
    assert_eq!(
        serde_json::from_slice::<Value>(&messages[error]).unwrap(),
        json!({"severity":{"kind":"none","level":"none"},"subsystem":"none","message":""})
    );
    assert!(!messages.contains_key(count));

    // Recovery clears the current fault. Only the explicit local interaction dismisses its event.
    h.state.send_replace(None);
    let action = commands::command(
        commands::EVENT_INTERACTION,
        &json!({"id":id,"interaction":"ok"}).to_string(),
        "Robot",
    )
    .unwrap();
    assert!(commands::dispatch(&h.ctx.router, action.clone()).await);
    assert!(!commands::dispatch(&h.ctx.router, action).await);
    tokio::task::yield_now().await;
    let messages = drain(&rx);
    assert_eq!(messages[count], b"0");
    assert_eq!(messages[pending], b"{}");
    let processed = mqtt::read_api(&h.ctx.router, &format!("/api/v2/events/{id}"))
        .await
        .unwrap();
    assert_eq!(processed["processed"], true);
    assert_eq!(processed["timestamp"], actual["timestamp"]);
    assert!(firmware.try_recv().is_err());
    for payload in [
        r#"{"id":"../other","interaction":"ok"}"#,
        r#"{"id":"","interaction":"ok"}"#,
        "{}",
        "x",
    ] {
        assert!(commands::command(commands::EVENT_INTERACTION, payload, "Robot").is_none());
    }
    publisher.abort();
    events.abort();
}
