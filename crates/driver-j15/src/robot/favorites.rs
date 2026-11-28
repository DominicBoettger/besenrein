use crate::robot::{App, Error, Result, jobs, maps};
use axum::{
    Json,
    extract::{Path as Param, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

const MAX_BYTES: usize = 100_000;
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Favorite {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub items: Vec<Value>,
    #[serde(default, skip_serializing_if = "jobs::Options::is_empty")]
    pub job_options: jobs::Options,
    pub created_at: u64,
    pub updated_at: u64,
    pub ha_button: bool,
    pub map_fingerprint: String,
}

pub(crate) struct Store {
    path: PathBuf,
    items: Vec<Favorite>,
    primary_valid: bool,
    pub damaged: bool,
}

fn load(path: &Path) -> io::Result<Vec<Favorite>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err(io::Error::other("Favorite file exceeds size limit"));
    }
    let doc: Value = serde_json::from_slice(&bytes)?;
    let list: Vec<Favorite> = if doc.is_array() {
        serde_json::from_value(doc)?
    } else if doc["schemaVersion"] == 1 {
        serde_json::from_value(doc["favorites"].clone())?
    } else {
        return Err(io::Error::other("Unknown favorite storage version"));
    };
    if list.len() > 50 {
        return Err(io::Error::other("Too many favorites"));
    }
    for (i, f) in list.iter().enumerate() {
        if Uuid::parse_str(&f.id).is_err()
            || list[..i].iter().any(|p| p.id == f.id || p.name == f.name)
            || validate(f).is_err()
        {
            return Err(io::Error::other("Invalid favorite file"));
        }
    }
    Ok(list)
}

impl Store {
    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }
    pub fn open(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let path = dir.join("favorites.json");
        let (items, primary_valid, damaged) = match load(&path) {
            Ok(list) => (list, true, false),
            Err(first) => match load(&path.with_extension("bak")) {
                Ok(list) => (list, false, true),
                Err(second)
                    if first.kind() == io::ErrorKind::NotFound
                        && second.kind() == io::ErrorKind::NotFound =>
                {
                    (vec![], false, false)
                }
                Err(_) => (vec![], false, true),
            },
        };
        Ok(Self {
            path,
            items,
            primary_valid,
            damaged,
        })
    }

    pub fn invalidate_zones(&mut self) -> Result<()> {
        let mut items = self.items.clone();
        for f in items.iter_mut().filter(|f| f.kind == "zones") {
            f.map_fingerprint.clear();
        }
        if items != self.items {
            self.replace(items)?
        }
        Ok(())
    }

    fn replace(&mut self, items: Vec<Favorite>) -> Result<()> {
        let bytes = serde_json::to_vec(&json!({"schemaVersion":1,"favorites":items}))
            .map_err(|_| Error::Storage)?;
        if bytes.len() > MAX_BYTES || items.len() > 50 {
            return Err(Error::Limit);
        }
        let commit = || -> io::Result<()> {
            let parent = File::open(self.path.parent().unwrap())?;
            let tmp = self.path.with_extension("new");
            let mut file = File::create(&tmp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            if self.primary_valid {
                let next_backup = self.path.with_extension("bak.new");
                fs::copy(&self.path, &next_backup)?;
                File::open(&next_backup)?.sync_all()?;
                fs::rename(next_backup, self.path.with_extension("bak"))?;
                parent.sync_all()?;
            }
            fs::rename(tmp, &self.path)?;
            parent.sync_all()
        };
        commit().map_err(|_| Error::Storage)?;
        self.primary_valid = true;
        self.items = items;
        Ok(())
    }

    fn lookup(&self, id: &str) -> Result<&Favorite> {
        self.items.iter().find(|f| f.id == id).ok_or(Error::Missing)
    }
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn validate(f: &Favorite) -> Result<()> {
    if f.name.trim().is_empty() || f.name.chars().count() > 40 || f.items.is_empty() {
        return Err(Error::Invalid);
    }
    jobs::decode(&json!(f.job_options))?;
    match f.kind.as_str() {
        "rooms" if f.items.len() <= 10 => {
            let mut seen = Vec::new();
            for i in &f.items {
                let id = maps::segment_id(&i["segmentId"])?;
                if seen.contains(&id) {
                    return Err(Error::Invalid);
                }
                seen.push(id);
                maps::passes(i.get("iterations"))?;
            }
        }
        "zones" if f.items.len() <= 5 => {
            for i in &f.items {
                for k in ["x1", "y1", "x2", "y2"] {
                    i[k].as_u64()
                        .and_then(|v| u32::try_from(v).ok())
                        .ok_or(Error::Invalid)?;
                }
                if i["x1"] == i["x2"] || i["y1"] == i["y2"] {
                    return Err(Error::Invalid);
                }
                maps::passes(i.get("iterations"))?;
            }
        }
        _ => return Err(Error::Invalid),
    }
    Ok(())
}
fn zone_items(f: &Favorite) -> Result<Vec<(Value, u8)>> {
    f.items.iter().map(|item|{
        let coords=|k:&str|item[k].as_u64().ok_or(Error::Invalid);
        let (ax,ay,bx,by)=(coords("x1")?,coords("y1")?,coords("x2")?,coords("y2")?);
        let (x1,y1,x2,y2)=(ax.min(bx),ay.min(by),ax.max(bx),ay.max(by));
        Ok((json!({"pA":{"x":x1,"y":y1},"pB":{"x":x2,"y":y1},"pC":{"x":x2,"y":y2},"pD":{"x":x1,"y":y2}}),maps::passes(item.get("iterations"))?))
    }).collect()
}
fn command(app: &App, f: &Favorite) -> Result<(u8, Vec<u8>)> {
    let snap = app.snapshot()?;
    let map = app.map()?;
    if f.kind == "zones" {
        if f.map_fingerprint != maps::fingerprint(&map)? {
            return Err(Error::Conflict);
        }
        Ok((5, maps::zone_bytes(&map, &zone_items(f)?)?))
    } else {
        let rooms = f
            .items
            .iter()
            .map(|i| {
                Ok((
                    maps::segment_id(&i["segmentId"])?,
                    maps::passes(i.get("iterations"))?,
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok((3, maps::room_bytes(&map, &snap.raw, &rooms)?))
    }
}

struct Availability {
    map: Option<(String, Vec<u8>)>,
    ready: bool,
}
impl Availability {
    fn current(app: &App) -> Self {
        let map = app.map().ok().and_then(|m| {
            Some((
                maps::fingerprint(&m).ok()?,
                maps::segments(&m)
                    .ok()?
                    .iter()
                    .filter_map(|s| maps::segment_id(&s["id"]).ok())
                    .collect(),
            ))
        });
        let ready = app
            .snapshot()
            .is_ok_and(|s| matches!(s.status.as_str(), "idle" | "docked"));
        Self { map, ready }
    }
    fn view(&self, f: &Favorite) -> Value {
        let mut value = json!(f);
        let reason = match &self.map {
            None => Some("unavailable"),
            Some((fingerprint, _)) if f.kind == "zones" && *fingerprint != f.map_fingerprint => {
                Some("map_changed")
            }
            Some((_, ids))
                if f.kind == "rooms"
                    && f.items
                        .iter()
                        .filter_map(|i| maps::segment_id(&i["segmentId"]).ok())
                        .any(|id| !ids.contains(&id)) =>
            {
                Some("missing_room")
            }
            _ if !self.ready => Some("job_active"),
            _ => None,
        };
        value["needsReview"] = json!(matches!(reason, Some("map_changed" | "missing_room")));
        value["canStart"] = json!(reason.is_none());
        if let Some(reason) = reason {
            value["unavailableReason"] = json!(reason);
        }
        value
    }
}
pub(crate) async fn list(State(app): State<App>) -> Result<Json<Vec<Value>>> {
    let store = app.store.lock().map_err(|_| Error::Storage)?;
    if store.items.is_empty() {
        return Ok(Json(vec![]));
    }
    let availability = Availability::current(&app);
    Ok(Json(
        store.items.iter().map(|f| availability.view(f)).collect(),
    ))
}
pub(crate) async fn get(State(app): State<App>, Param(id): Param<String>) -> Result<Json<Value>> {
    let store = app.store.lock().map_err(|_| Error::Storage)?;
    Ok(Json(Availability::current(&app).view(store.lookup(&id)?)))
}
pub(crate) async fn create(
    State(app): State<App>,
    Json(input): Json<Value>,
) -> Result<(StatusCode, Json<Favorite>)> {
    let timestamp = now();
    let f = Favorite {
        id: Uuid::new_v4().to_string(),
        name: String::new(),
        kind: String::new(),
        job_options: Default::default(),
        items: vec![],
        ha_button: false,
        map_fingerprint: String::new(),
        created_at: timestamp,
        updated_at: timestamp,
    };
    let mut store = app.store.lock().map_err(|_| Error::Storage)?;
    let f = apply(&app, f, &input)?;
    let mut list = store.items.clone();
    if list.iter().any(|p| p.name == f.name) {
        return Err(Error::Conflict);
    }
    list.push(f.clone());
    store.replace(list)?;
    Ok((StatusCode::CREATED, Json(f)))
}
fn apply(app: &App, mut f: Favorite, input: &Value) -> Result<Favorite> {
    let fields = input.as_object().ok_or(Error::Invalid)?;
    if fields.keys().any(|k| {
        ![
            "name",
            "kind",
            "items",
            "haButton",
            "storePasses",
            "review",
            "jobOptions",
        ]
        .contains(&k.as_str())
    }) {
        return Err(Error::Invalid);
    }
    if let Some(v) = input.get("name") {
        f.name = v.as_str().ok_or(Error::Invalid)?.trim().into();
    }
    if let Some(v) = input.get("kind") {
        f.kind = v.as_str().ok_or(Error::Invalid)?.into();
    }
    if let Some(v) = input.get("haButton") {
        f.ha_button = v.as_bool().ok_or(Error::Invalid)?;
    }
    if let Some(v) = input.get("jobOptions") {
        f.job_options = jobs::decode(v)?;
    }
    if let Some(v) = input.get("items") {
        f.items = v.as_array().ok_or(Error::Invalid)?.clone();
    }
    if input.get("storePasses") == Some(&Value::Bool(false)) {
        for i in &mut f.items {
            let obj = i.as_object_mut().ok_or(Error::Invalid)?;
            obj.insert("iterations".into(), json!(1));
        }
    }
    validate(&f)?;
    if fields.contains_key("items") || fields.contains_key("kind") || input["review"] == true {
        let map = app.map()?;
        f.map_fingerprint = maps::fingerprint(&map)?;
        command(app, &f)?;
    }
    f.updated_at = now();
    Ok(f)
}
pub(crate) async fn update(
    State(app): State<App>,
    Param(id): Param<String>,
    Json(input): Json<Value>,
) -> Result<Json<Favorite>> {
    let mut store = app.store.lock().map_err(|_| Error::Storage)?;
    let before = store.lookup(&id)?;
    let mut f = apply(&app, before.clone(), &input)?;
    f.updated_at = before.updated_at;
    if f == *before {
        return Ok(Json(f));
    }
    f.updated_at = now();
    if store
        .items
        .iter()
        .any(|other| other.id != id && other.name == f.name)
    {
        return Err(Error::Conflict);
    }
    let mut list = store.items.clone();
    *list.iter_mut().find(|p| p.id == id).unwrap() = f.clone();
    store.replace(list)?;
    Ok(Json(f))
}
pub(crate) async fn delete(State(app): State<App>, Param(id): Param<String>) -> Result<StatusCode> {
    let mut store = app.store.lock().map_err(|_| Error::Storage)?;
    store.lookup(&id)?;
    let mut list = store.items.clone();
    list.retain(|p| p.id != id);
    store.replace(list)?;
    Ok(StatusCode::NO_CONTENT)
}
pub(crate) async fn start(
    State(app): State<App>,
    Param(id): Param<String>,
    input: Option<Json<Value>>,
) -> Result<StatusCode> {
    let _guard = app.write_lock.try_lock().map_err(|_| Error::Busy)?;
    if !matches!(app.snapshot()?.status.as_str(), "idle" | "docked") {
        return Err(Error::Conflict);
    }
    let mut favorite = app
        .store
        .lock()
        .map_err(|_| Error::Storage)?
        .lookup(&id)?
        .clone();
    let input = input.map(|v| v.0).unwrap_or(Value::Null);
    if let Some(n) = input.get("iterations") {
        let n = maps::passes(Some(n))?;
        for item in &mut favorite.items {
            item["iterations"] = json!(n);
        }
    }
    let (op, bytes) = command(&app, &favorite)?;
    let opts = input
        .get("jobOptions")
        .map(jobs::decode)
        .transpose()?
        .unwrap_or(favorite.job_options);
    jobs::launch(
        &app,
        (op, bytes),
        opts,
        input["saveDefault"] == true,
        input
            .get("iterations")
            .map(|n| maps::passes(Some(n)))
            .transpose()?,
    )
    .await?;
    Ok(StatusCode::OK)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn stored(name: &str) -> Favorite {
        Favorite {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            kind: "rooms".into(),
            job_options: Default::default(),
            items: vec![json!({"segmentId":"1","iterations":1})],
            ha_button: false,
            map_fingerprint: String::new(),
            created_at: 0,
            updated_at: 0,
        }
    }
    #[test]
    fn legacy_files_upgrade_on_write_and_truncated_writes_recover() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("favorites.json");
        let old = stored("Old");
        let fresh = stored("New");
        fs::write(&path, serde_json::to_vec(&vec![old.clone()]).unwrap()).unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        store.replace(vec![old.clone(), fresh.clone()]).unwrap();
        let doc: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(doc["schemaVersion"], 1);
        fs::write(path.with_extension("new"), b"{").unwrap();
        assert_eq!(Store::open(dir.path()).unwrap().items.len(), 2);
        fs::write(&path, b"{").unwrap();
        let mut recovered = Store::open(dir.path()).unwrap();
        assert!(recovered.damaged);
        assert_eq!(recovered.items, vec![old.clone()]);
        recovered.replace(vec![fresh]).unwrap();
        assert_eq!(load(&path.with_extension("bak")).unwrap(), vec![old]);
        fs::write(path, b"").unwrap();
        fs::remove_file(dir.path().join("favorites.bak")).unwrap();
        let empty = Store::open(dir.path()).unwrap();
        assert!(empty.items.is_empty() && empty.damaged);
    }
    #[test]
    fn invalid_and_oversize_documents_are_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("favorites.json");
        for bytes in [
            vec![0; 100001],
            serde_json::to_vec(&vec![stored("x"); 51]).unwrap(),
            br#"{"schemaVersion":2}"#.to_vec(),
        ] {
            fs::write(&path, bytes).unwrap();
            assert!(Store::open(dir.path()).unwrap().damaged);
        }
        let mut invalid = stored("a");
        invalid.id = "wrong".into();
        assert!(
            validate(&Favorite {
                name: "".into(),
                ..invalid.clone()
            })
            .is_err()
        );
        fs::write(&path, serde_json::to_vec(&vec![invalid]).unwrap()).unwrap();
        assert!(Store::open(dir.path()).unwrap().damaged);
    }
}
