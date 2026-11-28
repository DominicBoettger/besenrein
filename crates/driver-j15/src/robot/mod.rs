//! Modified Rust adaptation of Valetudo protocol or compatibility behavior. See NOTICE.

mod embedded;
mod events;
mod favorites;
use besenrein_driver::{BrokerCommand, SERVICE_VERSION, identity};
mod jobs;
mod maps;
mod preferences;
pub mod quiet;
mod settings;
mod system;
pub use system::vendor_guard_report;
mod timers;
mod ui;

use crate::{Command, Link, MapSnapshot, Snapshot, decode, encode};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path as Param, State},
    http::{Method, StatusCode, Uri},
    response::{Html, IntoResponse, Response},
    routing::{get, post, put},
};
use serde_json::{Value, json};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};
use tokio::sync::{Mutex as AsyncMutex, oneshot};

type Result<T> = std::result::Result<T, Error>;
static CAPS: LazyLock<Vec<&'static str>> =
    LazyLock::new(|| serde_json::from_str(include_str!("capabilities.json")).unwrap());
#[derive(Clone, Debug, PartialEq, Eq)]
enum Error {
    Invalid,
    InvalidToggleAction,
    Interaction,
    Missing,
    Offline,
    Busy,
    Protocol,
    Limit,
    Conflict,
    Storage,
    Unsupported,
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let (code, msg) = match self {
            Self::InvalidToggleAction => {
                return (StatusCode::INTERNAL_SERVER_ERROR, Json("Invalid action")).into_response();
            }
            Self::Interaction => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to interact with event",
            ),
            Self::Invalid => (StatusCode::BAD_REQUEST, "Invalid capability request"),
            Self::Missing => (StatusCode::NOT_FOUND, "Resource not found"),
            Self::Offline => (StatusCode::SERVICE_UNAVAILABLE, "Firmware unavailable"),
            Self::Busy => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Firmware command queue busy",
            ),
            Self::Protocol => (StatusCode::BAD_GATEWAY, "Invalid firmware response"),
            Self::Limit => (StatusCode::PAYLOAD_TOO_LARGE, "Storage limit exceeded"),
            Self::Conflict => (
                StatusCode::CONFLICT,
                "Selection, map or robot state has changed",
            ),
            Self::Storage => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Persistent storage unavailable",
            ),
            Self::Unsupported => (
                StatusCode::NOT_IMPLEMENTED,
                "Capability operation unavailable",
            ),
        };
        (code, Json(json!({"error":msg}))).into_response()
    }
}

type App = Arc<AppState>;

struct AppState {
    quiet: quiet::Quiet,
    link: Arc<Link>,
    events: Arc<Mutex<events::Events>>,
    embedded: Arc<embedded::Embedded>,
    store: Arc<Mutex<favorites::Store>>,
    write_lock: Arc<AsyncMutex<()>>,
    jobs: Arc<jobs::Journal>,
    timers: Arc<Mutex<timers::Timers>>,
    system_id: Arc<str>,
    started: std::time::Instant,
    preferences: Arc<Mutex<preferences::Preferences>>,
    sse_slots: Arc<tokio::sync::Semaphore>,
    invalidated_map: Arc<Mutex<std::sync::Weak<Value>>>,
}
impl AppState {
    fn snapshot(&self) -> Result<Snapshot> {
        self.link.state.borrow().clone().ok_or(Error::Offline)
    }
    fn map(&self) -> Result<MapSnapshot> {
        self.snapshot()?;
        let mut map = self.link.map.borrow().clone().ok_or(Error::Offline)?;
        if self
            .invalidated_map
            .lock()
            .map_err(|_| Error::Storage)?
            .upgrade()
            .is_some_and(|old| Arc::ptr_eq(&old, &map.json))
        {
            return Err(Error::Offline);
        }
        if let Some(names) = self.embedded.room_names()
            && let Some(rooms) = names["rooms"].as_array()
            && let Some(layers) = Arc::make_mut(&mut map.json)["layers"].as_array_mut()
        {
            for layer in layers.iter_mut().filter(|l| l["type"] == "segment") {
                let Ok(id) = maps::segment_id(&layer["metaData"]["segmentId"]) else {
                    continue;
                };
                if let Some(room) = rooms.iter().find(|r| maps::segment_id(&r["id"]) == Ok(id)) {
                    if let Some(name) = room.get("name") {
                        layer["metaData"]["name"] = name.clone();
                    }
                    if let Some(material) = room["groundMaterialType"].as_u64() {
                        layer["metaData"]["material"] = json!(match material {
                            2 => "wood",
                            3 => "tile",
                            _ => "generic",
                        });
                    }
                }
            }
        }
        Ok(map)
    }
    fn invalidate_map(&self) -> Result<()> {
        self.store
            .lock()
            .map_err(|_| Error::Storage)?
            .invalidate_zones()?;
        if let Some(map) = self.link.map.borrow().as_ref() {
            *self.invalidated_map.lock().map_err(|_| Error::Storage)? = Arc::downgrade(&map.json);
        }
        Ok(())
    }
    async fn exchange(&self, kind: u8, op: u8, bytes: &[u8]) -> Result<Vec<u8>> {
        self.snapshot()?;
        let mut payload = vec![0xaa, 1, op];
        payload.extend(bytes);
        let packet = encode(kind, &payload).map_err(|_| Error::Invalid)?;
        let (reply, rx) = oneshot::channel();
        self.link
            .commands
            .try_send(Command { packet, reply })
            .map_err(|_| Error::Busy)?;
        let response = tokio::time::timeout(Duration::from_secs(6), rx)
            .await
            .map_err(|_| Error::Offline)?
            .map_err(|_| Error::Offline)?
            .map_err(|_| Error::Offline)?;
        let frame = decode(&response).map_err(|_| Error::Protocol)?;
        // The J15 answers the AA 01 93 dock-settings query with AA 02 93.
        let dock_settings_reply =
            kind == 3 && op == 0x93 && frame.payload.starts_with(&[0xaa, 2, 0x93]);
        if frame.device != 0xb8
            || frame.kind != kind
            || !(frame.payload.starts_with(&[0xaa, 1, op]) || dock_settings_reply)
        {
            return Err(Error::Protocol);
        }
        Ok(frame.payload.to_owned())
    }
    async fn query(&self, op: u8) -> Result<Vec<u8>> {
        if op == 1 {
            return Ok(self.snapshot()?.raw.to_vec());
        }
        self.exchange(3, op, &[]).await
    }
    async fn set(&self, op: u8, bytes: &[u8]) -> Result<()> {
        let result = self.exchange(2, op, bytes).await?;
        // Pinned J15 handlers inspect the fourth byte for these settings only.
        if matches!(op, 0x26 | 0x27 | 0x31 | 0x50 | 0x51 | 0x58 | 0xc5) && result.get(3) != Some(&0)
        {
            return Err(Error::Protocol);
        }
        Ok(())
    }
}

async fn inventory() -> Json<Value> {
    Json(json!(*CAPS))
}
fn check(name: &str) -> Result<()> {
    if CAPS.contains(&name) {
        Ok(())
    } else {
        Err(Error::Missing)
    }
}

pub fn router_with_quiet(
    link: Link,
    data_dir: &Path,
    root: PathBuf,
    provision_addr: std::net::SocketAddr,
    quiet: quiet::Quiet,
) -> io::Result<(Router, tokio::sync::watch::Receiver<()>)> {
    if !provision_addr.ip().is_loopback() {
        return Err(io::Error::other("Provisioning peer must be on loopback"));
    }
    let config_path = std::env::var_os("VALETUDO_CONFIG_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| data_dir.join("config.json"));
    let config = match std::fs::File::open(config_path) {
        Ok(file) => {
            use std::io::Read;
            let config: Value = serde_json::from_reader(file.take(1024 * 1024))?;
            config
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e),
    };
    let app = Arc::new(AppState {
        quiet,
        events: Arc::new(Mutex::new(events::Events::default())),
        link: Arc::new(link),
        embedded: Arc::new(embedded::Embedded {
            root,
            provision_addr,
        }),
        store: Arc::new(Mutex::new(favorites::Store::open(data_dir)?)),
        jobs: Arc::new(jobs::Journal::open(data_dir)?),
        write_lock: Arc::new(AsyncMutex::new(())),
        timers: Arc::new(Mutex::new(timers::Timers::open(
            data_dir,
            &config["timers"],
        )?)),
        started: std::time::Instant::now(),
        preferences: Arc::new(Mutex::new(preferences::Preferences::open(
            data_dir, &config,
        )?)),
        system_id: Arc::from(
            config
                .pointer("/mqtt/identity/identifier")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(identity::default_id),
        ),
        sse_slots: Arc::new(tokio::sync::Semaphore::new(5)),
        invalidated_map: Arc::new(Mutex::new(std::sync::Weak::new())),
    });
    let (shutdown, rx) = tokio::sync::watch::channel(false);
    let event_updates = {
        let mut events = app
            .events
            .lock()
            .map_err(|_| io::Error::other("Event store unavailable"))?;
        if !app
            .embedded
            .root
            .join("userdata/ai_models/cod-detect-large.bin")
            .is_file()
        {
            events.raise(
                "midea_ai_model".into(),
                "MissingResourceValetudoEvent",
                "The large obstacle detection AI model is missing.",
            );
        }
        if app
            .store
            .lock()
            .map_err(|_| io::Error::other("Favorite store unavailable"))?
            .damaged
        {
            events.raise(
                "favorites_storage".into(),
                "MissingResourceValetudoEvent",
                "Favorite storage needs attention. Check favorites.json and its backup.",
            );
        }
        events.subscribe()
    };
    events::watch_state(app.events.clone(), app.link.state.clone(), rx.clone());
    jobs::watch(app.clone(), rx.clone());
    timers::schedule(app.clone(), rx);
    let capability_routes = Router::new()
        .route("/", get(inventory))
        .route("/{name}/properties", get(capability_properties))
        .route("/{name}/presets", get(presets))
        .route("/{name}/preset", put(set_preset))
        .route("/{name}", get(read).put(set_capability))
        .route("/ObstacleImagesCapability/img/{id}", get(embedded::image))
        .fallback(unknown_capability_path);

    let router = Router::new()
        .nest("/api/v2/robot/capabilities", capability_routes)
        .route("/api/v2/robot", get(robot_info))
        .route("/api/v2/robot/job-defaults", get(preferences::job_defaults))
        .route("/api/v2/robot/properties", get(ui::properties))
        .route("/api/v2/robot/state", get(robot_state))
        .route("/api/v2/robot/state/map", get(robot_map))
        .route("/api/v2/robot/state/attributes", get(robot_attributes))
        .route("/api/v2/robot/state/sse", get(state_stream))
        .route("/api/v2/robot/state/attributes/sse", get(attribute_stream))
        .route("/api/v2/robot/state/map/sse", get(map_stream))
        .route("/api/v2/valetudo", get(preferences::info))
        .route(
            "/api/v2/valetudo/config/customizations",
            get(preferences::get).put(preferences::put),
        )
        .route(
            "/api/v2/valetudo/config/quiet-volume",
            get(quiet::get).put(quiet::put),
        )
        .route("/api/v2/valetudo/action", put(preferences::action))
        .route("/api/v2/system/host/info", get(system::host))
        .route("/api/v2/system/runtime/info", get(system::runtime))
        .route("/api/v2/system/firmware/diagnostics", get(system::firmware))
        .route("/api/v2/events", get(events::list))
        .route("/api/v2/events/{id}", get(events::get))
        .route("/api/v2/events/{id}/interact", put(events::interact))
        .route("/api/v2/timers", get(timers::list).post(timers::create))
        .route("/api/v2/timers/properties", get(timers::properties))
        .route(
            "/api/v2/timers/{id}",
            get(timers::get).put(timers::update).delete(timers::delete),
        )
        .route("/api/v2/timers/{id}/action", put(timers::action))
        .route(
            "/api/v2/favorites",
            get(favorites::list).post(favorites::create),
        )
        .route(
            "/api/v2/favorites/{id}",
            get(favorites::get)
                .put(favorites::update)
                .delete(favorites::delete),
        )
        .route("/api/v2/favorites/{id}/start", post(favorites::start))
        .layer(DefaultBodyLimit::max(100_000))
        .layer(axum::Extension(shutdown))
        .with_state(app);
    Ok((router, event_updates))
}

async fn robot_info() -> Json<Value> {
    Json(json!({
        "manufacturer":"Eureka","modelName":"J15 Max Ultra","implementation":"MideaJ15MaxUltraValetudoRobot",
        "modelDetails":{"supportedAttachments":["mop"],"supportedDockComponents":["water_tank_clean","water_tank_dirty","dustbag"]}
    }))
}
async fn robot_state(State(app): State<App>) -> Result<Json<Value>> {
    let map = app.map().ok();
    Ok(Json(
        json!({"__class":"RobotState","metaData":{"version":1},"attributes":attributes(&app.snapshot()?),"map":map.as_ref().map(|m|m.json.as_ref())}),
    ))
}
async fn robot_map(State(app): State<App>) -> Result<Response> {
    Ok(Json(app.map()?.json.as_ref()).into_response())
}
async fn robot_attributes(State(app): State<App>) -> Result<Json<Vec<Value>>> {
    Ok(Json(attributes(&app.snapshot()?)))
}
async fn state_stream(State(app): State<App>) -> Result<Response> {
    ui::events(app, ui::Channel::State).await
}
async fn map_stream(State(app): State<App>) -> Result<Response> {
    ui::events(app, ui::Channel::Map).await
}
async fn attribute_stream(State(app): State<App>) -> Result<Response> {
    ui::events(app, ui::Channel::Attributes).await
}
async fn capability_properties(Param(cap): Param<String>) -> Result<Json<Value>> {
    check(&cap)?;
    Ok(Json(settings::properties(&cap)))
}
async fn unknown_capability_path(method: Method, uri: Uri) -> impl IntoResponse {
    let path = uri
        .path()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let body = format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>Error</title>\n</head>\n<body>\n<pre>Cannot {method} /api/v2/robot/capabilities{path}</pre>\n</body>\n</html>\n"
    );
    (StatusCode::NOT_FOUND, Html(body))
}

async fn presets(Param(cap): Param<String>) -> Result<Json<Value>> {
    settings::presets(&cap).map(Json)
}
async fn set_preset(
    State(app): State<App>,
    Param(cap): Param<String>,
    Json(body): Json<Value>,
) -> Result<(StatusCode, &'static str)> {
    Ok((run(app, cap, body, true).await?, "OK"))
}
async fn set_capability(
    State(app): State<App>,
    Param(cap): Param<String>,
    broker: Option<axum::Extension<BrokerCommand>>,
    Json(body): Json<Value>,
) -> Result<Response> {
    let actions: &[&str] = match cap.as_str() {
        "MopDockCleanManualTriggerCapability" | "MopDockDryManualTriggerCapability" => {
            &["start", "stop"]
        }
        "AutoEmptyDockManualTriggerCapability" => &["trigger"],
        _ => &[],
    };
    if !actions.is_empty()
        && let Some(action) = body["action"].as_str()
        && !actions.contains(&action)
    {
        let error = json!({
            "message": "Request payload is invalid.",
            "error": [{
                "keyword": "enum", "dataPath": ".action", "schemaPath": "#/properties/action/enum",
                "params": {"allowedValues": actions}, "message": "should be equal to one of the allowed values"
            }]
        });
        return Ok((StatusCode::BAD_REQUEST, Json(error)).into_response());
    }
    let status = run_with_origin(app, cap, body, false, broker.is_some()).await?;
    Ok((status, "OK").into_response())
}

pub fn attributes(s: &Snapshot) -> Vec<Value> {
    let raw = &s.raw;
    let mut attrs = Vec::with_capacity(10);
    let mut status =
        json!({"__class":"StatusStateAttribute","metaData":{},"value":s.status,"flag":"none"});
    if let Some(v) = raw.get(18) {
        attrs.push(json!({"__class":"AttachmentStateAttribute","metaData":{},"type":"mop","attached":v&1!=0}));
    }
    static TABLE: LazyLock<Value> = LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../fixtures/source-derived/status-mapping.json"
        ))
        .unwrap()
    });
    if raw.len() >= 37 {
        let table = &*TABLE;
        let station = raw[35];
        let mut flag = table["work"][raw[3].to_string()]["flag"]
            .as_str()
            .unwrap_or("none");
        if flag == "none"
            && raw.get(37).is_some_and(|v| *v > 0)
            && matches!(s.status.as_str(), "docked" | "idle" | "error" | "paused")
        {
            flag = "resumable"
        }
        status["flag"] = json!(flag);
        if s.status == "error" {
            let code = if raw[3] == 9 {
                format!("{}-{}", raw[16], raw[17])
            } else {
                format!("3-{station}")
            };
            status["error"]=table["errors"].get(&code).cloned().unwrap_or_else(||json!({"__class":"ValetudoRobotError","message":format!("Unknown error {code}"),"vendorErrorCode":code,"severity":{"kind":"unknown","level":"unknown"},"subsystem":"unknown"}));
        }
        for (kind, value) in [
            (
                "water_tank_clean",
                match station {
                    106 => "empty",
                    105 => "missing",
                    _ => "ok",
                },
            ),
            (
                "water_tank_dirty",
                if station == 152 { "full" } else { "ok" },
            ),
            (
                "dustbag",
                match station {
                    129 | 128 | 12 | 11 => "missing",
                    121 | 13 => "full",
                    _ => "ok",
                },
            ),
        ] {
            attrs.push(json!({"__class":"DockComponentStateAttribute","metaData":{},"type":kind,"value":value}));
        }
        attrs.push(json!({"__class":"DockStatusStateAttribute","metaData":{},"value":table["dock"][raw[36].to_string()].as_str().unwrap_or("error")}));
    }
    attrs.push(
        json!({"__class":"BatteryStateAttribute","metaData":{},"level":s.battery,"flag":"none"}),
    );
    for (i, kind, cap) in [
        (8, "fan_speed", "FanSpeedControlCapability"),
        (34, "operation_mode", "OperationModeControlCapability"),
        (10, "water_grade", "WaterUsageControlCapability"),
    ] {
        if let Some(val) = settings::preset_value(cap, raw) {
            attrs.push(json!({"__class":"PresetSelectionStateAttribute","type":kind,"value":val,"metaData":{"rawValue":raw[i]}}));
        }
    }
    attrs.push(status);
    attrs
}

async fn read(State(app): State<App>, Param(cap): Param<String>) -> Result<Json<Value>> {
    check(&cap)?;
    if let Some(value) = settings::read(&app, &cap).await? {
        return Ok(Json(value));
    }
    let snap = app.snapshot()?;
    let value = match cap.as_str() {
        "WifiScanCapability" => app.embedded.wifi(true).await?,
        "WifiConfigurationCapability" => app.embedded.wifi(false).await?,
        "DoNotDisturbCapability" => {
            let result = app.query(0x90).await?;
            let d = result.get(3..8).ok_or(Error::Protocol)?;
            json!({"__class":"ValetudoDNDConfiguration","metaData":{},"enabled":d[0]!=0,"start":{"hour":d[1],"minute":d[2]},"end":{"hour":d[3],"minute":d[4]}})
        }
        "SpeakerVolumeControlCapability" => {
            json!({"volume":snap.raw.get(11).ok_or(Error::Protocol)?})
        }
        "CombinedVirtualRestrictionsCapability" => maps::restrictions(&app.map()?)?,
        "MapSegmentationCapability" => json!(maps::segments(&app.map()?)?),
        "CurrentStatisticsCapability" => {
            let d = &snap.raw;
            let hi = *d.get(22).ok_or(Error::Protocol)?;
            let area = (u32::from(hi & 15) * 256 + u32::from(d[9])) * 10000;
            let time = (u32::from(hi >> 4) * 256 + u32::from(d[14])) * 60;
            let t = events::timestamp();
            json!([{"__class":"ValetudoDataPoint","metaData":{},"type":"time","timestamp":t,"value":time},{"__class":"ValetudoDataPoint","metaData":{},"type":"area","timestamp":t,"value":area}])
        }
        _ => return Err(Error::Unsupported),
    };
    Ok(Json(value))
}

fn number(v: &Value, max: u8) -> Result<u8> {
    v.as_u64()
        .filter(|v| *v <= u64::from(max))
        .map(|v| v as u8)
        .ok_or(Error::Invalid)
}

async fn run(app: App, cap: String, body: Value, preset: bool) -> Result<StatusCode> {
    run_with_origin(app, cap, body, preset, false).await
}

async fn run_with_origin(
    app: App,
    cap: String,
    body: Value,
    preset: bool,
    broker: bool,
) -> Result<StatusCode> {
    check(&cap)?;
    let s = app.snapshot()?;
    let _guard = app.write_lock.try_lock().map_err(|_| Error::Busy)?;
    if let Some(options) = body.get("jobOptions") {
        let command =
            if cap == "BasicControlCapability" && body["action"] == "start" && s.status != "paused"
            {
                (1, vec![4])
            } else {
                maps::clean_command(&app, &cap, &body)?.ok_or(Error::Invalid)?
            };
        jobs::launch(
            &app,
            command,
            jobs::decode(options)?,
            body["saveDefault"] == true,
            body.get("iterations")
                .map(|n| maps::passes(Some(n)))
                .transpose()?,
        )
        .await?;
        return Ok(StatusCode::OK);
    }
    let starting =
        matches!(
            (cap.as_str(), body["action"].as_str()),
            ("ZoneCleaningCapability", Some("clean"))
                | ("MapSegmentationCapability", Some("start_segment_action"))
                | ("MappingPassCapability", Some("start_mapping"))
        ) || (cap == "BasicControlCapability" && body["action"] == "start" && s.status != "paused");
    if app.jobs.pending() && (jobs::supports(&cap) || starting) {
        return Err(Error::Conflict);
    }
    if settings::write(&app, &cap, &body, preset).await? {
        return Ok(StatusCode::OK);
    }
    if preset {
        return Err(Error::Missing);
    }
    if maps::map_write(&app, &cap, &body).await? {
        return Ok(StatusCode::OK);
    }
    let action = body["action"].as_str().unwrap_or_default();
    let (op, bytes) = match cap.as_str() {
        "WifiConfigurationCapability" => {
            app.embedded.provision(&body).await?;
            return Ok(StatusCode::OK);
        }
        "SpeakerTestCapability" if action == "play_test_sound" => {
            app.embedded.sound().await?;
            return Ok(StatusCode::OK);
        }
        "BasicControlCapability" => (
            1,
            vec![match action {
                "start" if s.status == "paused" => 6,
                "start" => 4,
                "home" => 1,
                "stop" => 7,
                "pause" => 5,
                _ => return Err(Error::Invalid),
            }],
        ),
        "LocateCapability" if action == "locate" => {
            app.exchange(3, 0x57, &[]).await?;
            return Ok(StatusCode::OK);
        }
        "MopDockCleanManualTriggerCapability" => (
            0x5a,
            match action {
                "start" => vec![1, 1],
                "stop" => vec![0, 0],
                _ => return Err(Error::Invalid),
            },
        ),
        "MopDockDryManualTriggerCapability" => (
            0x5c,
            vec![match action {
                "start" => 1,
                "stop" => 0,
                _ => return Err(Error::Invalid),
            }],
        ),
        "AutoEmptyDockManualTriggerCapability" if action == "trigger" => (0x5a, vec![2, 1]),
        "SpeakerVolumeControlCapability" if action == "set_volume" => {
            // The pinned setter submits the command even on firmware without a volume ACK.
            let value = number(&body["value"], 100)?;
            if broker {
                app.quiet.send(value)?
            } else {
                app.quiet.manual_now(value)?
            }
            return Ok(StatusCode::OK);
        }
        "DoNotDisturbCapability" => (
            0x92,
            vec![
                u8::from(body["enabled"].as_bool().ok_or(Error::Invalid)?),
                number(&body["start"]["hour"], 23)?,
                number(&body["start"]["minute"], 59)?,
                number(&body["end"]["hour"], 23)?,
                number(&body["end"]["minute"], 59)?,
            ],
        ),
        _ => return Err(Error::Unsupported),
    };
    app.set(op, &bytes).await?;
    if cap == "BasicControlCapability" && action == "stop" {
        jobs::end(&app).await?;
    }
    Ok(StatusCode::OK)
}
