use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use besenrein_api::router_with_platform;
use besenrein_driver_j15::{Command, Link, MapSnapshot, Snapshot, decode, encode};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::{mpsc, watch};
use tower::ServiceExt;

struct Rig {
    router: Router,
    state: watch::Sender<Option<Snapshot>>,
    map: watch::Sender<Option<MapSnapshot>>,
    pages: Arc<Mutex<HashMap<u8, Vec<u8>>>>,
    packets: Arc<Mutex<Vec<Vec<u8>>>>,
    dir: tempfile::TempDir,
}
impl Rig {
    fn new() -> Self {
        Self::with_peer("127.0.0.1:9".parse().unwrap())
    }
    fn with_peer(addr: std::net::SocketAddr) -> Self {
        Self::with_setting_reply(addr, 0)
    }
    fn with_setting_reply(addr: std::net::SocketAddr, reply_status: u8) -> Self {
        let dir = tempfile::tempdir_in(std::env::current_exe().unwrap().parent().unwrap()).unwrap();
        let mut raw = vec![0; 74];
        raw[..4].copy_from_slice(&[0xaa, 1, 1, 2]);
        raw[13] = 83;
        raw[8] = 3;
        raw[10] = 115;
        raw[22] = 0x21;
        raw[14] = 4;
        raw[9] = 6;
        let snapshot = Snapshot {
            battery: 83,
            status: "docked".into(),
            raw: raw.into(),
        };
        let (state, rx) = watch::channel(Some(snapshot));
        let (map, map_rx) = watch::channel(Some(MapSnapshot {
            left: 10,
            bottom: 50,
            width: 40,
            height: 30,
            json: Arc::new(
                json!({"layers":[{"type":"segment","metaData":{"segmentId":"1","name":"One","material":"tile"},"compressedPixels":[1,2,3]},{"type":"segment","metaData":{"segmentId":"2","material":"wood"},"compressedPixels":[2,2,1]}],"entities":[]}),
            ),
        }));
        let (tx, mut cmds) = mpsc::channel::<Command>(8);
        let pages = Arc::new(Mutex::new(HashMap::from([
            (0x90, vec![0xaa, 1, 0x90, 1, 22, 0, 8, 0]),
            (0xaa, vec![0xaa, 1, 0xaa, 1, 2, 0, 0, 1, 0, 1, 0]),
            (0xab, vec![0xaa, 1, 0xab, 2, 0b1010]),
            (0x93, vec![0xaa, 1, 0x93, 0, 15, 3, 10, 2]),
            (0x94, vec![0xaa, 1, 0x94, 5, 0, 0]),
            (0x20, vec![0xaa, 1, 0x20, 0, 2, 0, 0, 0, 0]),
        ])));
        let replies = pages.clone();
        let packets = Arc::new(Mutex::new(Vec::new()));
        let trace = packets.clone();
        tokio::spawn(async move {
            while let Some(cmd) = cmds.recv().await {
                let frame = decode(&cmd.packet).unwrap();
                trace.lock().unwrap().push(frame.payload.to_vec());
                let op = frame.payload[2];
                let bytes = if frame.kind == 3 {
                    replies
                        .lock()
                        .unwrap()
                        .get(&op)
                        .cloned()
                        .unwrap_or_else(|| vec![0xaa, 1, op, 0])
                } else {
                    vec![0xaa, 1, op, reply_status]
                };
                let _ = cmd.reply.send(encode(frame.kind, &bytes));
            }
        });
        let link = Link {
            commands: tx,
            state: rx,
            map: map_rx,
            mqtt_addr: "127.0.0.1:1".parse().unwrap(),
            https_addr: "127.0.0.1:2".parse().unwrap(),
        };
        let router = router_with_platform(
            link,
            dir.path(),
            dir.path().join("ui"),
            dir.path().to_owned(),
            addr,
        )
        .unwrap();
        Self {
            router,
            state,
            map,
            pages,
            packets,
            dir,
        }
    }
    async fn request(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        let result = self
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_vec(&body).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = result.status();
        let data = to_bytes(result.into_body(), 200_000).await.unwrap();
        (status, serde_json::from_slice(&data).unwrap_or(Value::Null))
    }
    fn status_byte(&self, index: usize, value: u8) {
        self.state.send_modify(|s| {
            let snap = s.as_mut().unwrap();
            Arc::make_mut(&mut snap.raw)[index] = value;
        });
    }
    async fn get(&self, cap: &str) -> Value {
        let (status, body) = self
            .request(
                Method::GET,
                &format!("/api/v2/robot/capabilities/{cap}"),
                Value::Null,
            )
            .await;
        assert_eq!(status, 200, "{body}");
        body
    }
    async fn put(&self, cap: &str, body: Value, expected: &[u8]) {
        let (status, v) = self
            .request(
                Method::PUT,
                &format!("/api/v2/robot/capabilities/{cap}"),
                body,
            )
            .await;
        assert_eq!(status, 200, "{cap} {v}");
        assert_eq!(
            self.packets.lock().unwrap().last().unwrap(),
            expected,
            "{cap}"
        );
    }
}

macro_rules! preset_test {($test:ident,$cap:literal,$op:literal,$options:expr)=>{#[tokio::test] async fn $test(){
    let r=Rig::new(); let options:&[(&str,u8)]=$options;
    assert_eq!(r.get(concat!($cap,"/presets")).await,json!(options.iter().map(|v|v.0).collect::<Vec<_>>()));
    for (name,wire) in options {r.put(concat!($cap,"/preset"),json!({"name":name}),&[0xaa,1,$op,*wire]).await;}
    assert_eq!(r.request(Method::PUT,concat!("/api/v2/robot/capabilities/",$cap,"/preset"),json!({"name":"unknown"})).await.0,400);
}}}
preset_test!(
    fan_speed_maps_each_preset,
    "FanSpeedControlCapability",
    0x50,
    &[("min", 4), ("low", 1), ("medium", 2), ("high", 3)]
);
preset_test!(
    operation_mode_maps_each_preset,
    "OperationModeControlCapability",
    0x58,
    &[
        ("vacuum_and_mop", 0),
        ("vacuum", 1),
        ("mop", 2),
        ("vacuum_then_mop", 3)
    ]
);
preset_test!(
    water_usage_maps_five_grades,
    "WaterUsageControlCapability",
    0x51,
    &[
        ("min", 101),
        ("low", 108),
        ("medium", 115),
        ("high", 120),
        ("max", 130)
    ]
);

macro_rules! switch_test {($test:ident,$cap:literal,$index:literal,$bit:literal,$tag:literal)=>{#[tokio::test] async fn $test(){
    let r=Rig::new();
    for (action,wire) in [("enable",1),("disable",0)] {
        r.put($cap,json!({"action":action}),&[0xaa,1,0x9c,$tag,wire]).await;
        r.status_byte($index,wire*$bit);
        assert_eq!(r.get($cap).await,json!({"enabled":wire!=0}));
    }
}}}
switch_test!(key_lock_switch_round_trip, "KeyLockCapability", 45, 1, 1);
switch_test!(
    mop_auto_dry_switch_round_trip,
    "MopDockMopAutoDryingControlCapability",
    56,
    16,
    0x14
);
switch_test!(
    mop_extension_switch_round_trip,
    "MopExtensionControlCapability",
    65,
    32,
    0x26
);
switch_test!(
    furniture_leg_switch_round_trip,
    "MopExtensionFurnitureLegHandlingControlCapability",
    68,
    32,
    0x2f
);
switch_test!(
    mop_twist_switch_round_trip,
    "MopTwistControlCapability",
    68,
    16,
    0x2e
);
switch_test!(
    camera_light_switch_round_trip,
    "CameraLightControlCapability",
    53,
    8,
    0xb
);
switch_test!(
    obstacle_avoidance_switch_round_trip,
    "ObstacleAvoidanceControlCapability",
    68,
    8,
    0x2c
);
switch_test!(
    collision_avoidance_switch_round_trip,
    "CollisionAvoidantNavigationControlCapability",
    68,
    128,
    0x31
);

#[tokio::test]
async fn basic_control_start_pause_resume_stop_home() {
    let r = Rig::new();
    for (action, wire) in [("start", 4), ("pause", 5), ("stop", 7), ("home", 1)] {
        r.put(
            "BasicControlCapability",
            json!({"action":action}),
            &[0xaa, 1, 1, wire],
        )
        .await;
    }
    r.state
        .send_modify(|s| s.as_mut().unwrap().status = "paused".into());
    r.put(
        "BasicControlCapability",
        json!({"action":"start"}),
        &[0xaa, 1, 1, 6],
    )
    .await;
}
#[tokio::test]
async fn statistics_use_fresh_poll_and_units() {
    let r = Rig::new();
    let initial = r.get("CurrentStatisticsCapability").await;
    assert_eq!(initial[0]["value"], (512 + 4) * 60);
    assert_eq!(initial[1]["value"], (256 + 6) * 10000);
    r.status_byte(9, 0);
    assert_eq!(
        r.get("CurrentStatisticsCapability").await[1]["value"],
        2560000
    );
}
#[tokio::test]
async fn dnd_preserves_overnight_window() {
    let r = Rig::new();
    let d = r.get("DoNotDisturbCapability").await;
    assert_eq!(d["start"]["hour"], 22);
    assert_eq!(d["end"]["hour"], 8);
    r.put(
        "DoNotDisturbCapability",
        d,
        &[0xaa, 1, 0x92, 1, 22, 0, 8, 0],
    )
    .await;
}
#[tokio::test]
async fn zone_job_encodes_rectangles_and_default_pass() {
    let r = Rig::new();
    let zone = json!({"points":{"pA":{"x":5,"y":5},"pB":{"x":15,"y":5},"pC":{"x":15,"y":20},"pD":{"x":5,"y":20}}});
    r.put(
        "ZoneCleaningCapability",
        json!({"action":"clean","zones":[zone]}),
        &[0xaa, 1, 5, 1, 1, 11, 0, 78, 0, 13, 0, 75, 0, 1],
    )
    .await;
    let compare_wire = |input: &str| {
        let expected = captured_json(input.lines().next().unwrap());
        let frame = encode(2, r.packets.lock().unwrap().last().unwrap()).unwrap();
        let actual = frame
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        assert_eq!(actual, expected["frame_hex"]);
    };
    compare_wire(include_str!(
        "../../../fixtures/captures/C10/single-run/zone_single.jsonl"
    ));
    let second = json!({"points":{"pA":{"x":20,"y":5},"pB":{"x":30,"y":5},"pC":{"x":30,"y":20},"pD":{"x":20,"y":20}},"iterations":2});
    let mut first = zone.clone();
    first["iterations"] = json!(2);
    let mut pair = json!({"action":"clean","zones":[first,second]});
    let mut payload = vec![
        0xaa, 1, 5, 2, 1, 11, 0, 78, 0, 13, 0, 75, 0, 1, 2, 14, 0, 78, 0, 16, 0, 75, 0, 1,
    ];
    r.put("ZoneCleaningCapability", pair.clone(), &payload)
        .await;
    compare_wire(include_str!(
        "../../../fixtures/captures/C10/multi-run/zone_double.jsonl"
    ));
    // The installed setting reads the global option. The physical run supplied only per-zone values.
    pair["iterations"] = json!(2);
    payload[13] = 2;
    payload[23] = 2;
    r.put("ZoneCleaningCapability", pair, &payload).await;
    assert_eq!(
        r.request(
            Method::PUT,
            "/api/v2/robot/capabilities/ZoneCleaningCapability",
            json!({"action":"clean","zones":vec![zone;6]})
        )
        .await
        .0,
        400
    );
}
#[tokio::test]
async fn segment_job_pads_unused_slots_and_keeps_settings() {
    let r = Rig::new();
    let mut expected = vec![0; 104];
    expected[..10].copy_from_slice(&[0xaa, 1, 3, 1, 2, 3, 0, 0, 3, 115]);
    r.put("MapSegmentationCapability",json!({"action":"start_segment_action","segment_ids":["2"],"iterations":3,"customOrder":true}),&expected).await;
}
#[tokio::test]
async fn segment_material_changes_target_only() {
    let r = Rig::new();
    r.put(
        "MapSegmentMaterialControlCapability",
        json!({"action":"set_material","segment_id":"1","material":"generic"}),
        &[0xaa, 1, 0x31, 2, 1, 0, 2, 2],
    )
    .await;
}
#[tokio::test]
async fn locate_issues_find_command() {
    let r = Rig::new();
    r.put(
        "LocateCapability",
        json!({"action":"locate"}),
        &[0xaa, 1, 0x57],
    )
    .await;
}
#[tokio::test]
async fn auto_empty_manual_trigger_dispatch() {
    let r = Rig::new();
    r.put(
        "AutoEmptyDockManualTriggerCapability",
        json!({"action":"trigger"}),
        &[0xaa, 1, 0x5a, 2, 1],
    )
    .await;
}
#[tokio::test]
async fn dock_wash_start_and_stop() {
    let r = Rig::new();
    for (action, wire) in [("start", 1), ("stop", 0)] {
        r.put(
            "MopDockCleanManualTriggerCapability",
            json!({"action":action}),
            &[0xaa, 1, 0x5a, wire, wire],
        )
        .await;
    }
}
#[tokio::test]
async fn dock_dry_start_and_stop() {
    let r = Rig::new();
    for (action, wire) in [("start", 1), ("stop", 0)] {
        r.put(
            "MopDockDryManualTriggerCapability",
            json!({"action":action}),
            &[0xaa, 1, 0x5c, wire],
        )
        .await;
    }
}
#[tokio::test]
async fn mapping_pass_starts_mapping() {
    let r = Rig::new();
    r.put(
        "MappingPassCapability",
        json!({"action":"start_mapping"}),
        &[0xaa, 1, 1, 10],
    )
    .await;
    r.pages.lock().unwrap().get_mut(&0x20).unwrap()[7] = 2;
    assert_eq!(
        r.request(
            Method::PUT,
            "/api/v2/robot/capabilities/MappingPassCapability",
            json!({"action":"start_mapping"})
        )
        .await
        .0,
        409
    );
}
#[tokio::test]
async fn favorites_rename_busy_delete_recovery_and_map_change() {
    let r = Rig::new();
    let (s,f)=r.request(Method::POST,"/api/v2/favorites",json!({"name":"Desk","kind":"zones","items":[{"x1":25,"y1":50,"x2":5,"y2":10,"iterations":2}],"haButton":true})).await;
    assert_eq!(s, 201, "{f}");
    let path = format!("/api/v2/favorites/{}", f["id"].as_str().unwrap());
    assert_eq!(
        r.request(Method::PUT, &path, json!({"name":"Bed"})).await.1["id"],
        f["id"]
    );
    let persisted = std::fs::read(r.dir.path().join("favorites.json")).unwrap();
    assert_eq!(
        r.request(Method::GET, &path, Value::Null).await.1["name"],
        "Bed"
    );
    assert_eq!(
        persisted,
        std::fs::read(r.dir.path().join("favorites.json")).unwrap()
    );
    let start = format!("{path}/start");
    assert_eq!(r.request(Method::POST, &start, Value::Null).await.0, 200);
    r.state
        .send_modify(|s| s.as_mut().unwrap().status = "cleaning".into());
    assert_eq!(r.request(Method::POST, &start, Value::Null).await.0, 409);
    r.state
        .send_modify(|s| s.as_mut().unwrap().status = "idle".into());
    r.map.send_modify(|m| m.as_mut().unwrap().left += 1);
    assert_eq!(r.request(Method::POST, &start, Value::Null).await.0, 409);
    assert_eq!(r.request(Method::DELETE, &path, Value::Null).await.0, 204);
    assert_eq!(r.request(Method::GET, &path, Value::Null).await.0, 404);
}
#[tokio::test]
async fn settings_page_validates_and_persists_partial_quiet_schedule_edits() {
    let r = Rig::new();
    let path = "/api/v2/valetudo/config/quiet-volume";
    let original = r.request(Method::GET, path, Value::Null).await.1;
    for patch in [
        json!(null),
        json!({"unknown":true}),
        json!({"quietVolume":101}),
        json!({"quietStart":"20-00"}),
        json!({"quietEnd":"24:30"}),
        json!({"quietEnd":"20:00"}),
    ] {
        assert_eq!(r.request(Method::PUT, path, patch).await.0, 400);
    }
    assert_eq!(r.request(Method::GET, path, Value::Null).await.1, original);
    assert_eq!(r.request(Method::PUT, path, json!({})).await.1, original);
    let mut expected = original;
    expected["enabled"] = false.into();
    assert_eq!(
        r.request(Method::PUT, path, json!({"enabled":false}))
            .await
            .1,
        expected
    );
    assert_eq!(r.request(Method::GET, path, Value::Null).await.1, expected);
}

#[tokio::test]
async fn lock_read_joins_startup_poll_and_uses_later_status_frames() {
    let r = Rig::new();
    r.status_byte(45, 1);
    let locked = r.state.send_replace(None);
    let (response, ()) = tokio::join!(
        r.request(
            Method::GET,
            "/api/v2/robot/capabilities/KeyLockCapability",
            Value::Null
        ),
        async {
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            r.state.send_replace(locked);
        }
    );
    assert_eq!(response, (StatusCode::OK, json!({"enabled":true})));
    r.status_byte(45, 0);
    assert_eq!(r.get("KeyLockCapability").await, json!({"enabled":false}));
    assert!(r.packets.lock().unwrap().is_empty());
}

#[tokio::test]
async fn stale_state_rejects_reads_writes_and_map() {
    let r = Rig::new();
    r.state.send_replace(None);
    for path in [
        "/api/v2/robot/state",
        "/api/v2/robot/state/map",
        "/api/v2/robot/capabilities/KeyLockCapability",
    ] {
        assert_eq!(r.request(Method::GET, path, Value::Null).await.0, 503);
    }
    assert_eq!(
        r.request(
            Method::PUT,
            "/api/v2/robot/capabilities/BasicControlCapability",
            json!({"action":"start"})
        )
        .await
        .0,
        503
    );
    assert!(r.packets.lock().unwrap().is_empty());
}

#[tokio::test]
async fn quirks_inventory_and_unknown_id() {
    let r = Rig::new();
    let inventory = r.get("QuirksCapability").await;
    assert_eq!(inventory.as_array().unwrap().len(), 14);
    assert_eq!(inventory[0]["value"], "strong");
    assert_eq!(
        r.request(
            Method::PUT,
            "/api/v2/robot/capabilities/QuirksCapability",
            json!({"id":"unknown","value":"on"})
        )
        .await
        .0,
        400
    );
    assert_eq!(
        r.request(
            Method::PUT,
            "/api/v2/robot/capabilities/QuirksCapability",
            json!({"id":inventory[0]["id"],"value":"unknown"})
        )
        .await
        .0,
        400
    );
}
macro_rules! quirk_roundtrip {
    ($name:ident, $uuid:literal, $query:expr, $index:expr, $choices:expr) => {
        #[tokio::test] async fn $name(){
            let r=Rig::new();let choices:&[(&str,u8,&[u8])] = $choices;
            for (option,read,write) in choices {
                r.put("QuirksCapability",json!({"id":$uuid,"value":option}),write).await;
                if $query==1 {r.status_byte($index,*read)}else{r.pages.lock().unwrap().get_mut(&$query).unwrap()[$index]=*read;}
                let inventory=r.get("QuirksCapability").await;
                let quirk=inventory.as_array().unwrap().iter().find(|q|q["id"]==$uuid).unwrap();
                assert_eq!(quirk["value"],*option);assert_eq!(quirk["options"],json!(choices.iter().map(|v|v.0).collect::<Vec<_>>()));
            }
        }
    };
}
quirk_roundtrip!(
    quirk_hair_cutting_round_trip,
    "afa83002-87db-43bb-b8ff-e4b38863a5d3",
    0xaa,
    4,
    &[
        ("off", 0, &[170, 1, 201, 1, 0]),
        ("normal", 1, &[170, 1, 201, 1, 1]),
        ("strong", 2, &[170, 1, 201, 1, 2])
    ]
);
quirk_roundtrip!(
    quirk_hair_cutting_turbo_round_trip,
    "224b6a0a-1a51-48d7-9d4d-61645399d368",
    0xaa,
    10,
    &[
        ("off", 0, &[170, 1, 201, 6, 0]),
        ("on", 1, &[170, 1, 201, 6, 1])
    ]
);
quirk_roundtrip!(
    quirk_ai_obstacle_classification_round_trip,
    "75af01c4-5c24-4cb3-9619-41b46b6ce333",
    0xaa,
    9,
    &[
        ("off", 0, &[170, 1, 156, 21, 0]),
        ("high", 1, &[170, 1, 156, 21, 1]),
        ("normal", 2, &[170, 1, 156, 21, 2])
    ]
);
quirk_roundtrip!(
    quirk_quiet_auto_empty_round_trip,
    "96a98473-d60c-4ed9-8ef4-b71f023085a0",
    0xaa,
    7,
    &[
        ("normal", 0, &[170, 1, 201, 4, 0]),
        ("quiet", 1, &[170, 1, 201, 4, 1])
    ]
);
quirk_roundtrip!(
    quirk_cliff_sensors_round_trip,
    "ef7a7a7f-370b-485d-80fb-704206a9b354",
    1,
    73,
    &[("on", 0, &[170, 1, 99, 0]), ("off", 8, &[170, 1, 99, 1])]
);
quirk_roundtrip!(
    quirk_carpet_first_round_trip,
    "4b100fec-08d5-4227-9edf-eb0198d6ea20",
    0xab,
    4,
    &[
        ("off", 10, &[170, 1, 94, 2, 10]),
        ("on", 11, &[170, 1, 94, 2, 11])
    ]
);
quirk_roundtrip!(
    quirk_deep_carpet_cleaning_round_trip,
    "d2ad3f99-c1b0-4195-9a98-4f13bdb0f1e8",
    0xab,
    4,
    &[
        ("off", 8, &[170, 1, 94, 2, 8]),
        ("on", 10, &[170, 1, 94, 2, 10])
    ]
);
quirk_roundtrip!(
    quirk_increased_carpet_avoidance_round_trip,
    "f3ff1c65-9fe7-4312-b196-83ce91107fe8",
    0xab,
    4,
    &[
        ("off", 2, &[170, 1, 94, 2, 2]),
        ("on", 10, &[170, 1, 94, 2, 10])
    ]
);
quirk_roundtrip!(
    quirk_stain_cleaning_round_trip,
    "d4688a29-a6e4-43c2-ab3a-08ddae40655c",
    1,
    53,
    &[
        ("off", 0, &[170, 1, 156, 8, 0]),
        ("on", 1, &[170, 1, 156, 8, 1])
    ]
);
quirk_roundtrip!(
    quirk_mop_cleaning_frequency_round_trip,
    "12ec228f-6aae-4ba1-b85a-aa090ae4eb3e",
    0x93,
    4,
    &[
        ("every_5_m2", 5, &[170, 1, 89, 0, 5, 3, 10, 2]),
        ("every_10_m2", 10, &[170, 1, 89, 0, 10, 3, 10, 2]),
        ("every_15_m2", 15, &[170, 1, 89, 0, 15, 3, 10, 2]),
        ("every_20_m2", 20, &[170, 1, 89, 0, 20, 3, 10, 2]),
        ("every_25_m2", 25, &[170, 1, 89, 0, 25, 3, 10, 2])
    ]
);
quirk_roundtrip!(
    quirk_mop_dock_mop_wash_intensity_round_trip,
    "c0ccbdfe-c942-41ac-a770-ad1efdc98f8b",
    0x93,
    5,
    &[
        ("low", 2, &[170, 1, 89, 0, 15, 2, 10, 2]),
        ("medium", 3, &[170, 1, 89, 0, 15, 3, 10, 2]),
        ("high", 4, &[170, 1, 89, 0, 15, 4, 10, 2])
    ]
);
quirk_roundtrip!(
    quirk_mop_dock_self_cleaning_frequency_round_trip,
    "8aa6f147-dbcc-44f6-a9f9-2a7f4fb59c7e",
    1,
    57,
    &[
        ("every_cleanup", 1, &[170, 1, 86, 2, 1]),
        ("every_3_cleanups", 3, &[170, 1, 86, 2, 3]),
        ("every_5_cleanups", 5, &[170, 1, 86, 2, 5]),
        ("off", 0, &[170, 1, 86, 2, 0])
    ]
);
quirk_roundtrip!(
    quirk_threshold_recognition_round_trip,
    "2fa33876-f5ad-444d-9084-d51eb7be4670",
    1,
    70,
    &[
        ("off", 0, &[170, 1, 156, 58, 0]),
        ("on", 64, &[170, 1, 156, 58, 1])
    ]
);
quirk_roundtrip!(
    quirk_threshold_boost_round_trip,
    "17d539ff-51d3-49be-8b9e-29aa1e9c8d39",
    1,
    63,
    &[
        ("off", 0, &[170, 1, 156, 28, 0]),
        ("on", 8, &[170, 1, 156, 28, 1])
    ]
);

macro_rules! enum_test{
    ($test:ident,$cap:literal,$key:literal,$query:expr,$index:expr,$cases:expr)=>{
        #[tokio::test] async fn $test(){
            let r=Rig::new();let cases:&[(&str,u8,&[u8])]=$cases;
            for (name,val,expected) in cases {
                r.put($cap,json!({$key:name}),expected).await;
                if $query==1 {r.status_byte($index,*val);}else{r.pages.lock().unwrap().get_mut(&$query).unwrap()[$index]=*val;}
                assert_eq!(r.get($cap).await[$key],*name);
            }
        }
    };
}
enum_test!(
    auto_empty_duration_round_trip,
    "AutoEmptyDockAutoEmptyDurationControlCapability",
    "duration",
    1,
    59,
    &[
        ("short", 1, &[170, 1, 199, 1]),
        ("medium", 2, &[170, 1, 199, 2]),
        ("long", 3, &[170, 1, 199, 3])
    ]
);
enum_test!(
    wash_temperature_round_trip,
    "MopDockMopWashTemperatureControlCapability",
    "temperature",
    1,
    55,
    &[
        ("cold", 0, &[170, 1, 197, 0]),
        ("warm", 2, &[170, 1, 197, 2]),
        ("hot", 1, &[170, 1, 197, 1])
    ]
);
enum_test!(
    drying_duration_round_trip,
    "MopDockMopDryingTimeControlCapability",
    "duration",
    0x94,
    3,
    &[
        ("2h", 5, &[170, 1, 155, 5]),
        ("3h", 6, &[170, 1, 155, 6]),
        ("cold", 7, &[170, 1, 155, 7])
    ]
);
enum_test!(
    carpet_sensor_mode_round_trip,
    "CarpetSensorModeControlCapability",
    "mode",
    0xab,
    3,
    &[
        ("avoid", 0, &[170, 1, 94, 3, 10]),
        ("off", 1, &[170, 1, 94, 1, 10]),
        ("lift", 2, &[170, 1, 94, 2, 10])
    ]
);
#[tokio::test]
async fn clean_route_reports_one_time_quick() {
    let r = Rig::new();
    let cap = "CleanRouteControlCapability";
    assert_eq!(
        r.get(&format!("{cap}/properties")).await,
        json!({"oneTime":["quick"],"mopOnly":[],"supportedRoutes":["quick","normal","deep"]})
    );
    for (name, wire) in [("quick", 0), ("normal", 1), ("deep", 2)] {
        r.put(cap, json!({"route":name}), &[170, 1, 201, 0, wire])
            .await;
        r.pages.lock().unwrap().get_mut(&0xaa).unwrap()[3] = wire;
        assert_eq!(r.get(cap).await["route"], name);
    }
}
#[tokio::test]
async fn carpet_mode_switch_round_trip() {
    let r = Rig::new();
    for (action, bit) in [("enable", 14), ("disable", 10)] {
        r.put(
            "CarpetModeControlCapability",
            json!({"action":action}),
            &[170, 1, 94, 2, bit],
        )
        .await;
        r.pages.lock().unwrap().get_mut(&0xab).unwrap()[4] = bit;
        assert_eq!(
            r.get("CarpetModeControlCapability").await["enabled"],
            action == "enable"
        );
    }
}
#[tokio::test]
async fn auto_empty_interval_sets_both_fields() {
    let r = Rig::new();
    for (name, val, frequent) in [
        ("off", 0, 0),
        ("normal", 1, 0),
        ("frequent", 1, 1),
        ("infrequent", 3, 0),
    ] {
        r.put(
            "AutoEmptyDockAutoEmptyIntervalControlCapability",
            json!({"interval":name}),
            &[170, 1, 86, 1, val],
        )
        .await;
        {
            let p = r.packets.lock().unwrap();
            assert_eq!(p[p.len() - 2], [170, 1, 156, 51, frequent]);
        }
        r.status_byte(28, val);
        r.status_byte(70, frequent << 1);
        assert_eq!(
            r.get("AutoEmptyDockAutoEmptyIntervalControlCapability")
                .await["interval"],
            name
        );
    }
}
#[tokio::test]
async fn pet_avoidance_and_stain_cleaning_readback() {
    let r = Rig::new();
    r.status_byte(53, 1);
    r.put(
        "PetObstacleAvoidanceControlCapability",
        json!({"action":"enable"}),
        &[170, 1, 156, 14, 1],
    )
    .await;
    r.status_byte(50, 128);
    r.status_byte(53, 0);
    assert_eq!(
        r.get("PetObstacleAvoidanceControlCapability").await["enabled"],
        true
    );
    assert_eq!(r.get("QuirksCapability").await[8]["value"], "off");
}

fn script(r: &Rig, name: &str, source: &str) {
    let dir = r.dir.path().join("bin");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    // Keep the executable immutable while tests spawn children concurrently.
    std::fs::write(dir.join(format!("{name}.response")), source).unwrap();
    if !path.exists() {
        let runner =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/helpers/embedded-command");
        std::os::unix::fs::symlink(runner, path).unwrap();
    }
}
#[tokio::test]
async fn speaker_test_sends_test_sound() {
    let r = Rig::new();
    script(&r, "mp3aplay", "test \"$1\" = /oem/sound/2.mp3");
    assert_eq!(
        r.request(
            Method::PUT,
            "/api/v2/robot/capabilities/SpeakerTestCapability",
            json!({"action":"play_test_sound"})
        )
        .await
        .0,
        200
    );
}
#[tokio::test]
async fn speaker_volume_survives_missing_ack() {
    let r = Rig::new();
    assert_eq!(
        r.request(
            Method::PUT,
            "/api/v2/robot/capabilities/SpeakerVolumeControlCapability",
            json!({"action":"set_volume","value":100})
        )
        .await
        .0,
        200
    );
    tokio::task::yield_now().await;
    assert_eq!(
        r.packets.lock().unwrap().last().unwrap(),
        &[170, 1, 147, 100]
    );
    assert_eq!(r.get("SpeakerVolumeControlCapability").await["volume"], 0);
    r.status_byte(11, 100);
    assert_eq!(r.get("SpeakerVolumeControlCapability").await["volume"], 100);
}
#[tokio::test]
async fn restrictions_round_trip_three_kinds() {
    let r = Rig::new();
    r.map.send_modify(|m|{let map=Arc::make_mut(&mut m.as_mut().unwrap().json);
        map["entities"]=json!([{"type":"virtual_wall","points":[0,0,5,5]},{"type":"no_mop_area","points":[5,5,10,5,10,10,5,10]},{"type":"no_go_area","points":[10,10,15,10,15,15,10,15]}]);});
    let v = r.get("CombinedVirtualRestrictionsCapability").await;
    assert_eq!(v["restrictedZones"][0]["type"], "mop");
    assert_eq!(v["restrictedZones"][1]["type"], "regular");
    r.put(
        "CombinedVirtualRestrictionsCapability",
        v,
        &[
            170, 1, 33, 2, 1, 1, 11, 0, 78, 0, 12, 0, 77, 0, 0, 2, 12, 0, 77, 0, 13, 0, 76, 0,
        ],
    )
    .await;
    assert_eq!(
        r.packets.lock().unwrap()[0],
        vec![170, 1, 32, 1, 1, 10, 0, 79, 0, 11, 0, 78, 0]
    );
}
#[tokio::test]
async fn map_segment_join_and_split_refresh_map() {
    let r = Rig::new();
    r.put(
        "MapSegmentEditCapability",
        json!({"action":"join_segments","segment_a_id":"1","segment_b_id":"2"}),
        &[170, 1, 38, 2, 1, 2],
    )
    .await;
    r.put(
        "MapSegmentEditCapability",
        json!({"action":"split_segment","segment_id":"2","pA":{"x":5,"y":5},"pB":{"x":15,"y":25}}),
        &[170, 1, 39, 11, 0, 78, 0, 13, 0, 74, 0, 2],
    )
    .await;
    r.map.send_modify(|m| {
        let map = Arc::make_mut(&mut m.as_mut().unwrap().json);
        map["layers"][1]["metaData"]["segmentId"] = json!("3");
    });
    assert_eq!(r.get("MapSegmentationCapability").await[1]["id"], "3");
}
#[tokio::test]
async fn segment_rename_persists_after_reload() {
    let r = Rig::new();
    let dir = r.dir.path().join("oem/slam");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("room_cfg02.settings");
    std::fs::write(
        &path,
        br#"{"rooms":[{"id":1,"name":"Desk","groundMaterialType":2,"extra":5}]}"#,
    )
    .unwrap();
    r.put(
        "MapSegmentRenameCapability",
        json!({"action":"rename_segment","segment_id":"1","name":"Bed"}),
        &[170, 1, 36, 1, 2],
    )
    .await;
    let room = &r.get("MapSegmentationCapability").await[0];
    assert_eq!(room["name"], "Bed");
    assert_eq!(room["material"], "wood");
    let file: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(file["rooms"][0]["extra"], 5);
}
#[tokio::test]
async fn map_reset_invalidates_old_map() {
    let r = Rig::new();
    r.pages.lock().unwrap().get_mut(&0x20).unwrap()[7] = 3;
    r.put(
        "MapResetCapability",
        json!({"action":"reset"}),
        &[170, 1, 45, 0],
    )
    .await;
    assert_eq!(
        r.request(Method::GET, "/api/v2/robot/state/map", Value::Null)
            .await
            .0,
        503
    );
    assert_eq!(
        &r.packets.lock().unwrap()[1..3],
        &[vec![170, 1, 36, 2, 1], vec![170, 1, 36, 2, 2]]
    );
}
#[tokio::test]
async fn obstacle_image_stream_and_missing_id() {
    let r = Rig::new();
    r.status_byte(70, 8);
    let dir = r.dir.path().join("userdata/aiimgs");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("fixture.jpg"), [255u8, 216, 255, 217]).unwrap();
    r.map.send_modify(|m|Arc::make_mut(&mut m.as_mut().unwrap().json)["entities"]=json!([{"type":"obstacle","metaData":{"id":"sample","image":"/userdata/aiimgs/fixture.jpg"}}]));
    let req = |id: &str| {
        Request::builder()
            .uri(format!(
                "/api/v2/robot/capabilities/ObstacleImagesCapability/img/{id}"
            ))
            .body(Body::empty())
            .unwrap()
    };
    let ok = r.router.clone().oneshot(req("sample")).await.unwrap();
    assert_eq!(ok.status(), 200);
    assert_eq!(ok.headers()["content-type"], "image/jpeg");
    assert_eq!(
        &to_bytes(ok.into_body(), 100).await.unwrap()[..],
        &[255, 216, 255, 217]
    );
    assert_eq!(
        r.router
            .clone()
            .oneshot(req("missing"))
            .await
            .unwrap()
            .status(),
        404
    );
    r.status_byte(70, 0);
    assert_eq!(
        r.router
            .clone()
            .oneshot(req("sample"))
            .await
            .unwrap()
            .status(),
        404
    );
}
#[tokio::test]
async fn wifi_scan_lists_access_points() {
    let r = Rig::new();
    script(
        &r,
        "iw",
        "test \"$*\" = 'dev wlan0 scan' || exit 1\nprintf 'BSS 02:00:00:00:00:01(on wlan0)\nSSID: Fixture\nsignal: -42.0 dBm\n'",
    );
    assert_eq!(
        r.get("WifiScanCapability").await,
        json!([{"__class":"ValetudoWifiNetwork","metaData":{},"bssid":"02:00:00:00:00:01","details":{"signal":-42.0,"ssid":"Fixture"}}])
    );
}
#[tokio::test]
async fn wifi_configuration_status_and_apply() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let r = Rig::with_peer(listener.local_addr().unwrap());
    script(
        &r,
        "iw",
        "test \"$*\" = 'dev wlan0 link' || exit 1\nprintf 'Connected to 02:00:00:00:00:01 (on wlan0)\nSSID: Fixture\nsignal: -48 dBm\ntx bitrate: 24.0 MBit/s\n'",
    );
    script(
        &r,
        "ip",
        "printf '2: wlan0 inet 192.0.2.1/24 scope global wlan0\n'",
    );
    let status = r.get("WifiConfigurationCapability").await;
    assert_eq!(status["state"], "connected");
    assert_eq!(status["details"]["ips"], json!(["192.0.2.1"]));
    let peer = tokio::spawn(async move {
        let (mut conn, _) = listener.accept().await.unwrap();
        let mut first = [0; 8];
        conn.read_exact(&mut first).await.unwrap();
        assert_eq!(&first, &[238, 1, 0, 213, 0, 1, 0, 214]);
        conn.write_all(&[
            238, 1, 128, 213, 0, 1, 0, 86, 238, 1, 128, 213, 0, 2, 1, 2, 90,
        ])
        .await
        .unwrap();
        let mut header = [0; 6];
        conn.read_exact(&mut header).await.unwrap();
        assert_eq!(&header[..4], &[238, 1, 0, 208]);
        let len = u16::from_be_bytes([header[4], header[5]]) as usize;
        let mut payload = vec![0; len + 1];
        conn.read_exact(&mut payload).await.unwrap();
        assert_eq!(
            header[2..]
                .iter()
                .chain(&payload[..len])
                .copied()
                .fold(0u8, u8::wrapping_add),
            payload[len]
        );
        assert!(
            std::str::from_utf8(&payload[..len])
                .unwrap()
                .starts_with("Fixture\nexample-only\nhttps://euprod.mzrobo.com/\n")
        );
        conn.write_all(&[238, 1, 128, 208, 0, 1, 0, 81])
            .await
            .unwrap();
    });
    assert_eq!(r.request(Method::PUT,"/api/v2/robot/capabilities/WifiConfigurationCapability",json!({"ssid":"Fixture","credentials":{"type":"wpa2_psk","typeSpecificSettings":{"password":"example-only"}}})).await.0,200);
    peer.await.unwrap();
}

#[tokio::test]
async fn attribute_and_map_streams_deliver_current_events_and_end_on_silence() {
    use futures_util::StreamExt;
    let r = Rig::new();
    for (suffix, event) in [
        ("attributes/", "StateAttributesUpdated"),
        ("map/", "MapUpdated"),
        ("", "StateUpdated"),
    ] {
        let response = r
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/v2/robot/state/{suffix}sse"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        let mut stream = response.into_body().into_data_stream();
        let data = stream.next().await.unwrap().unwrap();
        assert!(std::str::from_utf8(&data).unwrap().contains(event));
        let previous = r.state.send_replace(None);
        assert!(stream.next().await.is_none());
        r.state.send_replace(previous);
    }
}
#[tokio::test]
async fn network_policy_uses_peer_address_and_basic_challenge() {
    use axum::extract::ConnectInfo;
    use besenrein_api::{AccessPolicy, protect};
    let r = Rig::new();
    let public = protect(
        r.router,
        AccessPolicy {
            block_external: true,
            local_networks: vec!["2001:db8:1::/64".parse().unwrap()],
            basic_auth: Some(("user".into(), "example".into())),
        },
    );
    for (peer, auth, status) in [
        ("192.0.2.10:18", "Basic dXNlcjpleGFtcGxl", 418),
        ("127.0.0.2:18", "", 401),
        ("[::ffff:127.0.0.2]:18", "Basic dXNlcjpleGFtcGxl", 200),
        ("[2001:db8:1::2]:18", "Basic dXNlcjpleGFtcGxl", 200),
        ("[2001:db8:2::2]:18", "Basic dXNlcjpleGFtcGxl", 418),
    ] {
        let req = Request::builder()
            .uri("/api/v2/robot")
            .header("x-forwarded-for", "127.0.0.1")
            .header("authorization", auth)
            .extension(ConnectInfo(peer.parse::<std::net::SocketAddr>().unwrap()))
            .body(Body::empty())
            .unwrap();
        let res = public.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), status);
        if status == 401 {
            assert!(res.headers().contains_key("www-authenticate"));
        }
    }
}
#[tokio::test]
async fn missing_resources_and_firmware_errors_raise_dismissible_events() {
    let r = Rig::new();
    let (_, events) = r.request(Method::GET, "/api/v2/events", Value::Null).await;
    assert_eq!(events[0]["id"], "midea_ai_model");
    r.state.send_modify(|v| {
        let s = v.as_mut().unwrap();
        s.status = "error".into();
        Arc::make_mut(&mut s.raw)[35] = 106;
    });
    let (_, raised) = r.request(Method::GET, "/api/v2/events", Value::Null).await;
    assert_eq!(raised.as_array().unwrap().len(), 2);
    assert_eq!(raised[0]["__class"], "ErrorStateValetudoEvent");
    let path = format!("/api/v2/events/{}", raised[0]["id"].as_str().unwrap());
    assert_eq!(
        r.request(Method::GET, &path, Value::Null).await.1,
        raised[0]
    );
    let ack = format!("{path}/interact");
    assert_eq!(
        r.request(Method::PUT, &ack, json!({"interaction":"ok"}))
            .await
            .1["processed"],
        true
    );
    assert_eq!(
        r.request(Method::PUT, &ack, json!({"interaction":"ok"}))
            .await
            .0,
        500
    );
}
#[tokio::test]
async fn timers_store_edit_run_and_delete_in_utc() {
    let r = Rig::new();
    let input = json!({"hour":8,"minute":13,"dow":[5,1,3],"enabled":true,"label":"Office cleanup","action":{"type":"full_cleanup"}});
    assert_eq!(
        r.request(Method::POST, "/api/v2/timers", input.clone())
            .await
            .0,
        200
    );
    let (_, all) = r.request(Method::GET, "/api/v2/timers", Value::Null).await;
    let (id, t) = all.as_object().unwrap().iter().next().unwrap();
    assert_eq!(t["dow"], json!([1, 3, 5]));
    let path = format!("/api/v2/timers/{id}");
    assert_eq!(r.request(Method::GET, &path, Value::Null).await.1, *t);
    let mut change = input;
    change["hour"] = json!(0);
    assert_eq!(r.request(Method::PUT, &path, change).await.0, 200);
    assert_eq!(
        r.request(
            Method::PUT,
            &format!("{path}/action"),
            json!({"action":"execute_now"})
        )
        .await
        .0,
        200
    );
    assert_eq!(r.packets.lock().unwrap().last().unwrap(), &[170, 1, 1, 4]);
    assert_eq!(r.request(Method::DELETE, &path, Value::Null).await.0, 200);
    assert_eq!(r.request(Method::GET, &path, Value::Null).await.0, 404);
}

#[tokio::test]
async fn ui_bootstrap_serves_static_files_and_frontend_contracts() {
    let r = Rig::new();
    let root = r.dir.path().join("ui");
    std::fs::create_dir_all(&root).unwrap();
    if let Some(original) = std::env::var_os("TEST_VALETUDO_UI_DIR") {
        let original = std::path::PathBuf::from(original);
        for e in std::fs::read_dir(&original).unwrap() {
            let e = e.unwrap();
            std::os::unix::fs::symlink(e.path(), root.join(e.file_name())).unwrap();
        }
    } else {
        std::fs::write(
            root.join("index.html"),
            "<!doctype html><title>Valetudo</title>",
        )
        .unwrap();
    }
    let response = r
        .router
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let bytes = to_bytes(response.into_body(), 2_000_000).await.unwrap();
    let html = std::str::from_utf8(&bytes).unwrap();
    assert!(html.contains("Valetudo"));
    if let Some((_, src)) = html.split_once("src=\"") {
        let src = src.split('"').next().unwrap().trim_start_matches("./");
        let bundle = r
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/{src}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bundle.status(), 200, "{src}");
    }
    for url in [
        "/api/v2/robot",
        "/api/v2/robot/properties",
        "/api/v2/valetudo",
        "/api/v2/valetudo/version",
        "/api/v2/events",
        "/api/v2/robot/state/map",
        "/api/v2/robot/state/attributes",
        "/api/v2/valetudo/config/customizations",
    ] {
        let (status, body) = r.request(Method::GET, url, Value::Null).await;
        assert_eq!(status, 200);
        assert!(!body.is_null());
    }
    let (_, caps) = r
        .request(Method::GET, "/api/v2/robot/capabilities", Value::Null)
        .await;
    assert_eq!(caps.as_array().unwrap().len(), 40);
    for name in [
        "ManualControlCapability",
        "GoToLocationCapability",
        "ConsumableMonitoringCapability",
        "DuststreamingCapability",
    ] {
        assert!(!caps.as_array().unwrap().contains(&json!(name)));
    }
}

#[tokio::test]
async fn favorite_room_disappearance_map_reset_and_limits_are_visible() {
    let r = Rig::new();
    let route = "/api/v2/favorites";
    let input = json!({"name":"Bedrooms","kind":"rooms","items":[{"segmentId":"2","iterations":2}],"storePasses":false,"haButton":false});
    let (created, record) = r.request(Method::POST, route, input.clone()).await;
    assert_eq!(created, 201);
    assert_eq!(record["items"][0]["iterations"], 1);
    assert_eq!(r.request(Method::POST, route, input.clone()).await.0, 409);
    let id = record["id"].as_str().unwrap();
    let path = format!("{route}/{id}");
    let bytes = std::fs::read(r.dir.path().join("favorites.json")).unwrap();
    assert_eq!(
        r.request(Method::PUT, &path, json!({"name":"Bedrooms"}))
            .await
            .0,
        200
    );
    assert_eq!(
        bytes,
        std::fs::read(r.dir.path().join("favorites.json")).unwrap()
    );
    r.map.send_modify(|m| {
        Arc::make_mut(&mut m.as_mut().unwrap().json)["layers"]
            .as_array_mut()
            .unwrap()
            .pop();
    });
    let view = r.request(Method::GET, &path, Value::Null).await.1;
    assert_eq!(view["unavailableReason"], "missing_room");
    assert_eq!(view["canStart"], false);
    for changes in [
        json!({"name":""}),
        json!({"name":"x".repeat(41)}),
        json!({"kind":"both"}),
        json!({"items":[]}),
        json!({"items":[{"segmentId":"bad"}]}),
        json!({"haButton":3}),
        json!({"unknown":1}),
    ] {
        assert_eq!(r.request(Method::PUT, &path, changes).await.0, 400);
    }
    let zone = json!({"name":"Entry","kind":"zones","items":[{"x1":0,"y1":0,"x2":10,"y2":10}]});
    let (_, saved) = r.request(Method::POST, route, zone).await;
    let zid = saved["id"].as_str().unwrap();
    let map = r.map.borrow().clone();
    r.put(
        "MapResetCapability",
        json!({"action":"reset"}),
        &[170, 1, 45, 0],
    )
    .await;
    let mut map = map.unwrap();
    map.json = Arc::new((*map.json).clone());
    r.map.send_replace(Some(map));
    let zpath = format!("{route}/{zid}");
    assert_eq!(
        r.request(Method::GET, &zpath, Value::Null).await.1["needsReview"],
        true
    );
    assert_eq!(
        r.request(Method::POST, &format!("{zpath}/start"), Value::Null)
            .await
            .0,
        409
    );
    assert_eq!(
        r.request(Method::PUT, &zpath, json!({"review":true}))
            .await
            .0,
        200
    );
    assert_eq!(
        r.request(Method::GET, &zpath, Value::Null).await.1["canStart"],
        true
    );
}

#[tokio::test(start_paused = true)]
async fn invalid_timers_fail_before_actions_and_segment_preactions_follow_utc_schema() {
    let r = Rig::new();
    let path = "/api/v2/timers";
    let timer = json!({"hour":0,"minute":0,"dow":[4],"enabled":true,"action":{"type":"segment_cleanup","params":{"segment_ids":["1"],"iterations":2}},"pre_actions":[{"type":"fan_speed_control","params":{"value":"high"}}]});
    for (key, val) in [
        ("hour", json!(24)),
        ("minute", json!(60)),
        ("dow", json!([7])),
        ("dow", json!([])),
        ("action", json!({"type":"unknown"})),
        ("pre_actions", json!([{"type":"unknown"}])),
        (
            "pre_actions",
            json!([{"type":"fan_speed_control","params":{"value":"bad"}}]),
        ),
    ] {
        let mut bad = timer.clone();
        bad[key] = val;
        assert_eq!(r.request(Method::POST, path, bad).await.0, 400);
    }
    assert_eq!(r.request(Method::POST, path, timer).await.0, 200);
    let (_, list) = r.request(Method::GET, path, Value::Null).await;
    let id = list.as_object().unwrap().keys().next().unwrap();
    let event = format!("{path}/{id}/action");
    assert_eq!(
        r.request(Method::PUT, &event, json!({"action":"no"}))
            .await
            .0,
        400
    );
    assert_eq!(
        r.request(Method::PUT, &event, json!({"action":"execute_now"}))
            .await
            .0,
        200
    );
    let p = r.packets.lock().unwrap();
    assert_eq!(p[0], [170, 1, 80, 3]);
    assert_eq!(&p[1][..6], &[170, 1, 3, 1, 1, 2]);
}

#[tokio::test]
async fn invalid_geometry_and_options_send_no_wire_command() {
    let r = Rig::new();
    let zone = json!({"action":"clean","zones":[{"points":{"pA":{"x":0,"y":0},"pB":{"x":10,"y":0},"pC":{"x":10,"y":10},"pD":{"x":0,"y":10}}}]});
    for (path, value) in [
        ("/iterations", json!(4)),
        ("/zones/0/points/pB/x", json!(20)),
        ("/zones/0/points/pA/y", json!(-1)),
        ("/zones/0/points/pD/x", json!("a")),
    ] {
        let mut change = zone.clone();
        if let Some(target) = change.pointer_mut(path) {
            *target = value
        } else {
            change["iterations"] = value
        }
        assert_eq!(
            r.request(
                Method::PUT,
                "/api/v2/robot/capabilities/ZoneCleaningCapability",
                change
            )
            .await
            .0,
            400
        );
    }
    for (cap, body) in [
        (
            "MapSegmentationCapability",
            json!({"action":"start_segment_action","segment_ids":["1","1"]}),
        ),
        (
            "MapSegmentMaterialControlCapability",
            json!({"action":"set_material","segment_id":4,"material":"wood"}),
        ),
        ("DoNotDisturbCapability", json!({"enabled":true})),
        ("FanSpeedControlCapability/preset", json!({"name":"turbo"})),
    ] {
        assert_eq!(
            r.request(
                Method::PUT,
                &format!("/api/v2/robot/capabilities/{cap}"),
                body
            )
            .await
            .0,
            400
        );
    }
    assert_eq!(
        r.request(
            Method::PUT,
            "/api/v2/robot/capabilities/KeyLockCapability",
            json!({"enabled":true})
        )
        .await,
        (StatusCode::INTERNAL_SERVER_ERROR, json!("Invalid action"))
    );
    assert!(r.packets.lock().unwrap().is_empty());
}

#[tokio::test]
async fn inherited_caps_report_properties_and_reject_unknown_actions() {
    let r = Rig::new();
    let (_, caps) = r
        .request(Method::GET, "/api/v2/robot/capabilities", Value::Null)
        .await;
    for cap in caps.as_array().unwrap().iter().map(|v| v.as_str().unwrap()) {
        assert!(r.get(&format!("{cap}/properties")).await.is_object());
        let url = format!("/api/v2/robot/capabilities/{cap}");
        let (code, response) = r.request(Method::PUT, &url, json!({"action":"bad"})).await;
        if matches!(
            cap,
            "KeyLockCapability"
                | "CarpetModeControlCapability"
                | "MopDockMopAutoDryingControlCapability"
                | "MopExtensionControlCapability"
                | "MopExtensionFurnitureLegHandlingControlCapability"
                | "MopTwistControlCapability"
                | "CameraLightControlCapability"
                | "ObstacleAvoidanceControlCapability"
                | "PetObstacleAvoidanceControlCapability"
                | "ObstacleImagesCapability"
                | "CollisionAvoidantNavigationControlCapability"
        ) {
            assert_eq!(
                (code, response),
                (StatusCode::INTERNAL_SERVER_ERROR, json!("Invalid action")),
                "{cap}"
            );
        } else {
            assert!(code.is_client_error() || code == 501, "{cap}: {code}");
        }
    }
    assert_eq!(
        r.request(
            Method::GET,
            "/api/v2/robot/capabilities/UnknownCapability",
            Value::Null
        )
        .await
        .0,
        404
    );
    for url in [
        "LocateCapability/preset",
        "CleanRouteControlCapability/preset",
    ] {
        assert_eq!(
            r.request(
                Method::PUT,
                &format!("/api/v2/robot/capabilities/{url}"),
                json!({"name":"min"})
            )
            .await
            .0,
            404
        );
    }
    assert_eq!(
        r.request(
            Method::GET,
            "/api/v2/robot/capabilities/FanSpeedControlCapability",
            Value::Null
        )
        .await
        .0,
        404
    );
}

#[tokio::test]
async fn status_follows_firmware_flags_and_dock_errors() {
    let r = Rig::new();
    for (work, job, station, status, flag, component) in [
        (2, 1, 0, "docked", "resumable", ("water_tank_clean", "ok")),
        (9, 0, 0, "error", "none", ("dustbag", "ok")),
        (4, 0, 105, "error", "none", ("water_tank_clean", "missing")),
        (6, 0, 152, "error", "none", ("water_tank_dirty", "full")),
        (7, 0, 128, "error", "none", ("dustbag", "missing")),
        (8, 0, 13, "error", "none", ("dustbag", "full")),
    ] {
        r.state.send_modify(|s| {
            let snap = s.as_mut().unwrap();
            snap.status = status.into();
            let raw = Arc::make_mut(&mut snap.raw);
            raw[3] = work;
            raw[37] = job;
            raw[35] = station;
        });
        let attrs = r
            .request(Method::GET, "/api/v2/robot/state/attributes", Value::Null)
            .await
            .1;
        assert!(
            attrs
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["type"] == component.0 && a["value"] == component.1)
        );
        if work == 2 || work == 9 {
            assert_eq!(attrs.as_array().unwrap().last().unwrap()["flag"], flag);
        }
        if status == "error" {
            assert!(attrs.as_array().unwrap().last().unwrap()["error"]["message"].is_string());
        }
    }
    r.state
        .send_modify(|v| v.as_mut().unwrap().raw = vec![0; 2].into());
    assert_eq!(
        r.request(Method::GET, "/api/v2/robot/state/attributes", Value::Null)
            .await
            .1
            .as_array()
            .unwrap()
            .len(),
        2
    );
}
#[tokio::test]
async fn malformed_replies_cannot_change_data_or_synthesize_a_readback() {
    let r = Rig::new();
    for raw in [vec![], vec![170, 1, 144], vec![170, 1, 1, 1, 2, 3, 4, 5]] {
        r.pages.lock().unwrap().insert(0x90, raw);
        assert_eq!(
            r.request(
                Method::GET,
                "/api/v2/robot/capabilities/DoNotDisturbCapability",
                Value::Null
            )
            .await
            .0,
            502
        );
    }
    r.pages.lock().unwrap().get_mut(&0x93).unwrap()[4] = 12;
    assert_eq!(r.get("QuirksCapability").await[9]["value"], "every_15_m2");
    r.status_byte(53, 32);
    r.put(
        "ObstacleAvoidanceControlCapability",
        json!({"action":"enable"}),
        &[170, 1, 156, 44, 1],
    )
    .await;
    assert_ne!(
        r.packets
            .lock()
            .unwrap()
            .iter()
            .filter(|p| p.get(3..5) == Some(&[15, 1]))
            .count(),
        1
    );
}

#[tokio::test]
async fn embedded_wifi_scan_and_provision_handle_bad_inputs() {
    let r = Rig::new();
    for (ssid, password, kind) in [
        ("", "example", "wpa2_psk"),
        ("a", "example", "open"),
        (&"a".repeat(33), "example", "wpa2_psk"),
        ("a", &"p".repeat(65), "wpa2_psk"),
        ("newline\nssid", "pw", "wpa2_psk"),
    ] {
        let input = json!({"ssid":ssid,"credentials":{"type":kind,"typeSpecificSettings":{"password":password}}});
        assert_eq!(
            r.request(
                Method::PUT,
                "/api/v2/robot/capabilities/WifiConfigurationCapability",
                input
            )
            .await
            .0,
            400
        );
    }
    script(&r, "iw", "printf 'Not connected.\n'");
    assert_eq!(
        r.get("WifiConfigurationCapability").await["state"],
        "not_connected"
    );
    script(&r, "iw", "printf 'unknown\n'");
    assert_eq!(
        r.get("WifiConfigurationCapability").await["state"],
        "unknown"
    );
    script(&r, "iw", "exit 1");
    assert_eq!(
        r.request(
            Method::GET,
            "/api/v2/robot/capabilities/WifiScanCapability",
            Value::Null
        )
        .await
        .0,
        503
    );
    script(
        &r,
        "iw",
        "i=0; echo header; while test \"$i\" -lt 55; do printf 'BSS 02:00:00:00:00:%02x(on wlan0)\nsignal: bad\nSSID: Test\n' \"$i\"; i=$((i+1)); done",
    );
    assert_eq!(
        r.get("WifiScanCapability").await.as_array().unwrap().len(),
        50
    );
}

#[tokio::test]
async fn invalid_provisioning_peer_messages_stop_handshake() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    for bytes in [
        vec![0, 0, 0, 0, 0, 0],
        vec![238, 1, 0x80, 213, 255, 255],
        vec![238, 1, 0x80, 213, 0, 1, 0, 0],
        vec![
            238, 1, 0x80, 213, 0, 2, 1, 2, 90, 238, 1, 0x80, 208, 0, 1, 1, 82,
        ],
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let r = Rig::with_peer(listener.local_addr().unwrap());
        let peer = tokio::spawn(async move {
            let (mut conn, _) = listener.accept().await.unwrap();
            let mut read = [0; 8];
            conn.read_exact(&mut read).await.unwrap();
            conn.write_all(&bytes).await.unwrap();
            let mut buf = [0; 128];
            let _ = conn.read(&mut buf).await;
        });
        let (code,_)=r.request(Method::PUT,"/api/v2/robot/capabilities/WifiConfigurationCapability",json!({"ssid":"test","credentials":{"type":"wpa2_psk","typeSpecificSettings":{"password":"sample"}}})).await;
        assert_eq!(code, 502);
        peer.await.unwrap();
    }
}

#[tokio::test]
async fn embedded_map_and_image_reject_invalid_metadata() {
    let r = Rig::new();
    let dir = r.dir.path().join("oem/slam");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("room_cfg02.settings");
    let rename = "/api/v2/robot/capabilities/MapSegmentRenameCapability";
    let body = json!({"action":"rename_segment","name":"New","segment_id":1});
    assert_eq!(r.request(Method::PUT, rename, body.clone()).await.0, 404);
    std::fs::write(&path, vec![0; 100001]).unwrap();
    assert_eq!(r.request(Method::PUT, rename, body.clone()).await.0, 413);
    assert_eq!(
        r.get("MapSegmentationCapability")
            .await
            .as_array()
            .unwrap()
            .len(),
        2
    );
    std::fs::write(&path, "{}").unwrap();
    assert_eq!(r.request(Method::PUT, rename, body.clone()).await.0, 400);
    std::fs::write(&path, "{").unwrap();
    assert_eq!(r.request(Method::PUT, rename, body.clone()).await.0, 502);
    let mut long = body;
    long["name"] = json!("x".repeat(65));
    assert_eq!(r.request(Method::PUT, rename, long).await.0, 400);
    r.status_byte(70, 8);
    let dir = r.dir.path().join("userdata/aiimgs");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(r.dir.path().join("outside.jpg"), "secret").unwrap();
    std::os::unix::fs::symlink(r.dir.path().join("outside.jpg"), dir.join("escape.jpg")).unwrap();
    for image in [
        "/tmp/no.jpg",
        "/userdata/aiimgs/xx/y.jpg",
        "/userdata/aiimgs/skip.png",
        "/userdata/aiimgs/escape.jpg",
    ] {
        r.map.send_modify(|m|Arc::make_mut(&mut m.as_mut().unwrap().json)["entities"]=json!([{"type":"robot"},{"type":"obstacle","metaData":{"id":"sample","image":image}}]));
        assert_eq!(
            r.request(
                Method::GET,
                "/api/v2/robot/capabilities/ObstacleImagesCapability/img/sample",
                Value::Null
            )
            .await
            .0,
            404
        );
    }
}
#[tokio::test]
async fn network_policy_allows_unauthenticated_local_and_opted_out_external() {
    use axum::extract::ConnectInfo;
    for (block, peer) in [
        (true, "127.0.0.1:2"),
        (true, "[fd00::2]:2"),
        (true, "[fe80::2]:2"),
        (false, "203.0.113.1:2"),
    ] {
        let r = Rig::new();
        let public = besenrein_api::protect(
            r.router,
            besenrein_api::AccessPolicy {
                block_external: block,
                ..Default::default()
            },
        );
        let req = Request::builder()
            .uri("/api/v2/robot")
            .extension(ConnectInfo(peer.parse::<std::net::SocketAddr>().unwrap()))
            .body(Body::empty())
            .unwrap();
        assert_eq!(public.oneshot(req).await.unwrap().status(), 200);
    }
}
#[tokio::test]
async fn events_bound_error_flood_without_raising_duplicates() {
    let r = Rig::new();
    for _ in 0..55 {
        r.state
            .send_modify(|v| v.as_mut().unwrap().status = "docked".into());
        let _ = r.request(Method::GET, "/api/v2/events", Value::Null).await;
        r.state
            .send_modify(|v| v.as_mut().unwrap().status = "error".into());
        let _ = r.request(Method::GET, "/api/v2/events", Value::Null).await;
    }
    let list = r
        .request(Method::GET, "/api/v2/events", Value::Null)
        .await
        .1;
    assert_eq!(list.as_array().unwrap().len(), 50);
    let interact = format!(
        "/api/v2/events/{}/interact",
        list[0]["id"].as_str().unwrap()
    );
    assert_eq!(r.request(Method::PUT, &interact, json!({})).await.0, 400);
    assert_eq!(
        r.request(Method::PUT, &interact, json!({"interaction":"bad"}))
            .await
            .0,
        500
    );
    r.state.send_replace(None);
    assert_eq!(
        r.request(Method::GET, "/api/v2/events", Value::Null)
            .await
            .1,
        list
    );
}

#[tokio::test]
async fn selected_rooms_and_zones_reject_out_of_range_geometry() {
    let r = Rig::new();
    let cap = "/api/v2/robot/capabilities/MapSegmentationCapability";
    for ids in [json!([]), json!([0]), json!([3]), json!(vec![1; 11])] {
        assert_eq!(
            r.request(
                Method::PUT,
                cap,
                json!({"action":"start_segment_action","segment_ids":ids})
            )
            .await
            .0,
            400
        );
    }
    let cap = "/api/v2/robot/capabilities/ZoneCleaningCapability";
    for (x1, y1, x2, y2) in [
        (-5, 0, 5, 5),
        (0, 0, 200, 5),
        (0, 0, 1, 10),
        (0, 0, 10, 1),
        (0, -1, 10, 5),
        (0, 0, 5, 150),
    ] {
        let points = json!({"pA":{"x":x1,"y":y1},"pB":{"x":x2,"y":y1},"pC":{"x":x2,"y":y2},"pD":{"x":x1,"y":y2}});
        assert_eq!(
            r.request(
                Method::PUT,
                cap,
                json!({"action":"clean","zones":[{"points":points}]})
            )
            .await
            .0,
            400
        );
    }
    let cap = "/api/v2/robot/capabilities/CombinedVirtualRestrictionsCapability";
    let z = json!({"type":"regular","points":{"pA":{"x":0,"y":0},"pC":{"x":5,"y":5}}});
    assert_eq!(
        r.request(
            Method::PUT,
            cap,
            json!({"virtualWalls":[],"restrictedZones":vec![z;11]})
        )
        .await
        .0,
        400
    );
    assert!(r.packets.lock().unwrap().is_empty());
}
#[tokio::test]
async fn duplicate_names_and_invalid_favorite_items_fail_without_writes() {
    let r = Rig::new();
    let path = "/api/v2/favorites";
    let base = json!({"kind":"rooms","name":"Desk","items":[{"segmentId":"1","iterations":2}]});
    for (kind, items) in [
        ("rooms", json!([{"segmentId":1},{"segmentId":1}])),
        ("rooms", json!(vec![json!({"segmentId":1}); 11])),
        ("zones", json!(vec![json!({}); 6])),
        ("zones", json!([{"x1":0,"x2":0,"y1":0,"y2":10}])),
        ("zones", json!([{"x1":0,"x2":5,"y1":0,"y2":0}])),
    ] {
        let mut input = base.clone();
        input["kind"] = json!(kind);
        input["items"] = items;
        assert_eq!(r.request(Method::POST, path, input).await.0, 400);
    }
    assert!(!r.dir.path().join("favorites.json").exists());
    let (_, one) = r.request(Method::POST, path, base.clone()).await;
    let mut two = base;
    two["name"] = json!("Bed");
    assert_eq!(r.request(Method::POST, path, two).await.0, 201);
    let id = one["id"].as_str().unwrap();
    assert_eq!(
        r.request(Method::PUT, &format!("{path}/{id}"), json!({"name":"Bed"}))
            .await
            .0,
        409
    );
    r.state
        .send_modify(|v| v.as_mut().unwrap().status = "returning".into());
    assert_eq!(
        r.request(Method::GET, path, Value::Null).await.1[0]["unavailableReason"],
        "job_active"
    );
    r.state.send_replace(None);
    assert_eq!(
        r.request(Method::GET, path, Value::Null).await.1[0]["unavailableReason"],
        "unavailable"
    );
}
#[tokio::test]
async fn firmware_version_is_read_from_embedded_version_file() {
    let r = Rig::new();
    let dir = r.dir.path().join("etc");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("version.conf");
    std::fs::write(&path, "midea_J15_V6.65.529\n").unwrap();
    assert_eq!(
        r.request(Method::GET, "/api/v2/robot/properties", Value::Null)
            .await
            .1["firmwareVersion"],
        "V6.65.529"
    );
    std::fs::write(&path, "").unwrap();
    assert_eq!(
        r.request(Method::GET, "/api/v2/robot/properties", Value::Null)
            .await
            .1,
        json!({})
    );
}

#[tokio::test]
async fn acknowledgement_status_is_interpreted_by_command() {
    let r = Rig::with_setting_reply("127.0.0.1:9".parse().unwrap(), 5);
    r.put(
        "BasicControlCapability",
        json!({"action":"pause"}),
        &[0xaa, 1, 1, 5],
    )
    .await;
    for (path, body) in [
        ("FanSpeedControlCapability/preset", json!({"name":"high"})),
        (
            "WaterUsageControlCapability/preset",
            json!({"name":"medium"}),
        ),
        (
            "OperationModeControlCapability/preset",
            json!({"name":"vacuum"}),
        ),
        (
            "MopDockMopWashTemperatureControlCapability",
            json!({"temperature":"hot"}),
        ),
        (
            "MapSegmentMaterialControlCapability",
            json!({"action":"set_material","segment_id":"2","material":"tile"}),
        ),
        (
            "MapSegmentEditCapability",
            json!({"action":"join_segments","segment_a_id":"1","segment_b_id":"2"}),
        ),
    ] {
        let (code, _) = r
            .request(
                Method::PUT,
                &format!("/api/v2/robot/capabilities/{path}"),
                body,
            )
            .await;
        assert_eq!(code, 502, "{path}");
    }
}

#[tokio::test]
async fn system_information_reports_live_process_and_normalized_cpu_usage() {
    let r = Rig::new();
    let (status, diagnostics) = r
        .request(Method::GET, "/api/v2/system/runtime/info", Value::Null)
        .await;
    assert_eq!(status, 200);
    assert_eq!(diagnostics["pid"], std::process::id());
    assert_eq!(
        diagnostics["execPath"],
        std::env::current_exe().unwrap().to_str().unwrap()
    );
    assert!(diagnostics["uid"].is_number() && diagnostics["gid"].is_number());
    assert!(
        diagnostics["env"]
            .as_object()
            .unwrap()
            .keys()
            .all(|k| matches!(k.as_str(), "LANG" | "LC_ALL" | "TZ"))
    );
    let (status, host) = r
        .request(Method::GET, "/api/v2/system/host/info", Value::Null)
        .await;
    assert_eq!(status, 200);
    assert!(host["mem"]["total"].as_u64().unwrap() >= host["mem"]["free"].as_u64().unwrap());
    assert!(
        host["mem"]["valetudo_max"].as_u64().unwrap()
            >= host["mem"]["valetudo_current"].as_u64().unwrap()
    );
    assert!(host["load"]["1"].as_f64().unwrap() >= 0.0);
    let cpus = host["cpus"].as_array().unwrap();
    assert!(!cpus.is_empty());
    assert!(
        cpus.iter()
            .all(|v| (0.0..=100.0).contains(&v["usage"]["user"].as_f64().unwrap()))
    );
}

#[tokio::test]
async fn ui_customizations_persist_and_unsupported_reset_is_explicit() {
    let r = Rig::new();
    let path = "/api/v2/valetudo/config/customizations";
    assert_eq!(
        r.request(Method::PUT, path, json!({"friendlyName":false}))
            .await
            .0,
        400
    );
    assert_eq!(
        r.request(Method::PUT, path, json!({"friendlyName":"x".repeat(10000)}))
            .await
            .0,
        413
    );
    let next = json!({"friendlyName":"Entryway"});
    assert_eq!(r.request(Method::PUT, path, next.clone()).await.0, 200);
    assert_eq!(r.request(Method::GET, path, Value::Null).await.1, next);
    let stored: Value =
        serde_json::from_slice(&std::fs::read(r.dir.path().join("ui-preferences.json")).unwrap())
            .unwrap();
    assert_eq!(stored["customizations"], next);
    for (action, code) in [
        ("dismissWelcomeDialog", 200),
        ("restoreDefaultConfiguration", 501),
        ("unknown", 400),
    ] {
        assert_eq!(
            r.request(
                Method::PUT,
                "/api/v2/valetudo/action",
                json!({"action":action})
            )
            .await
            .0,
            code
        );
    }
    assert_eq!(
        r.request(Method::GET, "/api/v2/valetudo", Value::Null)
            .await
            .1["welcomeDialogDismissed"],
        true
    );
}

fn captured_json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn replay_docked_observations(r: &Rig) -> Vec<Snapshot> {
    let mut requests = HashMap::new();
    let mut states = Vec::new();
    let mut carpet_reply = None;
    for line in include_str!("../../../fixtures/captures/C7/idle-polls.jsonl").lines() {
        let record = captured_json(line);
        let hex = record["frame_hex"].as_str().unwrap();
        assert_eq!(hex.len() % 2, 0);
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let frame = decode(&bytes).unwrap();
        let nonce = record["nonce"].as_str().unwrap();
        match record["direction"].as_str().unwrap() {
            "to-firmware" => {
                assert!(
                    requests
                        .insert(nonce.to_owned(), frame.payload.to_vec())
                        .is_none()
                );
            }
            "from-firmware" => {
                // The first reply precedes the capture window. Notifications have no matching request.
                let Some(request) = requests.remove(nonce) else {
                    continue;
                };
                assert_eq!(frame.kind, 3);
                assert!(frame.payload.starts_with(&request));
                match request.as_slice() {
                    [0xaa, 1, 1] => states.push(Snapshot::parse(&bytes).unwrap()),
                    [0xaa, 1, 0xab] => carpet_reply = Some(frame.payload.to_vec()),
                    other => panic!("Unexpected reply to {other:?}"),
                }
            }
            direction => panic!("Unexpected direction {direction}"),
        }
    }
    assert!(requests.is_empty());
    r.state.send_replace(Some(states.first().unwrap().clone()));
    let mut pages = r.pages.lock().unwrap();
    pages.insert(0xab, carpet_reply.unwrap());
    // These three wire replies were not captured. The installed source supplies their layouts
    // and the live C2/C3 REST observations supply their decoded settings.
    pages.insert(0xaa, vec![0xaa, 1, 0xaa, 1, 2, 0, 0, 0, 0, 2, 0]);
    pages.insert(0x93, vec![0xaa, 1, 0x93, 0, 15, 3, 0, 0]);
    pages.insert(0x94, vec![0xaa, 1, 0x94, 5, 0, 0]);
    states
}

#[tokio::test]
async fn installed_robot_inventory_and_every_quirk_match_live_responses() {
    let r = Rig::new();
    replay_docked_observations(&r);
    let c1 = captured_json(include_str!("../../../fixtures/captures/C1/rest.json"));
    let robot = &c1["GET /api/v2/robot"];
    let capabilities = captured_json(include_str!(
        "../../../fixtures/captures/C2/capabilities.json"
    ));
    let mut quirks = captured_json(include_str!("../../../fixtures/captures/C2/quirks.json"));
    for record in quirks["records"].as_array_mut().unwrap() {
        // The collector adds the Python type name for the captured value.
        assert_eq!(
            record.as_object_mut().unwrap().remove("value_type"),
            Some(json!("str"))
        );
        assert!(record["value"].is_string());
    }
    for (path, capture, body_key) in [
        ("/api/v2/robot", robot, "body"),
        ("/api/v2/robot/capabilities", &capabilities, "ordered_ids"),
        (
            "/api/v2/robot/capabilities/QuirksCapability",
            &quirks,
            "records",
        ),
    ] {
        let (status, body) = r.request(Method::GET, path, Value::Null).await;
        assert_eq!(json!(status.as_u16()), capture["status"], "{path}");
        assert_eq!(body, capture[body_key], "{path}");
    }
    let capture = captured_json(include_str!("../../../fixtures/captures/C2/timers.json"));
    let (status, timers) = r.request(Method::GET, "/api/v2/timers", Value::Null).await;
    assert_eq!(json!(status.as_u16()), capture["status"]);
    assert_eq!(capture["top_level_type"], "dict");
    assert_eq!(json!(timers.as_object().unwrap().len()), capture["count"]);
}

#[tokio::test]
async fn installed_capability_gets_match_all_observed_statuses_and_bodies() {
    let r = Rig::new();
    replay_docked_observations(&r);
    let capture = captured_json(include_str!("../../../fixtures/captures/C3/routes.json"));
    for (relative, observation) in capture.as_object().unwrap() {
        let path = format!("/api/v2{relative}");
        let (status, result) = r.request(Method::GET, &path, Value::Null).await;
        assert_eq!(json!(status.as_u16()), observation["status"], "{path}");
        assert_eq!(result, observation["body"], "{path}");
    }
}

#[tokio::test(start_paused = true)]
async fn installed_docked_attribute_polls_match_in_order_five_seconds_apart() {
    let r = Rig::new();
    let states = replay_docked_observations(&r);
    let capture = captured_json(include_str!(
        "../../../fixtures/captures/C6/attributes-twice.json"
    ));
    let samples = capture["samples"].as_array().unwrap();
    let statuses = capture["statuses"].as_array().unwrap();
    assert_eq!(statuses.len(), samples.len());
    assert_eq!(samples.len(), 2);
    for (index, sample) in samples.iter().enumerate() {
        if index > 0 {
            tokio::time::advance(std::time::Duration::from_secs(
                capture["interval_s"].as_u64().unwrap(),
            ))
            .await;
        }
        // C6 and C7 were collected independently while docked. Each GET uses a different confirmed C7 poll.
        r.state.send_replace(Some(states[index].clone()));
        let (status, attributes) = r
            .request(Method::GET, "/api/v2/robot/state/attributes", Value::Null)
            .await;
        assert_eq!(json!(status.as_u16()), statuses[index]);
        assert_eq!(&attributes, sample);
    }
}

#[tokio::test]
async fn installed_high_water_byte_round_trips_without_normalizing_unknown_grades() {
    let r = Rig::new();
    r.put(
        "WaterUsageControlCapability/preset",
        json!({"name":"high"}),
        &[0xaa, 1, 0x51, 120],
    )
    .await;
    for (byte, reported) in [(120, Some("high")), (122, None), (115, Some("medium"))] {
        r.status_byte(10, byte);
        let (status, attributes) = r
            .request(Method::GET, "/api/v2/robot/state/attributes", Value::Null)
            .await;
        assert_eq!(status, 200);
        let water = attributes
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["type"] == "water_grade");
        assert_eq!(water.and_then(|v| v["value"].as_str()), reported);
        if let Some(selection) = water {
            assert_eq!(selection["metaData"]["rawValue"], byte);
        }
    }
    assert_eq!(r.packets.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn installed_rejects_quirk_id_in_the_url() {
    let r = Rig::new();
    let url = "/api/v2/robot/capabilities/QuirksCapability/afa83002-87db-43bb-b8ff-e4b38863a5d3";
    let response = r
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri(url)
                .body(Body::from(r#"{"value":"off"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
    assert_eq!(
        response.headers()["content-type"],
        "text/html; charset=utf-8"
    );
    let bytes = to_bytes(response.into_body(), 1024).await.unwrap();
    assert!(
        std::str::from_utf8(&bytes)
            .unwrap()
            .contains(&format!("<pre>Cannot PUT {url}</pre>"))
    );
    assert!(r.packets.lock().unwrap().is_empty());
}

#[path = "support/installed_settings.rs"]
mod installed_settings;

#[tokio::test]
async fn installed_dock_settings_reply_preserves_the_other_fields() {
    let r = Rig::new();
    let payload = vec![0xaa, 2, 0x93, 0, 15, 3, 20, 3];
    r.pages.lock().unwrap().insert(0x93, payload.clone());
    let inventory = r.get("QuirksCapability").await;
    let quirk = inventory
        .as_array()
        .unwrap()
        .iter()
        .find(|q| q["title"] == "Mop Cleaning Frequency")
        .unwrap();
    assert_eq!(quirk["value"], "every_15_m2");
    r.put(
        "QuirksCapability",
        json!({"id":quirk["id"],"value":"every_5_m2"}),
        &[0xaa, 1, 0x59, 0, 5, 3, 20, 3],
    )
    .await;
    for (page, reply) in [
        (0x93, vec![0xaa, 3, 0x93]),
        (0x93, vec![0xaa, 2, 0x94]),
        (0xaa, vec![0xaa, 2, 0xaa]),
    ] {
        r.pages.lock().unwrap().insert(page, reply);
        let (status, _) = r
            .request(
                Method::GET,
                "/api/v2/robot/capabilities/QuirksCapability",
                Value::Null,
            )
            .await;
        assert_eq!(status, 502);
        r.pages.lock().unwrap().insert(0x93, payload.clone());
    }
}

#[tokio::test]
async fn static_assets_negotiate_gzip_and_revalidate_cache_tags() {
    let rig = Rig::new();
    let directory = rig.dir.path().join("ui/assets");
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("map-1234.js"), "plain").unwrap();
    std::fs::write(directory.join("map-1234.js.gz"), b"fixture").unwrap();
    let fetch = |path: &str, tag: &str| {
        rig.router.clone().oneshot(
            Request::builder()
                .uri(path)
                .header("accept-encoding", "gzip")
                .header("if-none-match", tag)
                .body(Body::empty())
                .unwrap(),
        )
    };
    let result = fetch("/assets/map-1234.js", "").await.unwrap();
    assert_eq!(result.status(), StatusCode::OK);
    assert_eq!(result.headers()["content-encoding"], "gzip");
    assert!(
        result.headers()["cache-control"]
            .to_str()
            .unwrap()
            .contains("immutable")
    );
    let tag = result.headers()["etag"].to_str().unwrap();
    assert_eq!(
        fetch("/assets/map-1234.js", tag).await.unwrap().status(),
        StatusCode::NOT_MODIFIED
    );
    std::fs::write(rig.dir.path().join("ui/index.html"), "entry").unwrap();
    let entry = fetch("/", "").await.unwrap();
    assert_eq!(entry.headers()["cache-control"], "no-cache");
    assert!(entry.headers().contains_key("content-security-policy"));
    assert_eq!(
        fetch("/assets/missing-123.js", tag).await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn firmware_diagnostics_reads_bounded_redacted_crashes_and_separate_freshness() {
    let r = Rig::new();
    let url = "/api/v2/system/firmware/diagnostics";
    let (status, missing) = r.request(Method::GET, url, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(missing["firmwareFresh"], true);
    assert_eq!(missing["crashLog"]["available"], false);
    assert!(missing["unknownRequests"].is_array());
    let directory = r.dir.path().join("userdata/logs/crash");
    std::fs::create_dir_all(&directory).unwrap();
    let data = format!(
        "{}\n2026-11-21 16:10:01 signal 6\nprivate-text MapService::_cleanRecordUpload\n2026-11-21 16:17:55 signal 6\nMapService::_cleanRecordUpload\n",
        "x".repeat(32768)
    );
    std::fs::write(directory.join("crash_iot_node.txt"), data).unwrap();
    r.state.send_replace(None);
    let (_, response) = r.request(Method::GET, url, Value::Null).await;
    assert_eq!(response["firmwareFresh"], false);
    assert_eq!(
        response["crashLog"],
        json!({"available":true,"truncated":true,"count":2,"lastTimestamp":"2026-11-21 16:17:55"})
    );
    assert!(!response.to_string().contains("private-text"));
}

#[tokio::test]
async fn persistent_pass_counts_and_favorite_room_options_use_the_selected_wire_values() {
    let r = Rig::new();
    let raw = r.state.borrow().as_ref().unwrap().raw.to_vec();
    r.pages.lock().unwrap().insert(1, raw);
    let (status,created)=r.request(Method::POST,"/api/v2/favorites",json!({"name":"Options","kind":"rooms","items":[{"segmentId":"1","iterations":1}],"jobOptions":{"FanSpeedControlCapability":"low"}})).await;
    assert_eq!(status, 201);
    let path = format!(
        "/api/v2/favorites/{}/start",
        created["id"].as_str().unwrap()
    );
    let (status, _) = r
        .request(
            Method::POST,
            &path,
            json!({"iterations":3,"saveDefault":true}),
        )
        .await;
    assert_eq!(status, 200);
    let packets = r.packets.lock().unwrap().clone();
    let room = packets.last().unwrap();
    assert_eq!(&room[..6], &[0xaa, 1, 3, 1, 1, 3]);
    assert_eq!(room[8], 1, "selected fan speed in the room command");
    assert_eq!(
        r.request(Method::GET, "/api/v2/robot/job-defaults", Value::Null)
            .await
            .1,
        json!({"rooms":3,"zones":1})
    );
    assert!(!r.dir.path().join("job-restore.json").exists());
    assert_eq!(
        r.request(Method::POST, &path, json!({"iterations":4}))
            .await
            .0,
        400
    );
    assert_eq!(
        r.request(
            Method::POST,
            &path,
            json!({"jobOptions":{"CleanRouteControlCapability":"quick"},"saveDefault":true})
        )
        .await
        .0,
        400
    );
    assert_eq!(
        r.request(
            Method::POST,
            &path,
            json!({"jobOptions":{"unsupported":"low"}})
        )
        .await
        .0,
        400
    );
}
