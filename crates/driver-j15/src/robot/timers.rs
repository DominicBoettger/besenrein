//! Modified Rust adaptation of Valetudo protocol or compatibility behavior. See NOTICE.
use crate::robot::{App, Error, Result, maps, number, run, settings};
use axum::{
    Json,
    extract::{Path as Param, State},
    http::StatusCode,
};
use serde_json::{Map, Value, json};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

pub(crate) struct Timers {
    path: PathBuf,
    records: Map<String, Value>,
}
const MAX_BYTES: u64 = 100_000;
impl Timers {
    pub(crate) fn len(&self) -> usize {
        self.records.len()
    }
    pub fn open(dir: &Path, import: &Value) -> io::Result<Self> {
        let path = dir.join("timers.json");
        let records = match File::open(&path) {
            Ok(file) => {
                if file.metadata()?.len() > MAX_BYTES {
                    return Err(io::Error::other("Timer file exceeds size limit"));
                }
                serde_json::from_reader(file.take(MAX_BYTES + 1))?
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                import.as_object().cloned().unwrap_or_default()
            }
            Err(e) => return Err(e),
        };
        if records.len() > 100 {
            return Err(io::Error::other("Too many timers"));
        }
        Ok(Self { path, records })
    }
    fn apply(&mut self, id: &str, timer: Option<Value>) -> Result<()> {
        let mut next = self.records.clone();
        match timer {
            Some(timer) => {
                next.insert(id.into(), timer);
            }
            None => {
                next.remove(id).ok_or(Error::Missing)?;
            }
        }
        if next == self.records {
            return Ok(());
        }
        let bytes = serde_json::to_vec(&next).map_err(|_| Error::Storage)?;
        if next.len() > 100 || bytes.len() as u64 > MAX_BYTES {
            return Err(Error::Limit);
        }
        let persist = || -> io::Result<()> {
            let path = self.path.with_extension("new");
            let mut file = File::create(&path)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            fs::rename(path, &self.path)?;
            File::open(self.path.parent().unwrap())?.sync_all()
        };
        persist().map_err(|_| Error::Storage)?;
        self.records = next;
        Ok(())
    }
}
fn pre_cap(kind: &Value) -> Result<&'static str> {
    Ok(match kind.as_str() {
        Some("fan_speed_control") => "FanSpeedControlCapability",
        Some("water_usage_control") => "WaterUsageControlCapability",
        Some("operation_mode_control") => "OperationModeControlCapability",
        _ => return Err(Error::Invalid),
    })
}
fn record(id: &str, input: &Value) -> Result<Value> {
    let mut days = input["dow"]
        .as_array()
        .filter(|v| !v.is_empty() && v.len() <= 7)
        .ok_or(Error::Invalid)?
        .iter()
        .map(|v| number(v, 6))
        .collect::<Result<Vec<_>>>()?;
    days.sort_unstable();
    days.dedup();
    let action = match input["action"]["type"].as_str() {
        Some("full_cleanup") => json!({"type":"full_cleanup","params":{}}),
        Some("segment_cleanup") => {
            let params = &input["action"]["params"];
            let rooms = params["segment_ids"]
                .as_array()
                .filter(|a| !a.is_empty() && a.len() <= 10)
                .ok_or(Error::Invalid)?;
            for id in rooms {
                maps::segment_id(id)?;
            }
            json!({"type":"segment_cleanup","params":{"segment_ids":rooms,"iterations":maps::passes(params.get("iterations"))?,"custom_order":params["custom_order"].as_bool().unwrap_or(false)}})
        }
        _ => return Err(Error::Invalid),
    };
    let mut pre = Vec::new();
    if let Some(actions) = input.get("pre_actions") {
        for a in actions
            .as_array()
            .filter(|v| v.len() <= 3)
            .ok_or(Error::Invalid)?
        {
            let cap = pre_cap(&a["type"])?;
            let v = &a["params"]["value"];
            let allowed = settings::presets(cap)?;
            if !allowed.as_array().unwrap().contains(v) {
                return Err(Error::Invalid);
            }
            pre.push(json!({"type":a["type"],"params":{"value":v}}));
        }
    }
    let mut timer = json!({"__class":"ValetudoTimer","metaData":{},"id":id,"enabled":input["enabled"].as_bool().unwrap_or(false),"dow":days,"hour":number(&input["hour"],23)?,"minute":number(&input["minute"],59)?,"action":action,"pre_actions":pre});
    if let Some(label) = input["label"].as_str().filter(|v| !v.is_empty()) {
        timer["label"] = json!(label.chars().take(24).collect::<String>());
    }
    Ok(timer)
}
pub async fn list(State(app): State<App>) -> Result<Json<Value>> {
    Ok(Json(json!(
        app.timers.lock().map_err(|_| Error::Storage)?.records
    )))
}
pub async fn get(State(app): State<App>, Param(id): Param<String>) -> Result<Json<Value>> {
    Ok(Json(
        app.timers
            .lock()
            .map_err(|_| Error::Storage)?
            .records
            .get(&id)
            .cloned()
            .ok_or(Error::Missing)?,
    ))
}
pub async fn create(State(app): State<App>, Json(input): Json<Value>) -> Result<StatusCode> {
    let id = Uuid::new_v4().to_string();
    app.timers
        .lock()
        .map_err(|_| Error::Storage)?
        .apply(&id, Some(record(&id, &input)?))?;
    Ok(StatusCode::OK)
}
pub async fn update(
    State(app): State<App>,
    Param(id): Param<String>,
    Json(input): Json<Value>,
) -> Result<StatusCode> {
    let mut store = app.timers.lock().map_err(|_| Error::Storage)?;
    if !store.records.contains_key(&id) {
        return Err(Error::Missing);
    }
    store.apply(&id, Some(record(&id, &input)?))?;
    Ok(StatusCode::OK)
}
pub async fn delete(State(app): State<App>, Param(id): Param<String>) -> Result<StatusCode> {
    app.timers
        .lock()
        .map_err(|_| Error::Storage)?
        .apply(&id, None)?;
    Ok(StatusCode::OK)
}
pub async fn properties() -> Json<Value> {
    Json(
        json!({"supportedActions":["full_cleanup","segment_cleanup"],"supportedPreActions":["fan_speed_control","water_usage_control","operation_mode_control"]}),
    )
}
async fn execute(app: &App, timer: &Value) -> Result<()> {
    let timer = record(timer["id"].as_str().ok_or(Error::Invalid)?, timer)?;
    let pre = timer["pre_actions"].as_array().unwrap();
    for a in pre {
        run(
            app.clone(),
            pre_cap(&a["type"])?.into(),
            json!({"name":a["params"]["value"]}),
            true,
        )
        .await?;
    }
    if !pre.is_empty() {
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    match timer["action"]["type"].as_str() {
        Some("full_cleanup") => {
            run(
                app.clone(),
                "BasicControlCapability".into(),
                json!({"action":"start"}),
                false,
            )
            .await?;
        }
        _ => {
            let p = &timer["action"]["params"];
            run(app.clone(),"MapSegmentationCapability".into(),json!({"action":"start_segment_action","segment_ids":p["segment_ids"],"iterations":p["iterations"],"customOrder":p["custom_order"]}),false).await?;
        }
    }
    Ok(())
}
pub async fn action(
    State(app): State<App>,
    Param(id): Param<String>,
    Json(input): Json<Value>,
) -> Result<StatusCode> {
    if input["action"] != "execute_now" {
        return Err(Error::Invalid);
    }
    let timer = app
        .timers
        .lock()
        .map_err(|_| Error::Storage)?
        .records
        .get(&id)
        .cloned()
        .ok_or(Error::Missing)?;
    execute(&app, &timer).await?;
    Ok(StatusCode::OK)
}

fn matches_utc_minute(timer: &Value, minute: u64) -> bool {
    let day = (minute / 1440 + 4) % 7;
    timer["enabled"] == true
        && timer["hour"] == minute % 1440 / 60
        && timer["minute"] == minute % 60
        && timer["dow"]
            .as_array()
            .is_some_and(|v| v.contains(&json!(day)))
}

pub fn schedule(app: App, mut shutdown: tokio::sync::watch::Receiver<bool>) {
    // Router state owns the sender. Avoid retaining it in the scheduler task.

    tokio::spawn(async move {
        let mut previous = None;
        loop {
            tokio::select! {
                _=tokio::time::sleep(Duration::from_secs(60))=>{},
                _=shutdown.changed()=>return
            }
            let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH) else {
                continue;
            };
            let current = now.as_secs() / 60;
            let start = previous
                .filter(|v: &u64| current >= *v && current - *v <= 60)
                .map_or(current, |v| v + 1);
            previous = Some(current);
            for min in start..=current {
                let due = if let Ok(store) = app.timers.lock() {
                    store
                        .records
                        .values()
                        .filter(|t| matches_utc_minute(t, min))
                        .cloned()
                        .collect::<Vec<_>>()
                } else {
                    return;
                };
                for timer in due {
                    let _ = execute(&app, &timer).await;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scheduler_uses_utc_day_at_midnight_and_week_rollover() {
        let t = json!({"dow":[4],"hour":0,"minute":0,"enabled":true});
        for (minute, expected) in [
            (0, true),
            (1, false),
            (60, false),
            (1440, false),
            (7 * 1440, true),
        ] {
            assert_eq!(matches_utc_minute(&t, minute), expected);
        }
        let mut disabled = t;
        disabled["enabled"] = json!(false);
        assert!(!matches_utc_minute(&disabled, 0));
    }
    #[test]
    fn existing_timers_survive_restart_and_limits_are_enforced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("timers.json");
        let sample = json!({"hour":8,"minute":0,"dow":[0],"enabled":true,"action":{"type":"full_cleanup","params":{}}});
        let mut store = Timers::open(dir.path(), &json!({"legacy":sample})).unwrap();
        assert!(store.records.contains_key("legacy"));
        let normalized = record("new", &sample).unwrap();
        store.apply("new", Some(normalized.clone())).unwrap();
        let bytes = fs::read(&path).unwrap();
        store.apply("new", Some(normalized.clone())).unwrap();
        assert_eq!(bytes, fs::read(&path).unwrap());
        let loaded = Timers::open(dir.path(), &Value::Null).unwrap();
        assert_eq!(loaded.records["new"], normalized);
        assert_eq!(store.apply("missing", None), Err(Error::Missing));
        assert_eq!(
            store.apply("giant", Some(json!("x".repeat(100001)))),
            Err(Error::Limit)
        );
        for i in 0..99 {
            store.records.insert(i.to_string(), json!({}));
        }
        assert_eq!(store.apply("extra", Some(json!({}))), Err(Error::Limit));
        fs::write(&path, serde_json::to_vec(&store.records).unwrap()).unwrap();
        assert!(Timers::open(dir.path(), &Value::Null).is_err());
        fs::write(path, vec![0; 100001]).unwrap();
        assert!(Timers::open(dir.path(), &Value::Null).is_err());
    }
}
