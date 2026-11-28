use crate::robot::{App, Error, Result, attributes};
use axum::{
    Json,
    extract::State,
    response::{
        IntoResponse, Response, Sse,
        sse::{Event, KeepAlive},
    },
};
use serde_json::{Value, json};
use std::{convert::Infallible, time::Duration};

pub enum Channel {
    State,
    Attributes,
    Map,
}
pub async fn events(app: App, channel: Channel) -> Result<Response> {
    let permit = app
        .sse_slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| Error::Busy)?;
    let mut state = app.link.state.clone();
    let mut map = app.link.map.clone();
    app.snapshot()?;
    let stream = async_stream::stream! {
        let _permit=permit;
        loop{
            let snapshot=state.borrow_and_update().clone();
            let Some(snapshot)=snapshot else {break};
            let event=match channel{
                Channel::State=>Event::default().event("StateUpdated").json_data(json!({"__class":"RobotState","metaData":{"version":1},"attributes":attributes(&snapshot),"map":app.map().ok().as_ref().map(|v|v.json.as_ref())})),
                Channel::Attributes=>Event::default().event("StateAttributesUpdated").json_data(attributes(&snapshot)),
                Channel::Map=>match app.map(){Ok(map)=>Event::default().event("MapUpdated").json_data(map.json.as_ref()),Err(_)=>Event::default().comment("Awaiting map").json_data(Value::Null)}
            };
            let Ok(event)=event else{break};
            map.borrow_and_update();
            yield Ok::<_,Infallible>(event);
            loop{
                tokio::select!{
                    change=state.changed()=>{if change.is_err(){return}
                        if !matches!(channel,Channel::Map)||state.borrow_and_update().is_none(){break}},
                    change=map.changed()=>{if change.is_err(){return}
                        if !matches!(channel,Channel::Attributes){break}}
                }
            }
        }
    };
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(5)))
        .into_response())
}
pub async fn properties(State(app): State<App>) -> Json<Value> {
    let mut out = json!({});
    let path = app.embedded.root.join("etc/version.conf");
    if let Ok(file) = std::fs::File::open(path) {
        use std::io::Read;
        let mut text = String::new();
        if file.take(1024).read_to_string(&mut text).is_ok()
            && let Some(version) = text.trim().rsplit('_').next().filter(|v| !v.is_empty())
        {
            out["firmwareVersion"] = json!(version);
        }
    }
    Json(out)
}
