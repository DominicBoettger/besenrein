use crate::config::Settings;
use axum::{Json, Router, routing::get};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const VERSION: &str = besenrein_api::SERVICE_VERSION;

pub fn latest(path: &Path) -> Option<String> {
    let status: Value = serde_json::from_slice(&crate::read_limited(path, 4096).ok()?).ok()?;
    match status["available"].as_bool()? {
        true => status["version"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 64)
            .map(str::to_owned),
        false => Some(VERSION.into()),
    }
}

pub fn discovery(settings: &Settings) -> (String, Value) {
    let base = settings.base();
    (
        format!("homeassistant/update/{0}/{0}_update/config", settings.id),
        json!({"unique_id":format!("{}_update",settings.id),"name":"Service update",
        "device":{"identifiers":[settings.id]},"availability_topic":format!("{base}/$state"),
        "payload_available":"ready","payload_not_available":"lost","state_topic":format!("{base}/update/installed"),
        "latest_version_topic":format!("{base}/update/latest"),"device_class":"firmware"}),
    )
}

pub fn routes(path: PathBuf) -> Router {
    Router::new().route("/api/v2/updater/state",get(move ||{
        let latest=latest(&path);
        async move {
            let timestamp=jiff::Timestamp::now().to_string();
            Json(if let Some(version)=latest.filter(|s|s!=VERSION) {
                json!({"__class":"ValetudoUpdaterApprovalPendingState","version":version,"timestamp":timestamp,"busy":false,"metaData":{},"changelog":""})
            }else{
                json!({"__class":"ValetudoUpdaterIdleState","currentVersion":VERSION,"timestamp":timestamp,"busy":false,"metaData":{}})
            })
        }
    }))
}
