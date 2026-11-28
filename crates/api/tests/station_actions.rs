// Replay C11 acquisition windows independently; their elapsed clocks have separate origins.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use besenrein_driver_j15::{Command, Link, Snapshot, decode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use tokio::sync::{mpsc, watch};
use tower::ServiceExt;

#[derive(Deserialize)]
struct Record {
    ms: u64,
    direction: String,
    nonce: String,
    frame_hex: String,
}
struct Window {
    capability: &'static str,
    action: &'static str,
    capture: &'static str,
    timeline: &'static str,
}
macro_rules! window {
    ($cap:literal,$action:literal,$path:literal) => {
        Window {
            capability: $cap,
            action: $action,
            capture: include_str!(concat!("../../../fixtures/captures/C11/", $path, ".jsonl")),
            timeline: include_str!(concat!(
                "../../../fixtures/captures/C11/",
                $path,
                ".timeline.json"
            )),
        }
    };
}
const WINDOWS: &[Window] = &[
    window!(
        "AutoEmptyDockManualTriggerCapability",
        "trigger",
        "first-run/auto_empty"
    ),
    window!(
        "MopDockCleanManualTriggerCapability",
        "trigger",
        "first-run/mop_wash"
    ),
    window!(
        "MopDockDryManualTriggerCapability",
        "trigger",
        "first-run/mop_dry"
    ),
    window!(
        "MopDockCleanManualTriggerCapability",
        "start",
        "corrected-run/mop_wash"
    ),
    window!(
        "MopDockDryManualTriggerCapability",
        "start",
        "corrected-run/mop_dry"
    ),
    window!(
        "MopDockDryManualTriggerCapability",
        "stop",
        "corrected-run/mop_dry_stop"
    ),
];
struct Evidence {
    setting: Option<(Vec<u8>, Vec<u8>)>,
    statuses: Vec<(u64, Snapshot)>,
}
fn evidence(w: &Window) -> Evidence {
    let mut requests = HashMap::new();
    let mut setting = None;
    let mut statuses = Vec::new();
    let mut previous = 0;
    for line in w.capture.lines() {
        let row: Record = serde_json::from_str(line).unwrap();
        assert!(row.ms >= previous);
        previous = row.ms;
        assert_eq!(row.frame_hex.len() % 2, 0);
        let bytes = (0..row.frame_hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&row.frame_hex[i..i + 2], 16).unwrap())
            .collect::<Vec<_>>();
        let frame = decode(&bytes).unwrap();
        assert_eq!(frame.device, 0xb8);
        if row.direction == "to-firmware" {
            assert!(requests.insert(row.nonce, bytes).is_none());
        } else {
            assert_eq!(row.direction, "from-firmware");
            if matches!(frame.kind, 3 | 4) && frame.payload.starts_with(&[0xaa, 1, 1]) {
                statuses.push((row.ms, Snapshot::parse(&bytes).unwrap()));
            }
            if let Some(command) = requests.remove(&row.nonce) {
                let sent = decode(&command).unwrap();
                assert_eq!(sent.kind, frame.kind);
                assert_eq!(sent.payload[..3], frame.payload[..3]);
                if frame.kind == 2 {
                    assert_eq!(&frame.payload[3..], &[0]);
                    assert!(setting.replace((command, bytes)).is_none());
                }
            } else {
                assert_ne!(frame.kind, 2, "uncorrelated station acknowledgement");
            }
        }
    }
    assert!(
        requests
            .values()
            .all(|wire| decode(wire).unwrap().kind != 2)
    );
    assert!(!statuses.is_empty());
    Evidence { setting, statuses }
}

async fn request(router: &Router, method: Method, uri: &str, body: Value) -> (StatusCode, Vec<u8>) {
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    let code = response.status();
    (
        code,
        to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap()
            .to_vec(),
    )
}

fn attribute<'a>(attrs: &'a Value, class: &str) -> &'a Value {
    attrs
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["__class"] == class)
        .unwrap()
}
fn public_state(attrs: &Value) -> Value {
    let status = attribute(attrs, "StatusStateAttribute");
    json!({"status":status["value"],"flag":status["flag"],"dock":attribute(attrs,"DockStatusStateAttribute")["value"],
        "battery":attribute(attrs,"BatteryStateAttribute")["level"]})
}

#[tokio::test]
async fn live_station_requests_acks_and_every_rest_sample_match_the_rust_api() {
    for w in WINDOWS {
        let observed = evidence(w);
        let root = tempfile::tempdir().unwrap();
        let (state, rx) = watch::channel(Some(observed.statuses[0].1.clone()));
        let (_, map) = watch::channel(None);
        let (commands, mut pending) = mpsc::channel::<Command>(1);
        let addr = "127.0.0.1:1".parse().unwrap();
        let router = besenrein_api::router_with_platform(
            Link {
                state: rx,
                map,
                commands,
                mqtt_addr: addr,
                https_addr: addr,
            },
            root.path(),
            root.path().join("ui"),
            root.path().to_owned(),
            addr,
        )
        .unwrap();
        let path = format!("/api/v2/robot/capabilities/{}", w.capability);
        let timeline: Vec<Value> = serde_json::from_str(w.timeline).unwrap();
        let put = request(&router, Method::PUT, &path, json!({"action":w.action}));
        let (status, body) = if let Some((wire, ack)) = observed.setting {
            let (response, ()) = tokio::join!(put, async {
                let Command { packet, reply } = pending.recv().await.unwrap();
                assert_eq!(packet, wire);
                reply.send(Ok(ack)).unwrap();
            });
            response
        } else {
            let response = put.await;
            assert!(pending.try_recv().is_err());
            response
        };
        assert_eq!(json!(status.as_u16()), timeline[0]["http"]);
        if status == 200 {
            assert_eq!(std::str::from_utf8(&body).unwrap(), timeline[0]["resp"]);
        } else {
            let fault: Value = serde_json::from_slice(&body).unwrap();
            // The operator retained only a prefix of the validation body.
            let prefix = timeline[0]["resp"].as_str().unwrap();
            assert!(prefix.contains(fault["message"].as_str().unwrap()));
            assert_eq!(
                fault["error"][0]["params"]["allowedValues"],
                json!(["start", "stop"])
            );
            assert_eq!(fault["error"][0]["keyword"], "enum");
            assert_eq!(fault["error"][0]["dataPath"], ".action");
        }

        let mut actual = Vec::new();
        for (ms, snapshot) in observed.statuses {
            state.send_replace(Some(snapshot.clone()));
            let (status, bytes) = request(
                &router,
                Method::GET,
                "/api/v2/robot/state/attributes",
                Value::Null,
            )
            .await;
            assert_eq!(status, 200);
            let attrs: Value = serde_json::from_slice(&bytes).unwrap();
            if snapshot.raw[35] == 106 {
                let error = &attribute(&attrs, "StatusStateAttribute")["error"];
                assert_eq!(error["vendorErrorCode"], "3-106");
                assert_eq!(error["subsystem"], "dock");
                assert_eq!(
                    error["message"],
                    "Mop Dock Clean Water Tank empty or not installed"
                );
                assert!(
                    attrs
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|a| a["type"] == "water_tank_clean" && a["value"] == "empty")
                );
            }
            actual.push((ms, public_state(&attrs)));
        }
        for observation in &timeline[1..] {
            let ms = (observation["s"].as_f64().unwrap() * 1000.0).round() as u64;
            // REST collection and trace collection have independent clocks and poll cadences.
            assert!(
                actual
                    .iter()
                    .any(|(t, s)| t.abs_diff(ms) <= 3000 && *s == observation["state"]),
                "{} {} at {} ms had no matching state",
                w.capability,
                w.action,
                ms
            );
        }
    }
}

#[test]
fn wash_fault_and_dry_recovery_have_independent_device_reports() {
    let wash = evidence(&WINDOWS[3]).statuses;
    let dry = evidence(&WINDOWS[4]).statuses;
    let stop = evidence(&WINDOWS[5]).statuses;
    let first = |states: &[(u64, Snapshot)], error, dock| {
        states
            .iter()
            .find(|(_, s)| s.raw[35] == error && s.raw[36] == dock)
            .map(|v| v.0)
    };
    assert_eq!(first(&wash, 0, 3), Some(467));
    assert_eq!(first(&wash, 106, 3), Some(31770));
    assert_eq!(first(&wash, 106, 1), Some(32417));
    assert_eq!(wash.last().unwrap().1.status, "error");
    assert_eq!(first(&dry, 106, 1), Some(0));
    assert_eq!(first(&dry, 0, 1), Some(983));
    assert_eq!(first(&dry, 0, 4), Some(1248));
    assert_eq!(dry.last().unwrap().1.raw[36], 4);
    assert_eq!(first(&stop, 0, 1), Some(442));
}

#[tokio::test]
async fn non_station_capability_and_preset_writes_return_installed_success_text() {
    let observed = evidence(&WINDOWS[0]);
    let root = tempfile::tempdir().unwrap();
    let (_state, rx) = watch::channel(Some(observed.statuses[0].1.clone()));
    let (_, map) = watch::channel(None);
    let (commands, mut pending) = mpsc::channel::<Command>(1);
    let addr = "127.0.0.1:1".parse().unwrap();
    let router = besenrein_api::router_with_platform(
        Link {
            state: rx,
            map,
            commands,
            mqtt_addr: addr,
            https_addr: addr,
        },
        root.path(),
        root.path().join("ui"),
        root.path().to_owned(),
        addr,
    )
    .unwrap();
    for (cap, body, op) in [
        ("BasicControlCapability", json!({"action":"home"}), 1),
        (
            "FanSpeedControlCapability/preset",
            json!({"name":"high"}),
            0x50,
        ),
    ] {
        let path = format!("/api/v2/robot/capabilities/{cap}");
        let ((status, body), ()) =
            tokio::join!(request(&router, Method::PUT, &path, body), async {
                let cmd = pending.recv().await.unwrap();
                assert_eq!(decode(&cmd.packet).unwrap().payload[2], op);
                cmd.reply
                    .send(besenrein_driver_j15::encode(2, &[0xaa, 1, op, 0]))
                    .unwrap();
            });
        assert_eq!(status, 200);
        assert_eq!(body, b"OK");
    }
}
