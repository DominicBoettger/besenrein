//! Synthetic settings and job recovery against the same firmware machine used by the demo.
use axum::{Router, body::Body, http::Request};
use besenrein_driver_j15::{
    Command, Link, Snapshot, encode,
    simulator::{Machine, Scenario},
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, watch};
use tower::ServiceExt;

struct Rig {
    machine: Arc<Mutex<Machine>>,
    state: watch::Sender<Option<Snapshot>>,
    dir: tempfile::TempDir,
}
impl Rig {
    fn new(terminal: u8) -> Self {
        let scenario: Scenario = serde_json::from_value(json!({"steps":[
            {"poll":1,"work_status":18,"battery":83},
            {"poll":3,"work_status":18,"battery":82},
            {"poll":10,"work_status":5,"battery":80},
            {"poll":12,"work_status":terminal,"battery":79}
        ]}))
        .unwrap();
        let rig = Self {
            machine: Arc::new(Mutex::new(Machine::new(scenario).unwrap())),
            state: watch::channel(None).0,
            dir: tempfile::tempdir().unwrap(),
        };
        rig.poll();
        rig
    }
    fn poll(&self) -> Snapshot {
        let frame = self
            .machine
            .lock()
            .unwrap()
            .respond(&encode(3, &[0xaa, 1, 1]).unwrap())
            .unwrap()
            .unwrap();
        let snap = Snapshot::parse(&frame).unwrap();
        self.state.send_replace(Some(snap.clone()));
        snap
    }
    fn router(&self) -> Router {
        let (tx, mut rx) = mpsc::channel::<Command>(8);
        let machine = self.machine.clone();
        tokio::spawn(async move {
            while let Some(c) = rx.recv().await {
                let reply = machine.lock().unwrap().respond(&c.packet).unwrap().unwrap();
                let _ = c.reply.send(Ok(reply));
            }
        });
        let link = Link {
            commands: tx,
            state: self.state.subscribe(),
            map: watch::channel(None).1,
            mqtt_addr: "127.0.0.1:1".parse().unwrap(),
            https_addr: "127.0.0.1:2".parse().unwrap(),
        };
        besenrein_api::router(link, self.dir.path(), self.dir.path().join("ui")).unwrap()
    }
    fn journal(&self) -> bool {
        self.dir.path().join("job-restore.json").exists()
    }
}
async fn send(router: &Router, body: Value) -> u16 {
    router
        .clone()
        .oneshot(
            Request::put("/api/v2/robot/capabilities/BasicControlCapability")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap()
        .status()
        .as_u16()
}
#[tokio::test]
async fn restores_job_presets_after_terminal_states_stop_and_service_restart() {
    for ending in ["dock", "error", "stop", "restart", "default"] {
        let r = Rig::new(if ending == "error" { 9 } else { 18 });
        let app = r.router();
        assert_eq!(send(&app,json!({"action":"start","saveDefault":ending=="default","jobOptions":{"FanSpeedControlCapability":"low","OperationModeControlCapability":"mop","WaterUsageControlCapability":"high","CleanRouteControlCapability":"deep"}})).await,200);
        assert_eq!(r.journal(), ending != "default");
        let snap = r.poll();
        assert_eq!((snap.raw[8], snap.raw[10], snap.raw[34]), (1, 120, 2));
        tokio::task::yield_now().await;
        if ending != "default" {
            assert!(r.journal(), "prewash must retain settings");
            assert_eq!(
                send(&app, json!({"action":"start","jobOptions":{}})).await,
                409
            );
        }
        let _restarted;
        match ending {
            "stop" => assert_eq!(send(&app, json!({"action":"stop"})).await, 200),
            "restart" => {
                drop(app);
                _restarted = r.router();
            }
            "default" => {
                assert_eq!(send(&app, json!({"action":"stop"})).await, 200);
                assert_eq!(r.poll().raw[8], 1);
                continue;
            }
            _ => {
                for _ in 0..12 {
                    r.poll();
                    tokio::task::yield_now().await;
                }
            }
        }
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while r.journal() {
                tokio::task::yield_now().await
            }
        })
        .await
        .unwrap();
        let restored = r.poll();
        assert_eq!(
            (restored.raw[8], restored.raw[10], restored.raw[34]),
            (3, 115, 0),
            "{ending}"
        );
        let route = r
            .machine
            .lock()
            .unwrap()
            .respond(&encode(3, &[0xaa, 1, 0xaa]).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(
            besenrein_driver_j15::decode(&route).unwrap().payload[3],
            1,
            "{ending}"
        );
    }
}
