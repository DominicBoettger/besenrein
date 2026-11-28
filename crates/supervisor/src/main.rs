#![forbid(unsafe_code)]

// The single-threaded monitor uses a compact heap. The service selects its allocator separately.
#[global_allocator]
static ALLOCATOR: dlmalloc::GlobalDlmalloc = dlmalloc::GlobalDlmalloc;

mod guard;
mod handoff;
mod storage;
mod update;

use serde::Deserialize;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use storage::{State, health, json, lock, persist, reconcile, release};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn fail<T>(reason: &'static str) -> Result<T> {
    Err(reason.into())
}

fn rss_kib(path: &Path, key: &str) -> Option<u64> {
    let bytes = storage::limited(File::open(path).ok()?, 16384).ok()?;
    std::str::from_utf8(&bytes).ok()?.lines().find_map(|line| {
        line.strip_prefix(key)?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    })
}

fn memory_log(root: &Path, proc_root: &Path) -> Result<()> {
    let mut top = Vec::with_capacity(6);
    for entry in fs::read_dir(proc_root)?.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        if let Some(kib) = rss_kib(&entry.path().join("status"), "VmRSS:") {
            top.push((kib, pid));
            top.sort_unstable_by(|a, b| b.cmp(a));
            top.truncate(5);
        }
    }
    let top: Vec<_> = top
        .into_iter()
        .map(|(kib, pid)| {
            let name = File::open(proc_root.join(pid.to_string()).join("comm"))
                .ok()
                .and_then(|file| storage::limited(file, 64).ok())
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .map(|text| {
                    text.trim()
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
                        .take(32)
                        .collect::<String>()
                })
                .unwrap_or_default();
            (kib, pid, name)
        })
        .collect();
    let available = rss_kib(&proc_root.join("meminfo"), "MemAvailable:");
    let path = root.join("memory.log");
    if path.metadata().is_ok_and(|m| m.len() >= 64 * 1024) {
        fs::rename(&path, root.join("memory.previous.log"))?;
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let mut out = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(
        out,
        "{now} available_kib={available:?} top_rss_kib_pid_name={top:?}"
    )?;
    Ok(())
}

struct Diagnostics<'a> {
    directory: &'a Path,
    file: Option<File>,
}

impl<'a> Diagnostics<'a> {
    fn new(directory: &'a Path) -> Self {
        Self {
            directory,
            file: None,
        }
    }

    fn log(&mut self, message: &'static str) {
        if self
            .file
            .as_ref()
            .and_then(|f| f.metadata().ok())
            .is_none_or(|m| m.len() >= 32 * 1024)
        {
            let path = self.directory.join("j15-supervisor.log");
            // Rename the directory entry and append only through our private file descriptor.
            // This also handles a symlink left at a predictable tmpfs pathname.
            match fs::rename(&path, self.directory.join("j15-supervisor.previous.log")) {
                Ok(()) => (),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(_) => return,
            }
            self.file = tempfile::NamedTempFile::new_in(self.directory)
                .ok()
                .and_then(|f| f.persist(path).ok());
        }
        if let Some(out) = &mut self.file {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let _ = writeln!(out, "{now} {message}");
        }
    }
}

#[derive(Default)]
struct Process(Option<Child>);
impl Process {
    fn stop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    fn running(&mut self) -> Result<bool> {
        if let Some(child) = &mut self.0 {
            if child.try_wait()?.is_none() {
                return Ok(true);
            }
            self.0 = None;
        }
        Ok(false)
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Deserialize)]
struct Feed {
    source: String,
    channel: String,
}

fn backoff(failures: u32) -> Duration {
    Duration::from_secs((1u64 << failures.saturating_sub(1).min(6)).min(60))
}
fn mutate_current(root: &Path, update_status: &Path, expected: u64, accept: bool) -> Result<()> {
    let _guard = lock(root, "update.lock")?;
    mutate_locked(root, update_status, expected, accept)
}

fn mutate_locked(root: &Path, update_status: &Path, expected: u64, accept: bool) -> Result<()> {
    let mut state: State = json(&root.join("state.json"))?;
    if state.current != expected {
        return fail("active release changed");
    }
    if accept {
        state.pending = false;
    } else {
        state = state.rollback()?;
    }
    persist(root, &state)?;
    clean_releases(root, &state)?;
    if let Ok(mut report) = json::<serde_json::Value>(update_status)
        && report["installed"].as_u64() != Some(state.current)
    {
        report["installed"] = state.current.into();
        report["available"] = report["sequence"]
            .as_u64()
            .is_some_and(|s| s > state.high_water)
            .into();
        storage::write_json(update_status, &report)?;
    }
    Ok(())
}

fn clean_releases(root: &Path, state: &State) -> Result<()> {
    for entry in fs::read_dir(root.join("releases"))? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if entry.file_type()?.is_dir()
            && (name.starts_with(".tmp")
                || name
                    .parse::<u64>()
                    .is_ok_and(|seq| seq != state.current && Some(seq) != state.previous))
        {
            fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

fn probation_result(pending: bool, live: bool, elapsed: Duration) -> Option<bool> {
    if pending && (live || elapsed >= Duration::from_secs(300)) {
        Some(live)
    } else {
        None
    }
}

enum Start {
    Boot,
    Resume,
    Trial(u64, u32),
    Bootstrap(u32),
}
fn monitor(root: &Path, heartbeat: &Path, mode: Start) -> Result<()> {
    let stop = Arc::new(AtomicBool::new(false));
    for sig in [signal_hook::consts::SIGTERM, signal_hook::consts::SIGINT] {
        signal_hook::flag::register(sig, Arc::clone(&stop))?;
    }
    monitor_session(
        root,
        heartbeat,
        &stop,
        Instant::now,
        || std::thread::sleep(Duration::from_secs(1)),
        mode,
    )
}

#[cfg(test)]
fn monitor_with(
    root: &Path,
    heartbeat: &Path,
    stop: &AtomicBool,
    now: impl Fn() -> Instant,
    mut next_tick: impl FnMut(),
) -> Result<()> {
    monitor_session(root, heartbeat, stop, now, &mut next_tick, Start::Boot)
}

fn monitor_session(
    root: &Path,
    heartbeat: &Path,
    stop: &AtomicBool,
    now: impl Fn() -> Instant,
    mut next_tick: impl FnMut(),
    mode: Start,
) -> Result<()> {
    let (daemon, mut trial, mut bootstrap) = match mode {
        Start::Trial(seq, parent) => (handoff::trial_lock(root)?, Some((seq, parent)), None),
        Start::Resume => (handoff::trial_lock(root)?, None, None),
        Start::Bootstrap(parent) => (lock(root, "daemon.lock")?, None, Some(parent)),
        Start::Boot => (lock(root, "daemon.lock")?, None, None),
    };
    let tmp = heartbeat
        .parent()
        .ok_or("health path requires parent directory")?;
    let identity = storage::Running::observe(std::process::id(), 0)?;
    storage::write_atomic(
        &tmp.join("j15-supervisor.pid"),
        format!("{} {}\n", identity.pid, identity.start_ticks).as_bytes(),
    )?;
    let mut diagnostics = Diagnostics::new(tmp);
    let mut vendor_guard = root
        .parent()
        .and_then(Path::parent)
        .filter(|base| {
            base.is_absolute()
                && base.join("userdata/j15") == root
                && base.join(besenrein_firmware::platform::CLIENT).is_file()
        })
        .map(|base| guard::Guard::new(base.to_owned()));
    let mut child = Process::default();
    let mut updater = Process::default();
    let mut active = None;
    let mut failures = 0;
    let mut epoch = now();
    let mut next_start = epoch;
    let mut next_sample = epoch;
    let mut next_check = epoch;
    let mut launched = epoch;
    while !stop.load(Ordering::Relaxed) {
        let state: State = json(&root.join("state.json"))?;
        let now = now();
        if let Some(parent) = bootstrap {
            if handoff::installed_self(root)? {
                bootstrap = None;
            } else if rustix::process::getppid().map(|p| p.as_raw_nonzero().get() as u32)
                != Some(parent)
            {
                child.stop();
                return Err(std::os::unix::process::CommandExt::exec(
                    Command::new(root.join("supervisor")).arg("run"),
                )
                .into());
            }
        }
        if let Some((seq, parent)) = trial {
            if seq != state.current || !state.pending {
                trial = None;
            } else if rustix::process::getppid().map(|p| p.as_raw_nonzero().get() as u32)
                != Some(parent)
            {
                // Coordinator disappeared during probation. Return to the known-good ledger.
                child.stop();
                mutate_current(root, &tmp.join("j15-update.json"), seq, false)?;
                handoff::select(root, &json(&root.join("state.json"))?, &daemon)?;
                return Ok(());
            }
        }
        if active != Some(state.current) {
            child.stop();
            // A ctl process may have committed state immediately before this iteration.
            if bootstrap.is_some() {
                if state.pending {
                    return fail("bootstrap requires a confirmed release");
                }
            } else if let Ok(_guard) = lock(root, "update.lock") {
                let latest: State = json(&root.join("state.json"))?;
                if latest.current != state.current {
                    continue;
                }
                reconcile(root, &state)?;
                if trial.is_none() {
                    handoff::select(root, &state, &daemon)?;
                }
                clean_releases(root, &state)?;
            } else {
                next_tick();
                continue;
            }
            if trial.is_none() && handoff::changed(root, &state) {
                if handoff::run_trial(root, heartbeat, &state, &daemon, stop)? {
                    return Ok(());
                }
                storage::write_atomic(
                    &tmp.join("j15-supervisor.pid"),
                    format!("{} {}\n", identity.pid, identity.start_ticks).as_bytes(),
                )?;
                diagnostics.log("Supervisor trial rolled back");
                active = None;
                continue;
            }
            active = Some(state.current);
            epoch = now;
            next_start = now;
            failures = 0;
        }
        if let Some(guard) = &mut vendor_guard {
            guard.observing = trial.is_some() || bootstrap.is_some();
            guard.tick(root, heartbeat, now, &mut diagnostics);
        }
        let had_child = child.0.is_some();
        let running = child.running()?;
        let live = running && health(heartbeat, SystemTime::now()).is_ok_and(|h| h.live());
        if trial.is_some() || bootstrap.is_some() {
            let receipt = tmp.join("j15-supervisor-ready.json");
            if live && vendor_guard.as_ref().is_some_and(guard::Guard::confirmed) {
                storage::write_json(
                    &receipt,
                    &(state.current, std::process::id(), handoff::PROTOCOL),
                )?;
            } else if receipt.exists() {
                fs::remove_file(receipt)?;
            }
        }
        if trial.is_none()
            && let Some(accept) = probation_result(state.pending, live, now.duration_since(epoch))
            && mutate_current(root, &tmp.join("j15-update.json"), state.current, accept).is_ok()
        {
            diagnostics.log(if accept {
                "Candidate accepted"
            } else {
                "Candidate rolled back after health timeout"
            });
            continue;
        }
        if running {
            if live && now.duration_since(launched) >= Duration::from_secs(60) {
                failures = 0;
            }
            if child
                .0
                .as_ref()
                .and_then(|c| {
                    rss_kib(
                        &Path::new("/proc").join(c.id().to_string()).join("status"),
                        "VmRSS:",
                    )
                })
                .is_some_and(|n| n * 1024 > 25_000_000)
            {
                diagnostics.log("Service exceeded resident memory limit");
                child.stop();
                failures += 1;
                next_start = now + backoff(failures);
            }
        } else if had_child {
            diagnostics.log("Service exited");
            failures += 1;
            next_start = now + backoff(failures);
        } else if now >= next_start {
            // A late reporter from a former process cannot qualify the new release.
            match fs::remove_file(heartbeat) {
                Ok(()) => (),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.into()),
            }
            match Command::new(release(root, state.current).join("service"))
                .env("J15_ROOT", root)
                .env("J15_HEALTH_FILE", heartbeat)
                .env("J15_SUPERVISOR_PID", std::process::id().to_string())
                // Release idle allocator pages after bursts of firmware map traffic.
                .env("MIMALLOC_PURGE_DELAY", "0")
                .env("MIMALLOC_PAGE_FULL_RETAIN", "0")
                .stdin(Stdio::null())
                .spawn()
            {
                Ok(c) => {
                    diagnostics.log("Service started");
                    if let Ok(identity) = storage::Running::observe(c.id(), state.current) {
                        let _ = storage::write_json(&tmp.join("j15-running.json"), &identity);
                    }
                    let _ = fs::write(format!("/proc/{}/oom_score_adj", c.id()), "666");
                    child.0 = Some(c);
                    launched = now;
                }
                Err(_) => {
                    diagnostics.log("Could not launch service");
                    failures += 1;
                    next_start = now + backoff(failures);
                }
            }
        }
        if now >= next_sample {
            let _ = memory_log(root, Path::new("/proc"));
            next_sample = now + Duration::from_secs(300);
        }
        if trial.is_none()
            && bootstrap.is_none()
            && now >= next_check
            && !updater.running()?
            && live
        {
            if let Ok(feed) = json::<Feed>(&root.join("feed.json")) {
                updater.0 = Some(
                    Command::new(std::env::current_exe()?)
                        .args(["ctl", "update", &feed.source, &feed.channel])
                        .stdin(Stdio::null())
                        .spawn()?,
                );
            }
            next_check = now + Duration::from_secs(6 * 3600);
        }
        next_tick();
    }
    Ok(())
}

fn run() -> Result<()> {
    let root =
        PathBuf::from(std::env::var_os("J15_ROOT").unwrap_or_else(|| "/userdata/j15".into()));
    let heartbeat = PathBuf::from(
        std::env::var_os("J15_HEALTH_FILE").unwrap_or_else(|| "/tmp/j15-health.json".into()),
    );
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if std::env::args_os()
        .next()
        .and_then(|s| PathBuf::from(s).file_name().map(|s| s == "ctl"))
        .unwrap_or(false)
    {
        args.insert(0, "ctl".to_string());
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["install-lock", dir, script, action, prefix, stage] => {
            let guard = File::open(dir)?;
            guard
                .try_lock()
                .map_err(|_| "another installer is active")?;
            let status = Command::new("sh")
                .args([script, "--target", action, prefix, stage])
                .env("J15_INSTALL_LOCKED", "1")
                .status()?;
            if !status.success() {
                return fail("installation operation failed");
            }
            Ok(())
        }
        ["prepare", dir] => update::unpack_ui(Path::new(dir)),
        ["ctl", "key"] => {
            println!("{}", hex::encode(update::key()?));
            Ok(())
        }
        ["initialize", seq] => {
            let seq = seq.parse::<u64>()?;
            if seq == 0 || root.join("state.json").exists() {
                return fail("already initialized or zero sequence");
            }
            persist(&root, &State::new(seq))
        }
        ["bootstrap-lock", script, source, digest, sequence] => {
            let _lock = lock(&root, "update.lock")?;
            if !Command::new("sh")
                .args([script, "--locked", source, digest, sequence])
                .status()?
                .success()
            {
                return fail("bootstrap failed");
            }
            Ok(())
        }
        ["bootstrap-ready", pid, sequence] => {
            let state: State = json(&root.join("state.json"))?;
            let record: (u64, u32, u32) =
                json(&heartbeat.with_file_name("j15-supervisor-ready.json"))?;
            if record != (state.current, pid.parse()?, handoff::PROTOCOL)
                || state.high_water >= sequence.parse()?
            {
                return fail("bootstrap health unavailable");
            }
            Ok(())
        }
        ["bootstrap-monitor", parent] => {
            monitor(&root, &heartbeat, Start::Bootstrap(parent.parse()?))
        }
        ["ctl", "eligible", sequence] => {
            let state: State = json(&root.join("state.json"))?;
            storage::Running::confirm(&heartbeat, state.current)?;
            if state.high_water >= sequence.parse()?
                || state.pending
                || !storage::recovery_health(&root, &heartbeat, SystemTime::now())?.eligible()
            {
                return fail("update safety conditions unavailable");
            }
            Ok(())
        }
        ["ctl", "protocol"] => {
            println!("{}", handoff::PROTOCOL);
            Ok(())
        }
        ["trial", seq, parent] => monitor(
            &root,
            &heartbeat,
            Start::Trial(seq.parse()?, parent.parse()?),
        ),
        ["resume"] => monitor(&root, &heartbeat, Start::Resume),
        ["run"] | [] => monitor(&root, &heartbeat, Start::Boot),
        ["ctl", "status"] | ["ctl", "doctor"] => {
            let state: State = json(&root.join("state.json"))?;
            let running = storage::Running::confirm(&heartbeat, state.current).ok();
            let report = running
                .as_ref()
                .and_then(|_| health(&heartbeat, SystemTime::now()).ok());
            let manifest =
                json::<update::Manifest>(&release(&root, state.current).join("manifest.json")).ok();
            let tmp = heartbeat
                .parent()
                .ok_or("health path requires a parent directory")?;
            let pid = running.map(|r| r.pid);
            let rss = pid.and_then(|p| {
                rss_kib(
                    &Path::new("/proc").join(p.to_string()).join("status"),
                    "VmRSS:",
                )
            });
            let mut output = serde_json::json!({"sequence":state.current,"version":manifest.map(|m|m.version),"previous":state.previous,"pending":state.pending,"health":report,"service_rss_kib":rss,"memory_available_kib":rss_kib(Path::new("/proc/meminfo"),"MemAvailable:"),"update":json::<serde_json::Value>(&tmp.join("j15-update.json")).ok(),"utc_seconds":SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs()});
            if args.as_slice() == ["ctl", "doctor"] {
                output["storage"] = Command::new("df")
                    .arg("-Pk")
                    .arg(&root)
                    .output()
                    .ok()
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                    .into();
                output["update_feed_https"] = json::<Feed>(&root.join("feed.json"))
                    .ok()
                    .filter(|f| f.source.starts_with("https://"))
                    .map(|f| update::stream(&f.source).is_ok())
                    .into();
            }
            println!("{output}");
            if report.is_some_and(|h| h.live()) {
                Ok(())
            } else {
                fail("firmware, polling or broker health unavailable")
            }
        }
        ["ctl", "rollback"] => {
            update::validate_boot_hook(&root)?;
            let _lock = lock(&root, "update.lock")?;
            let state: State = json(&root.join("state.json"))?;
            if handoff::rollback_changes_monitor(&root, &state)?
                && !storage::recovery_health(&root, &heartbeat, SystemTime::now())?.eligible()
            {
                return fail("manual supervisor rollback requires update-safe health");
            }
            if handoff::changed(&root, &state) {
                return storage::write_atomic(
                    &release(&root, state.current).join("supervisor.cancel"),
                    b"1",
                );
            }
            mutate_locked(
                &root,
                &heartbeat.with_file_name("j15-update.json"),
                state.current,
                false,
            )
        }
        ["ctl", "update", source] => update::install(&root, &heartbeat, source, "stable"),
        ["ctl", "update", source, channel] => update::install(&root, &heartbeat, source, channel),
        _ => fail(
            "usage: supervisor run | ctl status | ctl doctor | ctl update SOURCE [stable|beta] | ctl rollback",
        ),
    }
}

fn main() {
    if let Err(err) = run() {
        eprintln!("Supervisor: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests;
