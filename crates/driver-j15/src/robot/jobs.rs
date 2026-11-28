//! Write-ahead recovery of the global settings temporarily borrowed by a cleaning job.
use crate::robot::{App, Error, Result, settings};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};
use tokio::sync::watch;

pub(crate) type Options = BTreeMap<String, String>;
pub(crate) fn supports(cap: &str) -> bool {
    matches!(
        cap,
        "OperationModeControlCapability"
            | "FanSpeedControlCapability"
            | "WaterUsageControlCapability"
            | "CleanRouteControlCapability"
    )
}
pub(crate) fn decode(input: &Value) -> Result<Options> {
    let opts: Options = serde_json::from_value(input.clone()).map_err(|_| Error::Invalid)?;
    for (cap, value) in &opts {
        if !supports(cap) {
            return Err(Error::Invalid);
        }
        settings::job_value(cap, value)?;
    }
    Ok(opts)
}
#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Clear,
    Recovery,
    Starting,
    Active,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Restore {
    settings: Options,
    passes: Option<(String, u8)>,
}
pub(crate) struct Journal {
    path: PathBuf,
    phase: Mutex<Phase>,
}
impl Journal {
    pub fn open(dir: &Path) -> io::Result<Self> {
        let path = dir.join("job-restore.json");
        let phase = if path.try_exists()? {
            Phase::Recovery
        } else {
            Phase::Clear
        };
        Ok(Self {
            path,
            phase: Mutex::new(phase),
        })
    }
    fn phase(&self) -> Phase {
        *self.phase.lock().unwrap()
    }
    fn mark(&self, phase: Phase) {
        *self.phase.lock().unwrap() = phase;
    }
    pub fn pending(&self) -> bool {
        self.phase() != Phase::Clear
    }
    fn save(&self, before: &Restore) -> io::Result<()> {
        let temp = self.path.with_extension("tmp");
        let mut file = File::create(&temp)?;
        file.write_all(&serde_json::to_vec(before)?)?;
        file.sync_all()?;
        fs::rename(temp, &self.path)?;
        self.mark(Phase::Recovery);
        File::open(self.path.parent().unwrap())?.sync_all()
    }
    fn clear(&self) -> Result<()> {
        fs::remove_file(&self.path)
            .or_else(|e| {
                if e.kind() == io::ErrorKind::NotFound {
                    Ok(())
                } else {
                    Err(e)
                }
            })
            .map_err(|_| Error::Storage)?;
        File::open(self.path.parent().unwrap())
            .and_then(|f| f.sync_all())
            .map_err(|_| Error::Storage)?;
        self.mark(Phase::Clear);
        Ok(())
    }
}
pub(crate) async fn end(app: &App) -> Result<()> {
    if !app.jobs.pending() {
        return Ok(());
    }
    app.jobs.mark(Phase::Recovery);
    let path = &app.jobs.path;
    if !path.try_exists().map_err(|_| Error::Storage)? {
        return app.jobs.clear();
    }
    if fs::metadata(path).map_err(|_| Error::Storage)?.len() > 2048 {
        return Err(Error::Storage);
    }
    let input = serde_json::from_slice(&fs::read(path).map_err(|_| Error::Storage)?)
        .map_err(|_| Error::Storage)?;
    let restore: Restore = serde_json::from_value(input).map_err(|_| Error::Storage)?;
    if let Some((target, n)) = restore.passes {
        app.preferences
            .lock()
            .map_err(|_| Error::Storage)?
            .set_passes(&target, n)?;
    }
    for (cap, value) in decode(&serde_json::json!(restore.settings))? {
        settings::job_set(app, &cap, &value).await?;
    }
    app.jobs.clear()
}
pub(crate) async fn launch(
    app: &App,
    (op, mut bytes): (u8, Vec<u8>),
    opts: Options,
    permanent: bool,
    passes: Option<u8>,
) -> Result<()> {
    if app.jobs.pending() {
        return Err(Error::Conflict);
    }
    if permanent
        && opts
            .get("CleanRouteControlCapability")
            .is_some_and(|s| s == "quick")
    {
        return Err(Error::Invalid);
    }
    let mut before = Options::new();
    let status = if opts.keys().any(|cap| cap != "CleanRouteControlCapability") {
        app.exchange(3, 1, &[]).await?
    } else {
        Vec::new()
    };
    for (cap, value) in &opts {
        let route;
        let page = if cap == "CleanRouteControlCapability" {
            route = app.exchange(3, 0xaa, &[]).await?;
            &route
        } else {
            &status
        };
        let current = settings::preset_value(cap, page)
            .and_then(|v| v.as_str().map(str::to_owned))
            .ok_or(Error::Protocol)?;
        if current != *value {
            before.insert(cap.clone(), current);
        }
        if op == 3 {
            let field = match cap.as_str() {
                "OperationModeControlCapability" => Some(2),
                "FanSpeedControlCapability" => Some(4),
                "WaterUsageControlCapability" => Some(5),
                _ => None,
            };
            if let Some(field) = field {
                let count = usize::from(bytes[0]);
                for room in bytes[1..].as_chunks_mut::<10>().0.iter_mut().take(count) {
                    room[field] = settings::job_value(cap, value)?;
                }
            }
        }
    }
    let target = match op {
        3 => Some("rooms"),
        5 => Some("zones"),
        _ => None,
    };
    let pass_change = if permanent && let Some((target, n)) = target.zip(passes) {
        let old = app
            .preferences
            .lock()
            .map_err(|_| Error::Storage)?
            .passes(target);
        (old != n).then_some((target, n, old))
    } else {
        None
    };
    if before.is_empty() && pass_change.is_none() {
        return app.set(op, &bytes).await;
    }
    let restore = Restore {
        settings: before,
        passes: pass_change.map(|(target, _, old)| (target.to_owned(), old)),
    };
    app.jobs.save(&restore).map_err(|_| Error::Storage)?;
    if let Some((target, n, _)) = pass_change {
        app.preferences
            .lock()
            .map_err(|_| Error::Storage)?
            .set_passes(target, n)?;
    }
    // The journal remains in recovery even if the HTTP request is cancelled between writes.
    for cap in restore.settings.keys() {
        settings::job_set(app, cap, &opts[cap]).await?;
    }
    app.set(op, &bytes).await?;
    if permanent {
        app.jobs.clear()
    } else {
        app.jobs.mark(Phase::Starting);
        Ok(())
    }
}
pub(crate) fn watch(app: App, mut shutdown: watch::Receiver<bool>) {
    let mut states = app.link.state.clone();
    tokio::spawn(async move {
        loop {
            if app.jobs.pending() {
                let _guard = app.write_lock.lock().await;
                let status = states
                    .borrow_and_update()
                    .as_ref()
                    .map(|s| s.status.clone());
                if let Some(status) = status {
                    let phase = app.jobs.phase();
                    match (phase, status.as_str()) {
                        (Phase::Recovery, _)
                        | (Phase::Starting | Phase::Active, "error")
                        | (Phase::Active, "idle" | "docked") => {
                            let _ = end(&app).await;
                        }
                        (Phase::Starting, "cleaning" | "returning" | "paused") => {
                            app.jobs.mark(Phase::Active)
                        }
                        _ => (),
                    }
                }
            }
            tokio::select! { result=states.changed()=>if result.is_err(){break}, _=shutdown.changed()=>break }
        }
    });
}
