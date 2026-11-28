use crate::robot::{App, Error, Result, attributes};
use axum::{
    Json,
    extract::{Path, State},
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};
use tokio::sync::watch;
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct Events {
    items: VecDeque<Value>,
    in_error: bool,
    updates: watch::Sender<()>,
}
pub(crate) fn timestamp() -> String {
    // Valetudo stores a JavaScript Date, whose JSON form is UTC with millisecond precision.
    let now = time::OffsetDateTime::now_utc();
    format!(
        "{}T{:02}:{:02}:{:02}.{:03}Z",
        now.date(),
        now.hour(),
        now.minute(),
        now.second(),
        now.millisecond()
    )
}
impl Events {
    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }
    pub(crate) fn subscribe(&self) -> watch::Receiver<()> {
        self.updates.subscribe()
    }
    pub fn raise(&mut self, id: String, kind: &str, message: &str) {
        self.items.retain(|v| v["id"] != id);
        if self.items.len() >= 50 {
            self.items.pop_back();
        }
        self.items.push_front(json!({"__class":kind,"metaData":{},"id":id,"timestamp":timestamp(),"processed":false,"message":message}));
        self.updates.send_replace(());
    }
    pub fn observe(&mut self, snapshot: Option<&crate::Snapshot>) {
        let Some(s) = snapshot else { return };
        let active = s.status == "error";
        if active && !self.in_error {
            let attrs = attributes(s);
            let message = attrs
                .iter()
                .find(|v| v["__class"] == "StatusStateAttribute")
                .and_then(|v| v["error"]["message"].as_str())
                .unwrap_or("Unknown Error");
            self.raise(
                Uuid::new_v4().to_string(),
                "ErrorStateValetudoEvent",
                message,
            );
        }
        self.in_error = active;
    }
}
pub fn watch_state(
    events: Arc<Mutex<Events>>,
    mut state: watch::Receiver<Option<crate::Snapshot>>,
    mut shutdown: watch::Receiver<bool>,
) {
    tokio::spawn(async move {
        loop {
            if let Ok(mut events) = events.lock() {
                events.observe(state.borrow_and_update().as_ref());
            }
            tokio::select! {changed=state.changed()=>if changed.is_err(){return},_=shutdown.changed()=>return}
        }
    });
}
pub async fn list(State(app): State<App>) -> Result<Json<Value>> {
    let mut events = app.events.lock().map_err(|_| Error::Storage)?;
    events.observe(app.link.state.borrow().as_ref());
    Ok(Json(json!(events.items)))
}
pub async fn get(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    Ok(Json(
        app.events
            .lock()
            .map_err(|_| Error::Storage)?
            .items
            .iter()
            .find(|v| v["id"] == id)
            .cloned()
            .ok_or(Error::Missing)?,
    ))
}
pub async fn interact(
    State(app): State<App>,
    Path(id): Path<String>,
    Json(input): Json<Value>,
) -> Result<Json<Value>> {
    let mut store = app.events.lock().map_err(|_| Error::Storage)?;
    let event = store
        .items
        .iter_mut()
        .find(|v| v["id"] == id)
        .ok_or(Error::Missing)?;
    if input.get("interaction").is_none() {
        return Err(Error::Invalid);
    }
    if input["interaction"] != "ok" || event["processed"] == true {
        return Err(Error::Interaction);
    }
    event["processed"] = json!(true);
    let updated = event.clone();
    store.updates.send_replace(());
    Ok(Json(updated))
}
