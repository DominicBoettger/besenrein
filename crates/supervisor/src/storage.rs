use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::{Result, fail};

pub fn limited(mut reader: impl Read, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    (&mut reader).take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return fail("input exceeds size limit");
    }
    Ok(bytes)
}

pub fn json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    Ok(serde_json::from_slice(&limited(File::open(path)?, 16384)?)?)
}

pub fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    write_atomic(path, &serde_json::to_vec(value)?)
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().ok_or("missing parent")?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.flush()?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    File::open(parent)?.sync_all()?;
    Ok(())
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct State {
    pub current: u64,
    pub previous: Option<u64>,
    pub high_water: u64,
    pub pending: bool,
}

impl State {
    pub fn new(initial: u64) -> Self {
        Self {
            current: initial,
            previous: None,
            high_water: initial,
            pending: false,
        }
    }

    pub fn stage(&self, new: u64) -> Result<Self> {
        if self.pending || new <= self.high_water {
            return fail("release is pending or sequence has already been installed");
        }
        Ok(Self {
            current: new,
            previous: Some(self.current),
            high_water: new,
            pending: true,
        })
    }

    pub fn rollback(&self) -> Result<Self> {
        Ok(Self {
            current: self.previous.ok_or("no previous release")?,
            previous: None,
            high_water: self.high_water,
            pending: false,
        })
    }
}

// flock is released by the kernel after the last inherited descriptor closes.
pub struct Lock(pub File, pub bool);
impl Drop for Lock {
    fn drop(&mut self) {
        if !self.1 {
            let _ = self.0.unlock();
        }
    }
}
pub fn lock(root: &Path, name: &str) -> Result<Lock> {
    let f = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(name))?;
    f.try_lock()
        .map_err(|_| "another supervisor operation is active")?;
    Ok(Lock(f, name == "daemon.lock"))
}

pub fn wait_lock(root: &Path, name: &str) -> Result<Lock> {
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(name))?;
    file.lock()?;
    Ok(Lock(file, false))
}

pub fn release(root: &Path, seq: u64) -> PathBuf {
    root.join("releases").join(seq.to_string())
}

pub fn reconcile(root: &Path, state: &State) -> Result<()> {
    for (name, seq) in [
        ("current", Some(state.current)),
        ("previous", state.previous),
    ] {
        let link = root.join(name);
        let Some(seq) = seq else {
            match fs::remove_file(link) {
                Ok(_) => (),
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.into()),
            }
            continue;
        };
        let target = Path::new("releases").join(seq.to_string());
        if !root.join(&target).join("service").is_file() {
            return fail("release binary missing");
        }
        if fs::read_link(&link).ok().as_ref() == Some(&target) {
            continue;
        }
        let tmp = tempfile::tempdir_in(root)?;
        symlink(&target, tmp.path().join("link"))?;
        fs::rename(tmp.path().join("link"), link)?;
    }
    File::open(root)?.sync_all()?;
    Ok(())
}

pub fn persist(root: &Path, state: &State) -> Result<()> {
    write_json(&root.join("state.json"), state)?;
    crate::handoff::checkpoint(if state.pending {
        "ledger-pending"
    } else {
        "ledger-confirmed"
    });
    reconcile(root, state)
}

#[derive(Deserialize, Serialize)]
pub struct Running {
    pub pid: u32,
    pub sequence: u64,
    pub start_ticks: u64,
}
impl Running {
    pub fn observe(pid: u32, sequence: u64) -> Result<Self> {
        let stat = limited(File::open(format!("/proc/{pid}/stat"))?, 4096)?;
        let (_, fields) = std::str::from_utf8(&stat)?
            .rsplit_once(')')
            .ok_or("invalid process stat")?;
        let mut fields = fields.split_whitespace();
        if matches!(fields.next(), Some("Z" | "X") | None) {
            return fail("service process has exited");
        }
        let start_ticks = fields
            .nth(18)
            .ok_or("missing process start time")?
            .parse()?;
        Ok(Self {
            pid,
            sequence,
            start_ticks,
        })
    }

    pub fn confirm(path: &Path, sequence: u64) -> Result<Self> {
        let observed: Self = json(&path.with_file_name("j15-running.json"))?;
        let current = Self::observe(observed.pid, sequence)?;
        if observed.sequence != sequence || observed.start_ticks != current.start_ticks {
            return fail("release has no active process");
        }
        Ok(current)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Health {
    #[serde(rename = "quietUntil", default)]
    pub quiet_until: u64,
    pub firmware: bool,
    pub mqtt: bool,
    pub poll: bool,
    pub idle: bool,
    pub docked: bool,
    pub dnd: bool,
}

impl Health {
    pub fn live(&self) -> bool {
        self.firmware && self.mqtt && self.poll
    }
    pub fn quiet_safe(&self) -> bool {
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .is_ok_and(|d| d.as_secs() < self.quiet_until)
    }
    pub fn eligible(&self) -> bool {
        self.quiet_safe() && self.live() && self.idle && self.docked && !self.dnd
    }
}

pub fn health(path: &Path, now: SystemTime) -> Result<Health> {
    read_health(path, now).map(|(h, _)| h)
}

pub fn recovery_health(root: &Path, path: &Path, now: SystemTime) -> Result<Health> {
    let (mut h, sample) = read_health(path, now)?;
    match fs::metadata(root.join("quiet-volume.json")) {
        Ok(m) if m.modified()? > sample => h.quiet_until = 0,
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    Ok(h)
}

fn read_health(path: &Path, now: SystemTime) -> Result<(Health, SystemTime)> {
    use rustix::fs::{Mode, OFlags, open};
    use std::os::unix::fs::MetadataExt;
    let file = File::from(open(
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK,
        Mode::empty(),
    )?);
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || metadata.mode() & 0o022 != 0
        || metadata.uid() != rustix::process::geteuid().as_raw()
    {
        return fail("untrusted health report");
    }
    if now.duration_since(metadata.modified()?)? > Duration::from_secs(30) {
        return fail("health report expired");
    }
    Ok((
        serde_json::from_slice(&limited(file, 1024)?)?,
        metadata.modified()?,
    ))
}
