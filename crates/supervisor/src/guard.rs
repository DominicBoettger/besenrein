//! Recovery for the installed navigation firmware. All filesystem tests use a synthetic root.
use crate::{Diagnostics, Result, storage};
use besenrein_firmware::platform::{self, is_record as record};
use rustix::fs::{CWD, Mode, OFlags, RenameFlags, open, renameat_with};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsStr,
    fs,
    io::{self, Read},
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn aged(path: &Path, now: SystemTime) -> io::Result<bool> {
    let m = fs::symlink_metadata(path)?;
    Ok(m.is_file()
        && m.len() == 0
        && now.duration_since(m.modified()?).unwrap_or_default() >= Duration::from_secs(1))
}

fn move_once(src: &Path, dst: &Path) -> io::Result<()> {
    renameat_with(CWD, src, CWD, dst, RenameFlags::NOREPLACE).map_err(Into::into)
}

fn process_gone(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::NotFound) || e.raw_os_error() == Some(3)
}

fn pids(procfs: &Path) -> io::Result<impl Iterator<Item = io::Result<fs::DirEntry>>> {
    Ok(fs::read_dir(procfs)?.filter(|entry| {
        entry.as_ref().map_or(true, |e| {
            e.file_name()
                .as_encoded_bytes()
                .iter()
                .all(u8::is_ascii_digit)
        })
    }))
}

fn vendor_pid(procfs: &Path, exe: &Path) -> io::Result<Option<u32>> {
    for entry in pids(procfs)? {
        let entry = entry?;
        match fs::read_link(entry.path().join("exe")) {
            Ok(p) if p == exe => {
                return Ok(entry.file_name().to_str().and_then(|n| n.parse().ok()));
            }
            Err(e) if !process_gone(&e) => return Err(e),
            _ => {}
        }
    }
    Ok(None)
}

// A delayed writer can hold an empty file longer than the age threshold.
fn in_use(procfs: &Path, m: &fs::Metadata) -> io::Result<bool> {
    for p in pids(procfs)? {
        let fds = match fs::read_dir(p?.path().join("fd")) {
            Ok(f) => f,
            Err(e) if process_gone(&e) => continue,
            Err(e) => return Err(e),
        };
        for fd in fds {
            match fs::metadata(fd?.path()) {
                Ok(other) if other.dev() == m.dev() && other.ino() == m.ino() => return Ok(true),
                Err(e) if !process_gone(&e) => return Err(e),
                _ => {}
            }
        }
    }
    Ok(false)
}

fn owned(name: &OsStr) -> bool {
    let Some(s) = name.to_str() else { return false };
    record(name)
        || s.rsplit_once('.').is_some_and(|(base, n)| {
            record(OsStr::new(base)) && n.parse::<u8>().is_ok_and(|v| v <= 20)
        })
}

fn prune(dir: &Path, procfs: &Path, mut action: impl FnMut(&'static str)) -> Result<()> {
    loop {
        let mut count = 0usize;
        let mut oldest = None;
        for e in fs::read_dir(dir)? {
            let e = e?;
            if !owned(&e.file_name()) {
                continue;
            }
            let p = e.path();
            let m = fs::symlink_metadata(&p)?;
            if !m.is_file() || m.len() != 0 {
                continue;
            }
            count += 1;
            let key = (m.modified()?, p);
            if oldest.as_ref().is_none_or(|v| &key < v) {
                oldest = Some(key)
            }
        }
        if count <= 20 {
            return Ok(());
        }
        let path = oldest.unwrap().1;
        let m = fs::symlink_metadata(&path)?;
        if !m.is_file() || m.len() != 0 || in_use(procfs, &m)? {
            return Err("quarantine entry changed".into());
        }
        fs::remove_file(path)?;
        action("expired");
    }
}

fn quarantine(
    logs: &Path,
    procfs: &Path,
    now: SystemTime,
    mut action: impl FnMut(&'static str),
) -> Result<bool> {
    let mut ready = true;
    let source = logs.join(platform::RECORDS);
    let dir = logs.join(platform::QUARANTINE);
    if fs::symlink_metadata(&source).is_ok_and(|m| !m.is_dir()) {
        return Err("invalid record directory".into());
    }
    let entries = match fs::read_dir(source) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(true),
        Err(e) => return Err(e.into()),
    };
    for e in entries {
        let e = e?;
        let name = e.file_name();
        if !record(&name) {
            continue;
        }
        let path = e.path();
        let original = fs::symlink_metadata(&path)?;
        if !original.is_file() || original.len() != 0 {
            continue;
        }
        if !aged(&path, now)? {
            ready = false;
            continue;
        }
        if in_use(procfs, &original)? {
            ready = false;
            continue;
        }
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => {}
        }
        if !fs::symlink_metadata(&dir)?.is_dir() {
            return Err("invalid quarantine directory".into());
        }
        let mut moved_empty = false;
        for index in 0..=20 {
            let dst = if index == 0 {
                dir.join(&name)
            } else {
                dir.join(format!("{}.{index}", name.to_string_lossy()))
            };
            if !aged(&path, now)? {
                break;
            }
            match move_once(&path, &dst) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
                Ok(()) => {}
            }
            let moved = fs::symlink_metadata(&dst)?;
            if moved.ino() != original.ino()
                || moved.dev() != original.dev()
                || !aged(&dst, now)?
                || in_use(procfs, &moved).unwrap_or(true)
            {
                move_once(&dst, &path)?;
                break;
            }
            moved_empty = true;
            action("quarantined");
            prune(&dir, procfs, &mut action)?;
            break;
        }
        ready &= moved_empty;
    }
    Ok(ready)
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct History {
    quarantined: u64,
    restarts: u64,
    reboots: u64,
    reboot_times: [u64; 2],
    sequence: u64,
    last_action: String,
}

impl History {
    fn permits_reboot(&self, now: u64) -> bool {
        now >= 86400
            && self.reboot_times.iter().all(|t| *t <= now)
            && self
                .reboot_times
                .iter()
                .any(|t| *t == 0 || now - t >= 86400)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Report<'a> {
    present: bool,
    pid: Option<u32>,
    absence_seconds: u64,
    last_absence_seconds: u64,
    quarantined: u64,
    restarts: u64,
    reboots: u64,
    sequence: u64,
    last_action: &'a str,
    last_crash_timestamp: Option<&'a str>,
}

pub(super) struct Guard {
    platform: PathBuf,
    pub observing: bool,
    history: History,
    loaded: bool,
    absent: Option<Instant>,
    attempted: Option<Instant>,
    present_since: Option<Instant>,
    reboot_attempted: bool,
    quiet_wait: Option<Instant>,
    quiet_reported: bool,
    child: Option<Child>,
    last_absence: u64,
    last_report: Option<(Option<u32>, u64, Instant)>,
    fault: bool,
}

impl Guard {
    pub fn new(platform: PathBuf) -> Self {
        Self {
            platform,
            observing: false,
            history: History::default(),
            loaded: false,
            absent: None,
            attempted: None,
            present_since: None,
            reboot_attempted: false,
            quiet_wait: None,
            quiet_reported: false,
            child: None,
            last_absence: 0,
            last_report: None,
            fault: false,
        }
    }
    pub fn confirmed(&self) -> bool {
        !self.fault && self.last_report.is_some_and(|(pid, ..)| pid.is_some())
    }
    pub fn tick(&mut self, root: &Path, heartbeat: &Path, now: Instant, log: &mut Diagnostics) {
        let result = self.update(root, heartbeat, now, log);
        if result.is_err() {
            self.absent = None;
        }
        if result.is_err() && !self.fault {
            log.log("Vendor guard inspection or recovery failed")
        }
        self.fault = result.is_err();
    }
    fn update(
        &mut self,
        root: &Path,
        heartbeat: &Path,
        now: Instant,
        log: &mut Diagnostics,
    ) -> Result<()> {
        let ledger = root.join("vendor-guard.json");
        if !self.loaded {
            self.history = match fs::File::open(&ledger) {
                Ok(f) => serde_json::from_slice(&storage::limited(f, 2048)?)?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => History::default(),
                Err(e) => return Err(e.into()),
            };
            let dir = self
                .platform
                .join(platform::LOGS)
                .join(platform::QUARANTINE);
            if fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
                prune(&dir, &self.platform.join("proc"), |_| {
                    log.log("Old empty quarantine file removed")
                })?;
            }
            self.loaded = true
        }
        let procfs = self.platform.join("proc");
        let exe = self.platform.join(platform::CLIENT);
        let wall = SystemTime::now();
        let seconds = wall.duration_since(UNIX_EPOCH)?.as_secs();
        let mut event = |history: &mut History, kind: &'static str| {
            history.sequence = history.sequence.saturating_add(1);
            history.last_action = kind.into();
            log.log(match kind {
                "restart" => "Vendor client restart requested",
                "reboot" => "Vendor recovery reboot requested",
                "quietDeferred" => {
                    "Recovery reboot deferred: quiet-volume confirmation unavailable"
                }
                "expired" => "Old empty quarantine file removed",
                _ => "Empty vendor record quarantined",
            });
            storage::write_json(&ledger, history)
        };
        let mut saved = Ok(());
        let ready = quarantine(&self.platform.join(platform::LOGS), &procfs, wall, |kind| {
            if kind == "quarantined" {
                self.history.quarantined = self.history.quarantined.saturating_add(1)
            }
            if let Err(e) = event(&mut self.history, kind) {
                saved = Err(e)
            }
        })?;
        saved?;
        if let Some(child) = &mut self.child
            && child.try_wait()?.is_some()
        {
            self.child = None
        }
        let cached = self.last_report.and_then(|(pid, ..)| pid).filter(|pid| {
            fs::read_link(procfs.join(pid.to_string()).join("exe")).is_ok_and(|path| path == exe)
        });
        let pid = match cached {
            Some(pid) => Some(pid),
            None => vendor_pid(&procfs, &exe)?,
        };
        if pid.is_some() {
            if let Some(start) = self.absent.take() {
                self.last_absence = now.duration_since(start).as_secs()
            }
            if now
                .duration_since(*self.present_since.get_or_insert(now))
                .as_secs()
                >= 60
            {
                self.attempted = None;
                self.quiet_wait = None;
                self.quiet_reported = false;
                self.reboot_attempted = false
            }
        } else {
            self.present_since = None;
            let missing = now
                .duration_since(*self.absent.get_or_insert(now))
                .as_secs();
            if !self.observing
                && ready
                && missing >= 60
                && fs::read_to_string(procfs.join("uptime"))?
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse::<f64>().ok())
                    .is_some_and(|v| v > 180.)
            {
                let retry = self
                    .attempted
                    .is_some_and(|t| now.duration_since(t) >= Duration::from_secs(900));
                if (self.attempted.is_none() || retry)
                    && self.child.is_none()
                    && vendor_pid(&procfs, &exe)?.is_none()
                {
                    self.history.restarts = self.history.restarts.saturating_add(1);
                    event(&mut self.history, "restart")?;
                    self.attempted = Some(now);
                    self.child = Some(
                        Command::new(&exe)
                            .current_dir(exe.parent().unwrap())
                            .env_remove("J15_SUPERVISOR_PID")
                            .env_remove("J15_ROOT")
                            .env_remove("J15_HEALTH_FILE")
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn()?,
                    );
                } else if self
                    .attempted
                    .is_some_and(|t| now.duration_since(t).as_secs() >= 60)
                    && !self.reboot_attempted
                    && self.history.permits_reboot(seconds)
                    && self.child.is_none()
                    && vendor_pid(&procfs, &exe)?.is_none()
                {
                    let health = storage::recovery_health(root, heartbeat, wall).ok();
                    let can_recover = health
                        .as_ref()
                        .is_none_or(|h| (!h.firmware && !h.poll) || (h.docked && h.idle));
                    if !can_recover {
                        self.quiet_wait = None;
                    } else if !health.is_some_and(|h| h.quiet_safe()) {
                        if now
                            .duration_since(*self.quiet_wait.get_or_insert(now))
                            .as_secs()
                            >= 300
                            && !self.quiet_reported
                        {
                            event(&mut self.history, "quietDeferred")?;
                            self.quiet_reported = true;
                        }
                    } else {
                        self.history.reboot_times.rotate_left(1);
                        self.history.reboot_times[1] = seconds;
                        self.history.reboots = self.history.reboots.saturating_add(1);
                        self.reboot_attempted = true;
                        event(&mut self.history, "reboot")?;
                        self.report(heartbeat, pid, now)?;
                        if !Command::new(self.platform.join("sbin/reboot"))
                            .status()?
                            .success()
                        {
                            return Err("reboot request failed".into());
                        }
                    }
                }
            }
        }
        if self.last_report.is_none_or(|(old, seq, t)| {
            old != pid || seq != self.history.sequence || now.duration_since(t).as_secs() >= 10
        }) {
            self.report(heartbeat, pid, now)?
        }
        Ok(())
    }
    fn report(&mut self, heartbeat: &Path, pid: Option<u32>, now: Instant) -> Result<()> {
        let mut buf = [0u8; 128];
        let crash = open(
            self.platform.join(platform::CRASH_LOG),
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW,
            Mode::empty(),
        )
        .ok()
        .map(fs::File::from)
        .filter(|f| f.metadata().is_ok_and(|m| m.is_file()))
        .and_then(|mut f| f.read(&mut buf).ok())
        .and_then(|n| {
            buf[..n]
                .split(|b| *b == b'\n')
                .next()?
                .windows(19)
                .find(|s| {
                    s.iter().zip(b"dddd-dd-dd dd:dd:dd").all(|(a, b)| {
                        if *b == b'd' {
                            a.is_ascii_digit()
                        } else {
                            a == b
                        }
                    })
                })
        })
        .and_then(|s| std::str::from_utf8(s).ok());
        let h = &self.history;
        storage::write_json(
            &heartbeat.with_file_name("j15-vendor-guard.json"),
            &Report {
                present: pid.is_some(),
                pid,
                absence_seconds: self.absent.map_or(0, |t| now.duration_since(t).as_secs()),
                last_absence_seconds: self.last_absence,
                quarantined: h.quarantined,
                restarts: h.restarts,
                reboots: h.reboots,
                sequence: h.sequence,
                last_action: &h.last_action,
                last_crash_timestamp: crash,
            },
        )?;
        self.last_report = Some((pid, h.sequence, now));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::FileTimes;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir_in(
            std::env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| ".".into()),
        )
        .unwrap();
        for sub in [
            "userdata/logs/iot",
            "userdata/j15",
            "usr/navi",
            "proc/12/fd",
            "sbin",
            "tmp",
        ] {
            fs::create_dir_all(dir.path().join(sub)).unwrap();
        }
        fs::write(dir.path().join("proc/uptime"), "181.5 0").unwrap();
        dir
    }
    fn file(root: &Path, n: u64, bytes: &[u8]) -> PathBuf {
        let p = root.join(format!("userdata/logs/iot/proto_record_{n:014}.bak"));
        fs::write(&p, bytes).unwrap();
        fs::File::open(&p)
            .unwrap()
            .set_times(FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(n + 1)))
            .unwrap();
        p
    }
    #[test]
    fn quarantines_only_closed_stable_empty_files_and_prunes_oldest() {
        let dir = fixture();
        let root = dir.path();
        let logs = root.join("userdata/logs");
        let procfs = root.join("proc");
        let full = file(root, 50, b"synthetic");
        let held = file(root, 51, b"");
        let young = file(root, 52, b"");
        let writer = procfs.join("12/fd/7");
        symlink(&held, &writer).unwrap();
        let now = SystemTime::now();
        fs::File::open(&young)
            .unwrap()
            .set_times(FileTimes::new().set_modified(now))
            .unwrap();
        symlink(&held, logs.join("iot/proto_record_00000000000099.bak")).unwrap();
        fs::write(logs.join("iot/proto_record_unknown.bak"), []).unwrap();
        for i in 0..22 {
            file(root, i, b"");
        }
        let mut moved = 0;
        let mut expired = 0;
        assert!(
            !quarantine(&logs, &procfs, now, |e| match e {
                "quarantined" => moved += 1,
                "expired" => expired += 1,
                _ => unreachable!(),
            })
            .unwrap()
        );
        assert_eq!((moved, expired), (22, 2));
        assert_eq!(
            fs::read_dir(logs.join("iot-quarantine")).unwrap().count(),
            20
        );
        assert!(
            !logs
                .join("iot-quarantine/proto_record_00000000000000.bak")
                .exists()
        );
        assert!(young.exists());
        assert_eq!(fs::read(full).unwrap(), b"synthetic");
        fs::write(&held, b"completed").unwrap();
        fs::remove_file(writer).unwrap();
        assert!(quarantine(&logs, &procfs, now + Duration::from_secs(2), |_| {}).unwrap());
        assert_eq!(fs::read(held).unwrap(), b"completed");
        file(root, 52, b"");
        quarantine(&logs, &procfs, now + Duration::from_secs(2), |_| {}).unwrap();
        assert!(
            logs.join("iot-quarantine/proto_record_00000000000052.bak.1")
                .exists()
        );
    }

    #[test]
    fn missing_or_invalid_record_paths_preserve_pending_files() {
        let dir = fixture();
        let logs = dir.path().join("userdata/logs");
        let procfs = dir.path().join("proc");
        let inspect = || quarantine(&logs, &procfs, SystemTime::now(), |_| {});
        fs::remove_dir(logs.join("iot")).unwrap();
        assert!(inspect().unwrap());
        fs::write(logs.join("iot"), b"unexpected file").unwrap();
        assert!(inspect().is_err());
        fs::remove_file(logs.join("iot")).unwrap();
        fs::create_dir(logs.join("iot")).unwrap();
        let record = file(dir.path(), 1, b"");
        fs::write(logs.join("iot-quarantine"), []).unwrap();
        assert!(inspect().is_err());
        assert!(record.exists());
        fs::remove_file(logs.join("iot-quarantine")).unwrap();
        fs::create_dir(procfs.join("13")).unwrap(); // Process exited before fd enumeration.
        symlink("gone", procfs.join("12/fd/8")).unwrap();
        assert!(inspect().unwrap());
        assert!(!record.exists());
    }

    #[test]
    fn guard_recovers_from_inspection_errors_and_observes_an_existing_process() {
        let dir = fixture();
        let root = dir.path();
        let store = root.join("userdata/j15");
        let health = root.join("tmp/health");
        let tmp = root.join("tmp");
        let mut log = Diagnostics::new(&tmp);
        let mut guard = Guard::new(root.into());
        let now = Instant::now();
        fs::write(store.join("vendor-guard.json"), b"unfinished").unwrap();
        guard.tick(&store, &health, now, &mut log);
        assert!(guard.fault);
        guard.tick(&store, &health, now, &mut log);
        fs::remove_file(store.join("vendor-guard.json")).unwrap();
        symlink(root.join("usr/navi/iot_node"), root.join("proc/12/exe")).unwrap();
        guard.tick(&store, &health, now, &mut log);
        assert!(!guard.fault);
        guard.tick(&store, &health, now + Duration::from_secs(61), &mut log);
        assert_eq!(guard.last_report.unwrap().0, Some(12));
        assert_eq!(guard.history.restarts, 0);
    }

    #[test]
    fn quarantine_retains_foreign_entries_and_closed_nonempty_files() {
        let dir = fixture();
        let quarantine = dir.path().join("userdata/logs/iot-quarantine");
        fs::create_dir(&quarantine).unwrap();
        let named_dir = quarantine.join("proto_record_00000000000001.bak");
        fs::create_dir(&named_dir).unwrap();
        for name in [
            "other",
            "other.1",
            "proto_record_00000000000002.bak.21",
            "proto_record_00000000000003.bak",
        ] {
            fs::write(quarantine.join(name), b"keep").unwrap();
        }
        prune(&quarantine, &dir.path().join("proc"), |_| {
            panic!("unexpected expiry")
        })
        .unwrap();
        assert_eq!(fs::read_dir(quarantine).unwrap().count(), 5);
    }

    fn executable(path: &Path, text: &str) {
        fs::write(path, text).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    #[test]
    fn guard_recovers_fake_client_then_limits_reboots_across_supervisor_restarts() {
        let dir = fixture();
        let root = dir.path();
        let store = root.join("userdata/j15");
        let health = root.join("tmp/health");
        let tmp = root.join("tmp");
        let mut log = Diagnostics::new(&tmp);
        let exe = root.join("usr/navi/iot_node");
        executable(
            &exe,
            "#!/bin/sh\nulimit -c 0\nfor f in ../../userdata/logs/iot/proto_record_*.bak; do if [ -f \"$f\" ] && [ ! -s \"$f\" ]; then kill -ABRT $$; fi; done\npwd > started\n",
        );
        executable(&root.join("sbin/reboot"), "#!/bin/sh\nexit 0\n");
        fs::create_dir_all(root.join("userdata/logs/crash")).unwrap();
        fs::write(
            root.join("userdata/logs/crash/crash_iot_node.txt"),
            "time 2026-11-23 15:23:52 private-token\nother 2026-11-24 00:00:00",
        )
        .unwrap();
        file(root, 1, b"");
        assert!(
            !Command::new(&exe)
                .current_dir(exe.parent().unwrap())
                .status()
                .unwrap()
                .success()
        );
        let mut t = Instant::now();
        for cycle in 0..3 {
            let mut g = Guard::new(root.into());
            let active = serde_json::json!({"firmware":true,"poll":true,"mqtt":true,"docked":false,"idle":false,"quietUntil":u64::MAX,"dnd":false});
            storage::write_json(&health, &active).unwrap();
            g.update(&store, &health, t, &mut log).unwrap();
            g.update(&store, &health, t + Duration::from_secs(59), &mut log)
                .unwrap();
            assert!(g.child.is_none());
            fs::write(root.join("proc/uptime"), "180.0 0").unwrap();
            g.update(&store, &health, t + Duration::from_secs(60), &mut log)
                .unwrap();
            assert!(g.child.is_none());
            fs::write(root.join("proc/uptime"), "181.0 0").unwrap();
            g.update(&store, &health, t + Duration::from_secs(60), &mut log)
                .unwrap();
            assert!(g.child.as_mut().unwrap().wait().unwrap().success());
            assert_eq!(
                fs::read_to_string(exe.parent().unwrap().join("started"))
                    .unwrap()
                    .trim(),
                exe.parent().unwrap().to_str().unwrap()
            );
            g.update(&store, &health, t + Duration::from_secs(121), &mut log)
                .unwrap();
            assert_eq!(g.history.reboots, cycle.min(2));
            let mut down = active;
            down["firmware"] = false.into();
            down["poll"] = false.into();
            storage::write_json(&health, &down).unwrap();
            fs::File::open(&health)
                .unwrap()
                .set_times(FileTimes::new().set_modified(UNIX_EPOCH))
                .unwrap();
            g.update(&store, &health, t + Duration::from_secs(122), &mut log)
                .unwrap();
            assert_eq!(g.history.reboots, cycle.min(2));
            let offset = if cycle == 0 {
                let mut blocked = down.clone();
                blocked["quietUntil"] = 0.into();
                storage::write_json(&health, &blocked).unwrap();
                g.update(&store, &health, t + Duration::from_secs(422), &mut log)
                    .unwrap();
                assert_eq!(g.history.reboots, 0);
                assert_eq!(g.history.last_action, "quietDeferred");
                let seq = g.history.sequence;
                g.update(&store, &health, t + Duration::from_secs(423), &mut log)
                    .unwrap();
                assert_eq!(seq, g.history.sequence);
                302
            } else {
                0
            };
            storage::write_json(&health, &down).unwrap();
            g.update(
                &store,
                &health,
                t + Duration::from_secs(122 + offset),
                &mut log,
            )
            .unwrap();
            assert_eq!(g.history.reboots, (cycle + 1).min(2));
            assert_eq!(g.history.quarantined, 1);
            symlink(&exe, root.join("proc/12/exe")).unwrap();
            g.update(
                &store,
                &health,
                t + Duration::from_secs(125 + offset),
                &mut log,
            )
            .unwrap();
            let report: serde_json::Value =
                storage::json(&tmp.join("j15-vendor-guard.json")).unwrap();
            assert_eq!(report["pid"], 12);
            assert_eq!(report["lastCrashTimestamp"], "2026-11-23 15:23:52");
            assert!(!report.to_string().contains("private-token"));
            assert_eq!(report["lastAbsenceSeconds"], 125 + offset);
            fs::remove_file(root.join("proc/12/exe")).unwrap();
            t += Duration::from_secs(200)
        }
        let mut h = History {
            reboot_times: [100_000, 110_000],
            ..Default::default()
        };
        assert!(!h.permits_reboot(99_999));
        assert!(!h.permits_reboot(186_399));
        assert!(h.permits_reboot(186_400));
        h.reboot_times = [0, 0];
        assert!(!h.permits_reboot(0));
    }
}
