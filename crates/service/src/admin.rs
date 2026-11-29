//! Original UI settings and bounded service diagnostics.
use crate::{config::Settings, discovery::OPTIONAL};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    response::sse::{Event, KeepAlive, Sse},
    routing::get,
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    convert::Infallible,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};
use tokio::sync::{broadcast, watch};

const LEVELS: [&str; 5] = ["trace", "debug", "info", "warn", "error"];
const PRIVATE: [&str; 4] = [
    "/connection/authentication/credentials/username",
    "/connection/authentication/credentials/password",
    "/connection/authentication/clientCertificate/certificate",
    "/connection/authentication/clientCertificate/key",
];
const REDACTED: &str = "<redacted>";
const DESTINATION: [&str; 4] = [
    "/connection/host",
    "/connection/port",
    "/connection/tls/enabled",
    "/connection/tls/ca",
];

const LIMIT: usize = 256 * 1024;

struct Journal {
    level: usize,
    lines: VecDeque<String>,
    events: broadcast::Sender<String>,
}

static LOG: LazyLock<Mutex<Journal>> = LazyLock::new(|| {
    Mutex::new(Journal {
        level: 2,
        lines: VecDeque::new(),
        events: broadcast::channel(16).0,
    })
});

pub fn sample_log_readers() {
    besenrein_firmware::metrics::occupancy(
        besenrein_firmware::metrics::Cache::LogReaders,
        LOG.lock().unwrap().events.receiver_count(),
    );
}

pub fn initialize_log(level: &Value) {
    LOG.lock().unwrap().level = LEVELS.iter().position(|s| level == *s).unwrap_or(2);
}

pub fn log(level: &'static str, message: &'static str) {
    let mut j = LOG.lock().unwrap();
    if LEVELS.iter().position(|s| *s == level).unwrap_or(2) < j.level {
        return;
    }
    let line = format!(
        "[{:.3}] [{}] {message}",
        jiff::Timestamp::now(),
        level.to_ascii_uppercase()
    );
    if j.lines.len() == 128 {
        j.lines.pop_front();
    }
    let _ = j.events.send(line.clone());
    j.lines.push_back(line);
    besenrein_firmware::metrics::occupancy(
        besenrein_firmware::metrics::Cache::LogLines,
        j.lines.len(),
    );
}

async fn log_stream()
-> Result<Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>>, StatusCode> {
    let journal = LOG.lock().unwrap();
    if journal.events.receiver_count() >= 5 {
        return Err(StatusCode::TOO_MANY_REQUESTS);
    }
    let rx = journal.events.subscribe();
    Ok(
        Sse::new(futures_util::stream::unfold(rx, |mut rx| async move {
            loop {
                match rx.recv().await {
                    Ok(line) => {
                        return Some((Ok(Event::default().event("LogMessage").data(line)), rx));
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => return None,
                }
            }
        }))
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(5))),
    )
}

#[derive(Default)]
struct Counters {
    online: bool,
    connects: u64,
    disconnects: u64,
    retries: u64,
    errors: u64,
    received: u64,
    received_bytes: u64,
    sent: u64,
    sent_bytes: u64,
}
static STATS: LazyLock<Mutex<Counters>> = LazyLock::new(Default::default);

pub fn connected() {
    let mut c = STATS.lock().unwrap();
    c.online = true;
    c.connects += 1;
    log("info", "Connected to MQTT broker");
}
pub fn retry() {
    STATS.lock().unwrap().retries += 1;
}
pub fn disconnected(was_connected: bool, failed: bool) {
    let mut c = STATS.lock().unwrap();
    c.online = false;
    c.disconnects += u64::from(was_connected);
    c.errors += u64::from(failed);
    if failed {
        log("warn", "MQTT connection interrupted");
    }
}
pub fn sent(bytes: usize) {
    let mut c = STATS.lock().unwrap();
    c.sent += 1;
    c.sent_bytes += bytes as u64;
}
pub fn received(bytes: usize) {
    let mut c = STATS.lock().unwrap();
    c.received += 1;
    c.received_bytes += bytes as u64;
}
async fn mqtt_status(State(admin): State<Shared>) -> Json<Value> {
    let c = STATS.lock().unwrap();
    let mut report = json!({"state":if c.online {"ready"} else {"disconnected"},"stats":{"connection":{"connects":c.connects,"disconnects":c.disconnects,"reconnects":c.retries,"errors":c.errors},"messages":{"count":{"sent":c.sent,"received":c.received},"bytes":{"sent":c.sent_bytes,"received":c.received_bytes}}}});
    if admin.identity_unavailable {
        report["error"] = json!(crate::identity::UNAVAILABLE);
    }
    Json(report)
}

struct Admin {
    identity_unavailable: bool,
    hostname: String,
    demo: bool,
    root: PathBuf,
    document: Mutex<Value>,
    port: u16,
    reload: watch::Sender<()>,
}
type Shared = Arc<Admin>;

pub(crate) fn persist(path: &Path, value: &Value) -> io::Result<()> {
    let data = serde_json::to_vec(value)?;
    if data.len() > LIMIT {
        return Err(crate::invalid("Configuration exceeds size limit"));
    }
    let parent = path
        .parent()
        .ok_or(crate::invalid("Missing settings directory"))?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(&data)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    fs::File::open(parent)?.sync_all()
}

impl Admin {
    fn change(
        &self,
        reload: bool,
        apply: impl FnOnce(&mut Value) -> Result<(), StatusCode>,
    ) -> StatusCode {
        let mut stored = self.document.lock().unwrap();
        let mut next = stored.clone();
        if let Err(e) = apply(&mut next) {
            return e;
        }
        if *stored == next {
            return StatusCode::OK;
        }
        if serde_json::to_vec(&next).map_or(true, |s| s.len() > LIMIT)
            || Settings::parse(next.clone())
                .and_then(|cfg| cfg.check_demo_broker(self.demo))
                .is_err()
            || crate::access(&next).is_err()
        {
            return StatusCode::BAD_REQUEST;
        }
        if persist(&self.root.join("config.json"), &next).is_err() {
            return StatusCode::INTERNAL_SERVER_ERROR;
        }
        *stored = next;
        if reload {
            self.reload.send_replace(());
        }
        StatusCode::OK
    }
}

fn mqtt_template() -> Value {
    json!({"enabled":false,"connection":{"host":"","port":1883,"tls":{"enabled":false,"ca":"","ignoreCertificateErrors":false},
    "authentication":{"credentials":{"enabled":false,"username":"","password":""},"clientCertificate":{"enabled":false,"certificate":"","key":""}}},
    "identity":{"identifier":""},"customizations":{"topicPrefix":"","provideMapData":true},"interfaces":{"homeassistant":{"enabled":true}},"optionalExposedCapabilities":OPTIONAL})
}

// Project onto the public schema. Unknown vendor fields in a migrated file may be private.
fn project(template: &Value, source: &Value) -> Value {
    if let Some(fields) = template.as_object() {
        return Value::Object(
            fields
                .iter()
                .map(|(key, default)| (key.clone(), project(default, &source[key])))
                .collect(),
        );
    }
    if source.is_null() || std::mem::discriminant(template) != std::mem::discriminant(source) {
        template.clone()
    } else {
        source.clone()
    }
}

async fn mqtt_config(State(a): State<Shared>) -> Json<Value> {
    let mut v = project(&mqtt_template(), &a.document.lock().unwrap()["mqtt"]);
    for p in PRIVATE {
        if let Some(secret) = v.pointer_mut(p)
            && secret.as_str().is_some_and(|s| !s.is_empty())
        {
            *secret = json!(REDACTED);
        }
    }
    Json(v)
}

fn matches_schema(value: &Value, schema: &Value) -> bool {
    if let Some(fields) = value.as_object() {
        return schema.is_object()
            && fields
                .iter()
                .all(|(k, v)| schema.get(k).is_some_and(|s| matches_schema(v, s)));
    }
    std::mem::discriminant(value) == std::mem::discriminant(schema)
}

async fn set_mqtt(State(a): State<Shared>, Json(input): Json<Value>) -> StatusCode {
    let template = mqtt_template();
    if !matches_schema(&input, &template)
        || !input["enabled"].is_boolean()
        || !input["connection"]["host"].is_string()
        || !input["connection"]["port"]
            .as_u64()
            .is_some_and(|n| (1..=65535).contains(&n))
        || !input["identity"].is_object()
        || !input["customizations"].is_object()
        || input.pointer("/connection/tls/ignoreCertificateErrors") == Some(&json!(true))
    {
        return StatusCode::BAD_REQUEST;
    }
    a.change(true, |doc| {
        let old = &doc["mqtt"];
        let mut v = project(&template, &input);
        let optional = v["optionalExposedCapabilities"].as_array_mut().unwrap();
        if optional
            .iter()
            .any(|v| !v.as_str().is_some_and(|s| OPTIONAL.contains(&s)))
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        let mut seen = std::collections::BTreeSet::new();
        optional.retain(|v| seen.insert(v.as_str().unwrap().to_owned()));
        // A stored secret may only be reused for the broker it was saved for. Otherwise a
        // client on the network could point the service at its own broker and keep the
        // placeholders to have the stored credentials sent there.
        let stored_destination = project(&template, old);
        let destination_unchanged = DESTINATION
            .iter()
            .all(|p| v.pointer(p) == stored_destination.pointer(p));
        for p in PRIVATE {
            let field = v.pointer_mut(p).unwrap();
            if field == REDACTED {
                if !destination_unchanged {
                    return Err(StatusCode::BAD_REQUEST);
                }
                *field = old
                    .pointer(p)
                    .filter(|v| v.is_string())
                    .cloned()
                    .unwrap_or(json!(""));
            }
        }
        // The October UI omits these February settings when saving a broker edit.
        if let Some(interfaces) = old.get("interfaces") {
            v["interfaces"] = interfaces.clone();
        }
        if let Some(enabled) = input.pointer("/interfaces/homeassistant/enabled") {
            v["interfaces"]["homeassistant"]["enabled"] = enabled.clone();
        }
        if input.pointer("/customizations/provideMapData").is_none()
            && let Some(map_data) = old.pointer("/customizations/provideMapData")
        {
            v["customizations"]["provideMapData"] = map_data.clone();
        }
        doc["mqtt"] = v;
        Ok(())
    })
}

async fn auth(State(a): State<Shared>) -> Json<Value> {
    let doc = a.document.lock().unwrap();
    let cfg = &doc["webserver"]["basicAuth"];
    Json(
        json!({"enabled":cfg["enabled"].as_bool().unwrap_or(false),"username":cfg["username"].as_str().unwrap_or("valetudo"),"password":""}),
    )
}

async fn set_auth(State(a): State<Shared>, Json(v): Json<Value>) -> StatusCode {
    let (Some(enabled), Some(user), Some(password)) = (
        v["enabled"].as_bool(),
        v["username"].as_str(),
        v["password"].as_str(),
    ) else {
        return StatusCode::BAD_REQUEST;
    };
    if enabled && (user.is_empty() || user.contains(':') || user.chars().any(char::is_control)) {
        return StatusCode::BAD_REQUEST;
    }
    a.change(true, |doc| {
        let old = &doc["webserver"]["basicAuth"];
        let pass = if password.is_empty() && enabled && old["enabled"] == true {
            old["password"].as_str().unwrap_or("")
        } else {
            password
        };
        if enabled && pass.is_empty() {
            return Err(StatusCode::BAD_REQUEST);
        }
        doc["webserver"]["basicAuth"] = json!({"enabled":enabled,"username":user,"password":pass});
        Ok(())
    })
}

async fn advertisement(State(a): State<Shared>) -> Json<Value> {
    Json(json!({"enabled":crate::advertise::enabled(&a.document.lock().unwrap())}))
}
async fn set_advertisement(State(a): State<Shared>, Json(v): Json<Value>) -> StatusCode {
    let Some(enabled) = v["enabled"].as_bool() else {
        return StatusCode::BAD_REQUEST;
    };
    a.change(true, |doc| {
        doc["networkAdvertisement"]["enabled"] = json!(enabled);
        Ok(())
    })
}

async fn log_level() -> Json<Value> {
    Json(json!({"current": LEVELS[LOG.lock().unwrap().level],"presets":LEVELS}))
}
async fn set_log_level(State(a): State<Shared>, Json(v): Json<Value>) -> StatusCode {
    let Some(level) = LEVELS.iter().position(|s| v["level"] == *s) else {
        return StatusCode::BAD_REQUEST;
    };
    let result = a.change(false, |doc| {
        doc["logLevel"] = json!(LEVELS[level]);
        Ok(())
    });
    if result.is_success() {
        LOG.lock().unwrap().level = level;
        log("info", "Service log level changed");
    }
    result
}

fn load_json(path: &Path) -> Result<Value, StatusCode> {
    match crate::read_limited(path, 16_384) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Value::Null),
        Err(_) => Err(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

fn channel(a: &Admin, feed: &Value) -> Result<&'static str, StatusCode> {
    let manifest = if feed.is_null() {
        load_json(&a.root.join("current/manifest.json"))?
    } else {
        Value::Null
    };
    match feed
        .get("channel")
        .or(manifest.get("channel"))
        .and_then(Value::as_str)
    {
        Some("beta") => Ok("beta"),
        Some("stable") | None => Ok("stable"),
        _ => Err(StatusCode::INTERNAL_SERVER_ERROR),
    }
}
async fn updater(State(a): State<Shared>) -> Result<Json<Value>, StatusCode> {
    let feed = load_json(&a.root.join("feed.json"))?;
    Ok(Json(
        json!({"updateProvider":if channel(&a,&feed)?=="beta"{"github_nightly"}else{"github"}}),
    ))
}
async fn set_updater(
    State(a): State<Shared>,
    Json(v): Json<Value>,
) -> Result<StatusCode, StatusCode> {
    let target = match v["updateProvider"].as_str() {
        Some("github") => "stable",
        Some("github_nightly") => "beta",
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    let _guard = a.document.lock().unwrap();
    let file = a.root.join("feed.json");
    let mut feed = load_json(&file)?;
    let old = channel(&a, &feed)?;
    if old != target {
        let source = feed["sources"][target]
            .as_str()
            .filter(|s| s.starts_with("https://"))
            .ok_or(StatusCode::CONFLICT)?
            .to_owned();
        let previous = feed["source"].clone();
        feed["sources"][old] = previous;
        feed["source"] = json!(source);
        feed["channel"] = json!(target);
        persist(&file, &feed).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    Ok(StatusCode::OK)
}

async fn mqtt_properties() -> Json<Value> {
    Json(json!({
        "defaults":{"identity":{"identifier":crate::identity::default_id()},"customizations":{"topicPrefix":"valetudo"}},
        "optionalExposableCapabilities":OPTIONAL
    }))
}

async fn advertisement_properties(State(a): State<Shared>) -> Json<Value> {
    Json(json!({"port":a.port, "zeroconfHostname":a.hostname}))
}

async fn log_content() -> String {
    let journal = LOG.lock().unwrap();
    let mut text = String::new();
    for line in &journal.lines {
        text.push_str(line);
        text.push('\n');
    }
    if text.is_empty() {
        text.push('\n');
    }
    text
}

pub fn routes(
    root: &Path,
    cfg: &Settings,
    port: u16,
    reload: watch::Sender<()>,
    demo: bool,
) -> Router {
    let hostname = format!("valetudo-{}.local", cfg.id.to_ascii_lowercase());
    Router::new()
        .route("/mqtt/status", get(mqtt_status))
        .route("/mqtt/properties", get(mqtt_properties))
        .route(
            "/valetudo/config/interfaces/mqtt",
            get(mqtt_config).put(set_mqtt),
        )
        .route(
            "/valetudo/config/interfaces/http/auth/basic",
            get(auth).put(set_auth),
        )
        .route(
            "/networkadvertisement/config",
            get(advertisement).put(set_advertisement),
        )
        .route(
            "/networkadvertisement/properties",
            get(advertisement_properties),
        )
        .route("/valetudo/log/level", get(log_level).put(set_log_level))
        .route("/valetudo/log/content", get(log_content))
        .route("/valetudo/log/content/sse", get(log_stream))
        .route("/updater/config", get(updater).put(set_updater))
        .layer(DefaultBodyLimit::max(LIMIT))
        .with_state(Arc::new(Admin {
            identity_unavailable: cfg.id.is_empty(),
            hostname,
            demo,
            root: root.to_owned(),
            document: Mutex::new(cfg.document.clone()),
            port,
            reload,
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use tower::ServiceExt;

    const MQTT: &str = "/valetudo/config/interfaces/mqtt";
    const AUTH: &str = "/valetudo/config/interfaces/http/auth/basic";
    const ADV: &str = "/networkadvertisement/config";
    const UPDATE: &str = "/updater/config";
    const LEVEL: &str = "/valetudo/log/level";
    async fn call(app: &Router, path: &str, input: Option<&Value>) -> (StatusCode, String) {
        let req = if let Some(v) = input {
            Request::put(path)
                .header("content-type", "application/json")
                .body(Body::from(v.to_string()))
        } else {
            Request::get(path).body(Body::empty())
        }
        .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        (
            status,
            String::from_utf8(to_bytes(res.into_body(), LIMIT).await.unwrap().to_vec()).unwrap(),
        )
    }
    async fn get_json(app: &Router, path: &str) -> Value {
        let (status, body) = call(app, path, None).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        serde_json::from_str(&body).unwrap()
    }
    #[tokio::test]
    async fn redacts_secrets_across_round_trips_and_applies_only_persisted_valid_changes() {
        let directory = tempfile::tempdir().unwrap();
        let mut mqtt = mqtt_template();
        for p in PRIVATE {
            *mqtt.pointer_mut(p).unwrap() = json!("private test material");
        }
        mqtt["unsupportedPrivateField"] = json!("private test material");
        mqtt["interfaces"] = json!({"homeassistant":{"enabled":true,"cleanAutoconfOnShutdown":false},"homie":{"enabled":false,"cleanAttributesOnShutdown":false}});
        mqtt["customizations"]["provideMapData"] = json!(false);
        let initial = json!({"mqtt":mqtt,"robot":{"vendor":"keep"},"webserver":{"basicAuth":{"username":"owner","password":"local secret","enabled":true}}});
        let cfg = Settings::parse(initial.clone()).unwrap();
        let (tx, mut changes) = watch::channel(());
        let app = routes(directory.path(), &cfg, 38100, tx, true);
        let mut exposed = get_json(&app, MQTT).await;
        assert!(!exposed.to_string().contains("private"));
        for p in PRIVATE {
            assert_eq!(exposed.pointer(p).unwrap(), REDACTED);
        }
        assert_eq!(
            get_json(&app, AUTH).await,
            json!({"username":"owner","password":"","enabled":true})
        );
        let props = get_json(&app, "/mqtt/properties").await;
        assert_eq!(props["optionalExposableCapabilities"], json!(OPTIONAL));
        assert_eq!(
            props["defaults"]["identity"]["identifier"],
            crate::identity::default_id()
        );
        assert_eq!(
            get_json(&app, "/networkadvertisement/properties").await["port"],
            38100
        );
        let mut invalid = exposed.clone();
        invalid["ignored"] = json!("unexpected field");
        assert_eq!(call(&app, MQTT, Some(&invalid)).await.0, 400);
        invalid = exposed.clone();
        invalid["connection"]["tls"]["ignoreCertificateErrors"] = json!(true);
        assert_eq!(call(&app, MQTT, Some(&invalid)).await.0, 400);
        invalid = exposed.clone();
        invalid["optionalExposedCapabilities"] = json!(["unknown"]);
        assert_eq!(call(&app, MQTT, Some(&invalid)).await.0, 400);
        invalid = exposed.clone();
        invalid["identity"]["identifier"] = json!("invalid/#");
        assert_eq!(call(&app, MQTT, Some(&invalid)).await.0, 400);
        invalid = exposed.clone();
        invalid["enabled"] = json!(true);
        invalid["connection"]["host"] = json!("192.0.2.1");
        assert_eq!(call(&app, MQTT, Some(&invalid)).await.0, 400);
        assert!(!changes.has_changed().unwrap());
        exposed["identity"]["identifier"] = json!("Updated");
        exposed["optionalExposedCapabilities"] = json!([OPTIONAL[0], OPTIONAL[0]]);
        assert_eq!(exposed["customizations"]["provideMapData"], false);
        // Older clients omit both February settings when updating broker credentials.
        exposed.as_object_mut().unwrap().remove("interfaces");
        exposed["customizations"]
            .as_object_mut()
            .unwrap()
            .remove("provideMapData");
        let auth = json!({"username":"newOwner","password":"","enabled":true});
        let toggle = json!({"enabled":true});
        let (a, b, c) = tokio::join!(
            call(&app, MQTT, Some(&exposed)),
            call(&app, AUTH, Some(&auth)),
            call(&app, ADV, Some(&toggle))
        );
        assert_eq!([a.0, b.0, c.0], [StatusCode::OK; 3]);
        changes.changed().await.unwrap();
        let path = directory.path().join("config.json");
        let saved = load_json(&path).unwrap();
        assert_eq!(saved["robot"], initial["robot"]);
        assert_eq!(saved["mqtt"]["interfaces"], initial["mqtt"]["interfaces"]);
        assert_eq!(saved["mqtt"]["customizations"]["provideMapData"], false);
        assert_eq!(saved["mqtt"]["identity"]["identifier"], "Updated");
        assert_eq!(
            saved["mqtt"]["optionalExposedCapabilities"],
            json!([OPTIONAL[0]])
        );
        assert_eq!(saved["webserver"]["basicAuth"]["password"], "local secret");
        assert_eq!(saved["webserver"]["basicAuth"]["username"], "newOwner");
        for p in PRIVATE {
            assert_eq!(saved["mqtt"].pointer(p).unwrap(), "private test material");
        }
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(get_json(&app, ADV).await, toggle);
        assert_eq!(call(&app, ADV, Some(&toggle)).await.0, 200);
        assert!(!changes.has_changed().unwrap());
        assert_eq!(
            call(
                &app,
                AUTH,
                Some(&json!({"enabled":true,"username":":","password":"pass"}))
            )
            .await
            .0,
            400
        );
        let mut changed = get_json(&app, MQTT).await;
        changed["customizations"]["provideMapData"] = json!(true);
        changed["interfaces"]["homeassistant"]["enabled"] = json!(false);
        assert_eq!(call(&app, MQTT, Some(&changed)).await.0, 200);
        let updated = load_json(&path).unwrap();
        assert_eq!(updated["mqtt"]["customizations"]["provideMapData"], true);
        assert_eq!(
            updated["mqtt"]["interfaces"]["homeassistant"]["enabled"],
            false
        );
        assert_eq!(
            updated["mqtt"]["interfaces"]["homie"],
            initial["mqtt"]["interfaces"]["homie"]
        );
        assert_eq!(call(&app, AUTH, Some(&json!({}))).await.0, 400);
        assert_eq!(call(&app, ADV, Some(&json!({"enabled":1}))).await.0, 400);
        assert_eq!(
            call(
                &app,
                AUTH,
                Some(&json!({"enabled":false,"username":"user","password":""}))
            )
            .await
            .0,
            200
        );
        assert_eq!(
            call(
                &app,
                AUTH,
                Some(&json!({"enabled":true,"username":"user","password":""}))
            )
            .await
            .0,
            400
        );
        let demo = Settings::load(true, &path).unwrap();
        assert_eq!(demo.id, "Updated");
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert_eq!(
            call(&app, ADV, Some(&json!({"enabled":false}))).await.0,
            500
        );
        assert_eq!(get_json(&app, ADV).await, toggle);
    }

    #[tokio::test]
    async fn stored_secrets_are_not_reused_for_another_broker() {
        let directory = tempfile::tempdir().unwrap();
        let mut mqtt = mqtt_template();
        mqtt["connection"]["host"] = json!("broker.example");
        for p in PRIVATE {
            *mqtt.pointer_mut(p).unwrap() = json!("private test material");
        }
        let cfg = Settings::parse(json!({"mqtt":mqtt})).unwrap();
        let (tx, changes) = watch::channel(());
        let app = routes(directory.path(), &cfg, 38100, tx, true);
        let exposed = get_json(&app, MQTT).await;
        for (path, value) in [
            ("/connection/host", json!("other.example")),
            ("/connection/port", json!(1884)),
            ("/connection/tls/enabled", json!(true)),
            ("/connection/tls/ca", json!("other authority")),
        ] {
            let mut moved = exposed.clone();
            *moved.pointer_mut(path).unwrap() = value;
            assert_eq!(call(&app, MQTT, Some(&moved)).await.0, 400, "{path}");
        }
        let file = directory.path().join("config.json");
        assert!(!file.exists() && !changes.has_changed().unwrap());
        // Entering the secrets again is accepted for the new broker.
        let mut moved = exposed.clone();
        moved["connection"]["host"] = json!("other.example");
        for p in PRIVATE {
            *moved.pointer_mut(p).unwrap() = json!("new test material");
        }
        assert_eq!(call(&app, MQTT, Some(&moved)).await.0, 200);
        let saved = load_json(&file).unwrap();
        assert_eq!(saved["mqtt"]["connection"]["host"], "other.example");
        for p in PRIVATE {
            assert_eq!(saved["mqtt"].pointer(p).unwrap(), "new test material");
        }
    }

    #[tokio::test]
    async fn invalid_broker_edits_do_not_commit_partial_settings() {
        let temp = tempfile::tempdir().unwrap();
        let (updates, receiver) = watch::channel(());
        let app = routes(
            temp.path(),
            &Settings::parse(json!({})).unwrap(),
            80,
            updates,
            true,
        );
        let current = get_json(&app, MQTT).await;
        for pointer in [
            "/enabled",
            "/connection/port",
            "/connection/host",
            "/identity",
            "/customizations",
        ] {
            let mut partial = current.clone();
            let (parent, field) = pointer.rsplit_once('/').unwrap();
            partial
                .pointer_mut(parent)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove(field);
            assert_eq!(call(&app, MQTT, Some(&partial)).await.0, 400, "{pointer}");
        }
        for port in [0, 65536] {
            let mut invalid = current.clone();
            invalid["connection"]["port"] = json!(port);
            assert_eq!(call(&app, MQTT, Some(&invalid)).await.0, 400);
        }
        for username in ["", "line\nbreak"] {
            let invalid = json!({"enabled":true,"username":username,"password":"test"});
            assert_eq!(call(&app, AUTH, Some(&invalid)).await.0, 400);
        }
        let mut invalid = current.clone();
        invalid["interfaces"]["homeassistant"]["enabled"] = json!("yes");
        assert_eq!(call(&app, MQTT, Some(&invalid)).await.0, 400);
        assert!(!receiver.has_changed().unwrap());
        assert_eq!(get_json(&app, MQTT).await, current);
        assert!(!temp.path().join("config.json").exists());
    }

    #[tokio::test]
    async fn updater_uses_provisioned_feeds_and_log_content_is_bounded_and_filtered() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, _) = watch::channel(());
        let app = routes(
            dir.path(),
            &Settings::parse(json!({})).unwrap(),
            80,
            tx,
            true,
        );
        let stable = json!({"updateProvider":"github"});
        let beta = json!({"updateProvider":"github_nightly"});
        assert_eq!(get_json(&app, UPDATE).await, stable);
        assert_eq!(call(&app, UPDATE, Some(&beta)).await.0, 409);
        assert_eq!(call(&app, UPDATE, Some(&stable)).await.0, 200);
        assert_eq!(
            call(&app, UPDATE, Some(&json!({"updateProvider":"other"})))
                .await
                .0,
            400
        );
        let path = dir.path().join("feed.json");
        fs::create_dir(dir.path().join("current")).unwrap();
        persist(
            &dir.path().join("current/manifest.json"),
            &json!({"channel":"beta"}),
        )
        .unwrap();
        assert_eq!(get_json(&app, UPDATE).await, beta);
        let feed = json!({"channel":"stable","source":"https://example.invalid/main","sources":{"beta":"https://example.invalid/candidate"}});
        persist(&path, &feed).unwrap();
        assert_eq!(call(&app, UPDATE, Some(&beta)).await.0, 200);
        assert_eq!(load_json(&path).unwrap()["source"], feed["sources"]["beta"]);
        assert_eq!(get_json(&app, UPDATE).await, beta);
        assert_eq!(call(&app, UPDATE, Some(&stable)).await.0, 200);
        assert_eq!(load_json(&path).unwrap()["source"], feed["source"]);
        persist(&path, &json!({"channel":"invalid"})).unwrap();
        assert_eq!(call(&app, UPDATE, None).await.0, 500);
        fs::write(&path, "{").unwrap();
        assert_eq!(call(&app, UPDATE, None).await.0, 500);
        assert_eq!(get_json(&app, LEVEL).await["presets"], json!(LEVELS));
        assert_eq!(
            call(&app, LEVEL, Some(&json!({"level":"unexpected"})))
                .await
                .0,
            400
        );
        assert_eq!(
            call(&app, LEVEL, Some(&json!({"level":"warn"}))).await.0,
            200
        );
        log("info", "Filtered diagnostic");
        for _ in 0..129 {
            log("error", "Test diagnostic");
        }
        let (status, lines) = call(&app, "/valetudo/log/content", None).await;
        assert_eq!(status, 200);
        assert_eq!(lines.lines().count(), 128);
        let last = lines
            .lines()
            .rfind(|line| line.contains("Test diagnostic"))
            .unwrap();
        assert!(last.starts_with('[') && last.contains("Z] [ERROR] Test diagnostic"));
        assert_eq!(last.find("Z]"), Some(24));
        assert!(!lines.contains("Filtered diagnostic"));
        let response = app
            .clone()
            .oneshot(
                Request::get("/valetudo/log/content/sse")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        log("error", "Live diagnostic");
        use futures_util::StreamExt;
        let frame = response
            .into_body()
            .into_data_stream()
            .next()
            .await
            .unwrap()
            .unwrap();
        let text = std::str::from_utf8(&frame).unwrap();
        assert!(
            text.contains("event: LogMessage") && text.contains("Live diagnostic"),
            "{text}"
        );
        connected();
        sent(10);
        received(15);
        retry();
        disconnected(true, true);
        let status = get_json(&app, "/mqtt/status").await;
        assert!(
            status["stats"]["messages"]["bytes"]["sent"]
                .as_u64()
                .unwrap()
                >= 10
        );
        assert!(
            status["stats"]["messages"]["bytes"]["received"]
                .as_u64()
                .unwrap()
                >= 15
        );
        assert!(
            status["stats"]["connection"]["disconnects"]
                .as_u64()
                .unwrap()
                >= 1
        );
    }
}
