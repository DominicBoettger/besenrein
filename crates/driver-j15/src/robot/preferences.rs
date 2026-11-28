use crate::robot::{App, Error, Result};
use axum::{Json, extract::State, http::StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Values {
    customizations: Value,
    welcome_dialog_dismissed: bool,
    #[serde(default)]
    job_passes: std::collections::BTreeMap<String, u8>,
}
pub struct Preferences {
    path: PathBuf,
    values: Values,
}
impl Preferences {
    pub fn open(dir: &Path, config: &Value) -> io::Result<Self> {
        let path = dir.join("ui-preferences.json");
        let values = match File::open(&path) {
            Ok(file) => {
                if file.metadata()?.len() > 8192 {
                    return Err(io::Error::other("UI preferences exceed size limit"));
                }
                let stored: Values = serde_json::from_reader(file.take(8193))?;
                if !stored.customizations.is_object() {
                    return Err(io::Error::other("Invalid UI customizations"));
                }
                stored
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Values {
                customizations: config
                    .pointer("/valetudo/customizations")
                    .filter(|v| v.is_object())
                    .cloned()
                    .unwrap_or_else(|| json!({})),
                job_passes: Default::default(),
                welcome_dialog_dismissed: config
                    .pointer("/oobe/welcomeDialogDismissed")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
            },
            Err(e) => return Err(e),
        };
        Ok(Self { path, values })
    }
    pub fn passes(&self, target: &str) -> u8 {
        self.values.job_passes.get(target).copied().unwrap_or(1)
    }
    pub fn set_passes(&mut self, target: &str, n: u8) -> Result<()> {
        if !matches!(target, "rooms" | "zones") || !(1..=3).contains(&n) {
            return Err(Error::Invalid);
        }
        self.change(|v| {
            v.job_passes.insert(target.into(), n);
        })
    }
    fn change(&mut self, edit: impl FnOnce(&mut Values)) -> Result<()> {
        let mut next = self.values.clone();
        edit(&mut next);
        if self.values == next {
            return Ok(());
        }
        let bytes = serde_json::to_vec(&next).map_err(|_| Error::Storage)?;
        if bytes.len() > 8192 {
            return Err(Error::Limit);
        }
        let save = || -> io::Result<()> {
            let temp = self.path.with_extension("new");
            let mut file = File::create(&temp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            fs::rename(temp, &self.path)?;
            File::open(self.path.parent().ok_or(io::ErrorKind::InvalidInput)?)?.sync_all()
        };
        save().map_err(|_| Error::Storage)?;
        self.values = next;
        Ok(())
    }
}
pub async fn job_defaults(State(app): State<App>) -> Result<Json<Value>> {
    let prefs = app.preferences.lock().map_err(|_| Error::Storage)?;
    Ok(Json(
        json!({"rooms":prefs.passes("rooms"),"zones":prefs.passes("zones")}),
    ))
}
pub async fn info(State(app): State<App>) -> Result<Json<Value>> {
    let prefs = app.preferences.lock().map_err(|_| Error::Storage)?;
    Ok(Json(
        json!({"embedded":true,"systemId":app.system_id.as_ref(),"welcomeDialogDismissed":prefs.values.welcome_dialog_dismissed}),
    ))
}
pub async fn get(State(app): State<App>) -> Result<Json<Value>> {
    let prefs = app.preferences.lock().map_err(|_| Error::Storage)?;
    Ok(Json(prefs.values.customizations.clone()))
}
pub async fn put(State(app): State<App>, Json(body): Json<Value>) -> Result<StatusCode> {
    let name = body["friendlyName"].as_str().ok_or(Error::Invalid)?;
    if name.chars().count() > 64 {
        return Err(Error::Limit);
    }
    if name.chars().any(char::is_control) {
        return Err(Error::Invalid);
    }
    app.preferences
        .lock()
        .map_err(|_| Error::Storage)?
        .change(|v| v.customizations["friendlyName"] = json!(name))?;
    Ok(StatusCode::OK)
}
pub async fn action(State(app): State<App>, Json(body): Json<Value>) -> Result<StatusCode> {
    match body["action"].as_str() {
        Some("dismissWelcomeDialog") => app
            .preferences
            .lock()
            .map_err(|_| Error::Storage)?
            .change(|v| v.welcome_dialog_dismissed = true)?,
        Some("restoreDefaultConfiguration") => return Err(Error::Unsupported),
        _ => return Err(Error::Invalid),
    }
    Ok(StatusCode::OK)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migration_and_restart_keep_operator_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let config = json!({"oobe":{"welcomeDialogDismissed":false},"valetudo":{"customizations":{"friendlyName":"Old"}}});
        let mut prefs = Preferences::open(dir.path(), &config).unwrap();
        assert!(!prefs.values.welcome_dialog_dismissed);
        prefs.change(|v| v.welcome_dialog_dismissed = true).unwrap();
        let reloaded = Preferences::open(dir.path(), &config).unwrap();
        assert!(reloaded.values.welcome_dialog_dismissed);
        assert_eq!(reloaded.values.customizations["friendlyName"], "Old");
        for bad in [
            vec![0; 8193],
            br#"{"customizations":"bad","welcomeDialogDismissed":true}"#.to_vec(),
        ] {
            fs::write(&reloaded.path, bad).unwrap();
            assert!(Preferences::open(dir.path(), &config).is_err());
        }
    }
}
