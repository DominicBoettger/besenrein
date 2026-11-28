//! Modified Rust adaptation of Valetudo protocol or compatibility behavior. See NOTICE.
use crate::{commands, config::Settings, discovery, map, status};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::Request,
};
use besenrein_firmware::{Driver, RobotDriver};
use besenrein_firmware::{MapSnapshot, Snapshot};
use rumqttc::{AsyncClient, Event, Incoming, LastWill, MqttOptions, QoS};
use serde_json::Value;
use std::{collections::BTreeMap, io, path::PathBuf, sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, watch},
    time,
};

const Q: QoS = QoS::AtLeastOnce;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone)]
pub struct Context {
    pub quiet: besenrein_api::quiet::Quiet,
    pub config: Arc<Settings>,
    pub state: watch::Receiver<Option<Snapshot>>,
    pub event_updates: watch::Receiver<()>,
    pub map: watch::Receiver<Option<MapSnapshot>>,
    pub router: Router,
    pub root: PathBuf,
    pub update_file: PathBuf,
}

fn map_segments(m: &Value) -> BTreeMap<String, String> {
    let mut segments = BTreeMap::new();
    for layer in m["layers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["type"] == "segment")
    {
        let meta = &layer["metaData"];
        let id = meta["segmentId"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| meta["segmentId"].to_string());
        segments.insert(id.clone(), meta["name"].as_str().unwrap_or(&id).to_owned());
    }
    segments
}

pub async fn read_api(router: &Router, path: &str) -> Option<Value> {
    let req = Request::get(path).body(Body::empty()).ok()?;
    let res = router.clone().oneshot(req).await.ok()?;
    if !res.status().is_success() {
        return None;
    }
    serde_json::from_slice(&to_bytes(res.into_body(), 128 * 1024).await.ok()?).ok()
}
use tower::ServiceExt;

pub async fn run(ctx: Context, connected: watch::Sender<bool>) {
    let mut first = true;
    loop {
        if !first {
            crate::admin::retry();
        }
        first = false;
        crate::admin::log("debug", "Connecting to MQTT broker");
        let failed = session(&ctx, &connected).await.is_err();
        crate::admin::disconnected(connected.send_replace(false), failed);
        time::sleep(Duration::from_secs(2)).await;
    }
}

fn options(cfg: &Settings, client_id: String) -> MqttOptions {
    let mut opts = MqttOptions::new(client_id, &cfg.host, cfg.port);
    opts.set_transport(cfg.transport.clone());
    opts.set_max_packet_size(128 * 1024, 2 * 1024 * 1024)
        .set_keep_alive(Duration::from_secs(10));
    if let Some((u, p)) = &cfg.credentials {
        opts.set_credentials(u, p);
    }
    opts
}

pub(crate) fn owned_favorite<'a>(
    cfg: &Settings,
    prefix: &str,
    topic: &'a str,
    payload: &[u8],
) -> Option<&'a str> {
    let id = topic.strip_prefix(prefix)?.strip_suffix("/config")?;
    uuid::Uuid::parse_str(id).ok()?;
    let config = serde_json::from_slice::<Value>(payload).ok()?;
    let command = format!("{}/favorites/{id}/start", cfg.base());
    (config["command_topic"] == command && config["unique_id"] == id).then_some(id)
}

async fn session(ctx: &Context, connected: &watch::Sender<bool>) -> Result<()> {
    let cfg = &ctx.config;
    reconcile_identity(ctx).await?;
    let base = cfg.base();
    let mut opts = options(cfg, format!("valetudo_{}", cfg.id));
    opts.set_last_will(LastWill::new(format!("{base}/$state"), "lost", Q, true));
    let (client, mut events) = AsyncClient::new(opts, 16);
    if !matches!(events.poll().await?, Event::Incoming(Incoming::ConnAck(_))) {
        return Err(io::Error::other("Expected broker acknowledgement").into());
    }
    connected.send_replace(true);
    crate::admin::connected();
    let (send, mut actions) = mpsc::channel::<commands::Action>(4);
    let discovery_prefix = format!("homeassistant/button/{}/", cfg.id);
    let (retained, mut check) = mpsc::channel::<String>(64);
    let reconcile = async {
        while let Some(id) = check.recv().await {
            if let Some(Value::Array(favorites)) = read_api(&ctx.router, "/api/v2/favorites").await
                && !favorites
                    .iter()
                    .any(|f| f["id"] == id && f["haButton"] == true)
            {
                let (topic, _) = discovery::favorite(cfg, &id, "");
                Publisher(client.clone())
                    .publish(topic, Q, true, Vec::new())
                    .await?;
            }
        }
        Ok::<(), rumqttc::ClientError>(())
    };
    let worker = async {
        while let Some(action) = actions.recv().await {
            if action.0.starts_with("/api/v2/events/")
                || action.0 == "/api/v2/valetudo/config/quiet-volume"
                || ctx.state.borrow().is_some()
            {
                commands::dispatch(&ctx.router, action).await;
            }
        }
    };
    let receive = async {
        let prefix = format!("{base}/");
        loop {
            if let Event::Incoming(Incoming::Publish(p)) = events.poll().await? {
                crate::admin::received(p.size());
                if cfg.home_assistant()
                    && p.retain
                    && let Some(id) = owned_favorite(cfg, &discovery_prefix, &p.topic, &p.payload)
                    && retained.try_send(id.to_owned()).is_err()
                {
                    return Err(rumqttc::ConnectionError::Io(io::Error::other(
                        "Discovery reconciliation queue full",
                    )));
                }
                if p.retain {
                    continue;
                }
                if let Some(topic) = p.topic.strip_prefix(&prefix)
                    && (topic == commands::EVENT_INTERACTION
                        || topic.starts_with("QuietVolume/")
                        || ctx.state.borrow().is_some())
                    && discovery::exposed(cfg, topic)
                    && let Ok(text) = std::str::from_utf8(&p.payload)
                    && let Some(action) = commands::command(topic, text, &cfg.id)
                {
                    let _ = send.try_send(action);
                }
            }
        }
        #[allow(unreachable_code)]
        Ok::<(), rumqttc::ConnectionError>(())
    };
    tokio::select! {
        result=reconcile=>Ok(result?), result=receive=>Ok(result?), result=publish(ctx.clone(),client.clone())=>result, _=worker=>Ok(()), result=crate::diagnostics::publish(ctx,client.clone())=>Ok(result?)
    }
}

pub(crate) struct Publisher(pub AsyncClient);

impl Publisher {
    pub async fn publish(
        &self,
        topic: String,
        qos: QoS,
        retain: bool,
        payload: impl Into<Vec<u8>>,
    ) -> std::result::Result<(), rumqttc::ClientError> {
        let bytes = payload.into();
        let len = bytes.len();
        let start = std::time::Instant::now();
        self.0.publish(topic, qos, retain, bytes).await?;
        Driver::mqtt_published(start, len);
        crate::admin::sent(len);
        Ok(())
    }
}

pub(crate) async fn publish(mut ctx: Context, client: AsyncClient) -> Result<()> {
    let client = Publisher(client);
    let cfg = &ctx.config;
    let base = cfg.base();
    client
        .publish(format!("{base}/$state"), QoS::AtMostOnce, true, "lost")
        .await?;
    for (topic, body) in discovery::discovery(cfg) {
        client.publish(topic, Q, true, body.to_string()).await?;
    }
    let ha = cfg.home_assistant();
    let provide_map = cfg.provide_map();
    if ha {
        for (topic, body) in discovery::quiet(cfg) {
            client.publish(topic, Q, true, body.to_string()).await?;
        }
        let (topic, payload) = discovery::vendor_guard(cfg);
        client.publish(topic, Q, true, payload.to_string()).await?;
        let (topic, payload) = crate::update::discovery(cfg);
        client.publish(topic, Q, true, payload.to_string()).await?;
    }
    client
        .publish(
            format!("{base}/update/installed"),
            Q,
            true,
            crate::update::VERSION,
        )
        .await?;
    let mut reported_version = None;
    for suffix in ["+/+/set", "favorites/+/start", commands::EVENT_INTERACTION] {
        client.0.subscribe(format!("{base}/{suffix}"), Q).await?;
    }
    if ha {
        client
            .0
            .subscribe(format!("{base}/hass/+/command"), Q)
            .await?;
        client
            .0
            .subscribe(format!("homeassistant/button/{}/+/config", cfg.id), Q)
            .await?;
    }
    let mut previous = BTreeMap::new();
    let mut last_status: Option<Snapshot> = None;
    let mut next_map_time = time::Instant::now();
    let mut last_available = false;
    let mut last_map = None;
    let mut publisher = map::Publisher::default();
    let mut last_segments = None;
    let mut last_pressure = crate::pressure::Level::Normal;
    let mut next_favorites = time::interval(Duration::from_secs(2));
    let mut buttons: BTreeMap<String, String> = BTreeMap::new();
    // Preserve discovery deletion across a service or broker reconnect.
    let inventory = ctx.root.join("advertised-buttons.json");
    if let Ok(bytes) = crate::read_limited(&inventory, 24_000) {
        buttons = serde_json::from_slice(&bytes).unwrap_or_default();
    }
    let mut first = true;
    let mut initial_map = true;
    loop {
        let state = ctx.state.borrow_and_update().clone();
        if let Some(ref snapshot) = state {
            if last_status.as_ref() != Some(snapshot) {
                let mut values = status::topics(snapshot, &cfg.id);
                values.retain(|topic, _| discovery::exposed(cfg, topic));
                for (suffix, v) in &values {
                    if previous.get(suffix) != Some(v) {
                        client
                            .publish(format!("{base}/{suffix}"), Q, true, v.clone())
                            .await?;
                    }
                }
                for suffix in previous.keys().filter(|s| !values.contains_key(*s)) {
                    client
                        .publish(format!("{base}/{suffix}"), Q, true, Vec::new())
                        .await?;
                }
                previous = values;
                last_status = Some(snapshot.clone());
            }
        } else {
            last_status = None;
            previous.clear();
        }
        besenrein_firmware::metrics::occupancy(
            besenrein_firmware::metrics::Cache::StatusTopics,
            previous.len(),
        );
        besenrein_firmware::metrics::occupancy(
            besenrein_firmware::metrics::Cache::FavoriteButtons,
            buttons.len(),
        );
        let pressure = crate::pressure::current();
        let next_map = state
            .as_ref()
            .and(ctx.map.borrow_and_update().as_ref())
            .filter(|_| provide_map && pressure != crate::pressure::Level::Maps)
            .map(|m| Driver::map_json(m).clone());
        let map_changed = match (&last_map, &next_map) {
            (Some(a), Some(b)) => !std::sync::Weak::ptr_eq(a, &Arc::downgrade(b)),
            (None, None) => initial_map,
            _ => true,
        };
        let defer_map = map_changed
            && next_map.is_some()
            && last_map.is_some()
            && pressure == last_pressure
            && time::Instant::now() < next_map_time;
        if (map_changed && !defer_map) || pressure != last_pressure {
            next_map_time = time::Instant::now() + Duration::from_millis(100);
            last_pressure = pressure;
            let (raw, png) = match &next_map {
                Some(map) => publisher.payloads(
                    map,
                    ha && pressure == crate::pressure::Level::Normal,
                    state
                        .as_ref()
                        .is_some_and(|s| Driver::status(s) != "docked"),
                )?,
                None => (vec![], vec![]),
            };
            if next_map.is_none() {
                publisher = map::Publisher::default();
            }
            let segments = next_map.as_deref().map(map_segments);
            last_map = next_map.as_ref().map(Arc::downgrade);
            // Allow the driver to update its map in place while the broker is busy.
            drop(next_map);
            for (name, payload) in [("map-data", raw), ("map-data-hass", png)] {
                if name == "map-data-hass" && !ha {
                    continue;
                }
                let topic = format!("{base}/MapData/{name}");
                if initial_map && !payload.is_empty() {
                    // An earlier installation may have left a retained image on the broker.
                    client
                        .publish(topic.clone(), QoS::AtMostOnce, true, Vec::new())
                        .await?;
                }
                client
                    .publish(topic, QoS::AtMostOnce, payload.is_empty(), payload)
                    .await?;
            }
            initial_map = false;
            if let Some(segments) = segments
                && last_segments.as_ref() != Some(&segments)
            {
                client
                    .publish(
                        format!("{base}/MapData/segments"),
                        Q,
                        true,
                        serde_json::to_vec(&segments)?,
                    )
                    .await?;
                if ha {
                    client
                        .publish(
                            format!("{base}/hass/{}_sensor_MapSegments", cfg.id),
                            Q,
                            true,
                            segments.len().to_string(),
                        )
                        .await?;
                }
                besenrein_firmware::metrics::occupancy(
                    besenrein_firmware::metrics::Cache::Segments,
                    segments.len(),
                );
                last_segments = Some(segments);
            }
            if !provide_map {
                client
                    .publish(format!("{base}/MapData/segments"), Q, true, "{}")
                    .await?;
                if ha {
                    client
                        .publish(
                            format!("{base}/hass/{}_sensor_MapSegments", cfg.id),
                            Q,
                            true,
                            "0",
                        )
                        .await?;
                }
            }
        } else {
            drop(next_map);
        }
        let available = state.is_some();
        if last_available != available {
            client
                .publish(
                    format!("{base}/$state"),
                    QoS::AtMostOnce,
                    true,
                    if available { "ready" } else { "lost" },
                )
                .await?;
            last_available = available;
        }
        tokio::select! {
            _=time::sleep_until(next_map_time),if defer_map=>{},
            s=ctx.state.changed()=>{s?;}, m=ctx.map.changed()=>{m?;},
            _=next_favorites.tick()=>{
                let latest=crate::update::latest(&ctx.update_file);
                if first || latest!=reported_version{client.publish(format!("{base}/update/latest"),Q,true,latest.clone().unwrap_or_default()).await?;reported_version=latest;}
                if !ha {first=false; continue;}
                if let Some(Value::Array(favorites))=read_api(&ctx.router,"/api/v2/favorites").await {
                    let mut next=BTreeMap::new();
                    for f in favorites.iter().filter(|f|f["haButton"]==true).take(50){
                        if let (Some(id),Some(name))=(f["id"].as_str(),f["name"].as_str()){
                            let (topic,body)=discovery::favorite(cfg,id,name);
                            if first || buttons.get(id)!=Some(&name.to_owned()){client.publish(topic,Q,true,body.to_string()).await?;}
                            next.insert(id.to_owned(),name.to_owned());
                        }
                    }
                    for id in buttons.keys().filter(|id|!next.contains_key(*id)){
                        let (topic,_)=discovery::favorite(cfg,id,"");
                        client.publish(topic,Q,true,Vec::new()).await?;
                    }
                    if next!=buttons {crate::write_atomic(&inventory,&serde_json::to_vec(&next)?)?;buttons=next;}
                    first=false;
                }
            }
        }
    }
}

/// Keep the last publishing configuration until its broker acknowledges cleanup.
/// The atomic journal is private because the previous broker may require credentials.
async fn reconcile_identity(ctx: &Context) -> io::Result<()> {
    let path = ctx.root.join("mqtt-publisher.json");
    let cfg = &ctx.config;
    let mut next = serde_json::json!({"mqtt": cfg.document["mqtt"]});
    next["mqtt"]["identity"]["identifier"] = serde_json::json!(cfg.id);
    match crate::read_limited(&path, 262144) {
        Ok(bytes) => {
            let old_document = serde_json::from_slice::<Value>(&bytes)?;
            if old_document == next {
                return Ok(());
            }
            let old = Settings::parse(old_document)?;
            if old.id != cfg.id {
                clear_discovery(&old, true).await?;
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e),
    }
    crate::write_atomic(&path, &serde_json::to_vec(&next)?)
}

/// Remove the retained discovery records that the February publisher cannot refresh.
/// The installer's restore hook runs this after the Rust publisher has exited.
pub(crate) async fn clear_extensions(cfg: &Settings) -> io::Result<()> {
    clear_discovery(cfg, false).await
}

async fn clear_discovery(cfg: &Settings, all: bool) -> io::Result<()> {
    if !cfg.mqtt {
        return Ok(());
    }
    let operation = async {
        let opts = options(cfg, format!("j15_restore_{}", cfg.id));
        let (client, mut events) = AsyncClient::new(opts, 4);
        let prefix = format!("homeassistant/button/{}/", cfg.id);
        client.subscribe(format!("{prefix}+/config"), Q).await?;
        let (update, _) = crate::update::discovery(cfg);
        let mut topics = Vec::new();
        loop {
            match events.poll().await? {
                Event::Incoming(Incoming::SubAck(ack)) => {
                    if ack
                        .return_codes
                        .contains(&rumqttc::SubscribeReasonCode::Failure)
                    {
                        return Err(io::Error::other("Discovery subscription denied").into());
                    }
                    // On Mosquitto this PUBACK is delivered after subscription replays.
                    client.publish(&update, Q, true, Vec::new()).await?;
                }
                Event::Incoming(Incoming::Publish(p)) if p.retain => {
                    if owned_favorite(cfg, &prefix, &p.topic, &p.payload).is_some() {
                        if topics.len() >= 100 {
                            return Err(
                                io::Error::other("Too many retained favorite buttons").into()
                            );
                        }
                        topics.push(p.topic);
                    }
                }
                Event::Incoming(Incoming::PubAck(_)) => break,
                _ => (),
            }
        }
        if all {
            topics.extend(discovery::all_topics(cfg));
        }
        let base = cfg.base();
        topics.extend(discovery::quiet(cfg).map(|(topic, _)| topic));
        topics.extend([
            format!("{base}/QuietVolume/enabled"),
            format!("{base}/QuietVolume/volume"),
            discovery::vendor_guard(cfg).0,
            format!("{base}/VendorGuard/healthy"),
            format!("{base}/update/installed"),
            format!("{base}/update/latest"),
        ]);
        for topic in topics {
            client.publish(topic, Q, true, Vec::new()).await?;
            while !matches!(events.poll().await?, Event::Incoming(Incoming::PubAck(_))) {}
        }
        Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
    };
    time::timeout(Duration::from_secs(5), operation)
        .await?
        .map_err(io::Error::other)
}
