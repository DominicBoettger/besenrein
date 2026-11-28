//! The installed binary remains the boot entry throughout probation. Release-local
//! hard links and the existing fsynced ledger determine recovery after power loss.
use crate::{
    Result, fail,
    storage::{self, Lock, State, release},
    update::Manifest,
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io,
    os::unix::{fs::MetadataExt, process::CommandExt},
    path::Path,
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, SystemTime},
};

pub const PROTOCOL: u32 = 1;

#[inline]
pub(crate) fn checkpoint(_name: &str) {
    #[cfg(test)]
    if std::env::var("J15_TEST_SUPERVISOR_CUT").as_deref() == Ok(_name) {
        rustix::process::kill_process(rustix::process::getpid(), rustix::process::Signal::KILL)
            .unwrap();
    }
}

fn same(a: &Path, b: &Path) -> io::Result<bool> {
    let a = fs::metadata(a)?;
    let b = File::open(b)?.metadata()?;
    Ok((a.dev(), a.ino()) == (b.dev(), b.ino()))
}

pub fn verify_running(root: &Path, health: &Path) -> Result<()> {
    let file = File::open(health.with_file_name("j15-supervisor.pid"))?;
    let token = storage::limited(file, 80)?;
    let mut words = std::str::from_utf8(&token)?.split_whitespace();
    let pid = words
        .next()
        .ok_or("missing supervisor pid")?
        .parse::<u32>()?;
    let ticks = words
        .next()
        .ok_or("missing supervisor start ticks")?
        .parse::<u64>()?;
    if words.next().is_some()
        || storage::Running::observe(pid, 0)?.start_ticks != ticks
        || !same(
            &root.join("supervisor"),
            &Path::new("/proc").join(pid.to_string()).join("exe"),
        )?
    {
        return fail("running supervisor differs from installed image");
    }
    Ok(())
}

pub fn installed_self(root: &Path) -> Result<bool> {
    Ok(same(&root.join("supervisor"), Path::new("/proc/self/exe"))?)
}

fn link(source: &Path, destination: &Path) -> Result<()> {
    let parent = destination.parent().ok_or("missing link parent")?;
    let tmp = tempfile::tempdir_in(parent)?;
    let path = tmp.path().join("link");
    fs::hard_link(source, &path)?;
    fs::rename(path, destination)?;
    File::open(parent)?.sync_all()?;
    Ok(())
}

pub fn prepare(root: &Path, state: &State, stage: &Path, manifest: &Manifest) -> Result<()> {
    let installed = root.join("supervisor");
    if manifest.supervisor_protocol.is_some_and(|p| p < PROTOCOL) {
        return fail("supervisor protocol downgrade");
    }
    let unchanged = if manifest.supervisor_sha256.is_empty() {
        true
    } else {
        let mut hash = Sha256::new();
        io::copy(&mut File::open(&installed)?, &mut hash)?;
        hex::encode(hash.finalize()) == manifest.supervisor_sha256
    };
    if !unchanged && manifest.supervisor_protocol.is_none() {
        return fail("missing signed supervisor protocol");
    }
    link(
        &installed,
        &release(root, state.current).join("supervisor.target"),
    )?;
    checkpoint("previous-target");
    if unchanged {
        link(&installed, &stage.join("supervisor.target"))?;
    } else {
        link(&stage.join("supervisor"), &stage.join("supervisor.target"))?;
        link(&installed, &stage.join("supervisor.rollback"))?;
    }
    checkpoint("staged-target");
    Ok(())
}

pub fn changed(root: &Path, state: &State) -> bool {
    state.pending
        && release(root, state.current)
            .join("supervisor.rollback")
            .is_file()
}

// Repair the boot pathname from the committed ledger, including manual rollback.
pub fn rollback_changes_monitor(root: &Path, state: &State) -> Result<bool> {
    let Some(seq) = state.previous else {
        return Ok(false);
    };
    let previous = release(root, seq).join("supervisor.target");
    Ok(changed(root, state) || (previous.is_file() && !same(&previous, &root.join("supervisor"))?))
}

pub fn select(root: &Path, state: &State, daemon: &Lock) -> Result<()> {
    let target = release(root, state.current).join("supervisor.target");
    if !target.is_file() || changed(root, state) {
        return Ok(());
    }
    let installed = root.join("supervisor");
    if !same(&target, &installed)? {
        link(&target, &installed)?;
    }
    if !same(&target, Path::new("/proc/self/exe"))? {
        return Err(Command::new(installed)
            .arg("resume")
            .stdin(Stdio::from(daemon.0.try_clone()?))
            .exec()
            .into());
    }
    Ok(())
}

pub fn trial_lock(root: &Path) -> Result<Lock> {
    use std::os::fd::AsFd;
    if !same(Path::new("/proc/self/fd/0"), &root.join("daemon.lock"))? {
        return fail("trial requires the active daemon lock");
    }
    let file = File::from(io::stdin().as_fd().try_clone_to_owned()?);
    file.try_lock()?;
    Ok(Lock(file, true))
}

fn promote(root: &Path, dir: &Path, state: &mut State) -> Result<()> {
    link(
        &dir.join("supervisor.rollback"),
        &root.join("supervisor.previous"),
    )?;
    checkpoint("backup-linked");
    link(&dir.join("supervisor.target"), &root.join("supervisor"))?;
    checkpoint("binary-renamed");
    state.pending = false;
    storage::persist(root, state)?;
    checkpoint("accepted");
    Ok(())
}

pub fn run_trial(
    root: &Path,
    health: &Path,
    state: &State,
    daemon: &Lock,
    stop: &AtomicBool,
) -> Result<bool> {
    probation(root, health, state, daemon, stop, Duration::from_secs(300))
}

fn probation(
    root: &Path,
    health: &Path,
    state: &State,
    daemon: &Lock,
    stop: &AtomicBool,
    limit: Duration,
) -> Result<bool> {
    let dir = release(root, state.current);
    let started = dir.join("supervisor.started");
    let ready = health.with_file_name("j15-supervisor-ready.json");
    let cancel = dir.join("supervisor.cancel");
    let mut child: Option<Child> = None;
    let result = (|| -> Result<bool> {
        if started.exists()
            || cancel.exists()
            || !storage::recovery_health(root, health, SystemTime::now())?.eligible()
        {
            return Ok(false);
        }
        let protocol = storage::json::<Manifest>(&dir.join("manifest.json"))?
            .supervisor_protocol
            .ok_or("missing protocol")?;
        storage::write_atomic(&started, b"1")?;
        checkpoint("trial-started");
        match fs::remove_file(&ready) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
        let launched = Command::new(dir.join("supervisor.target"))
            .args([
                "trial",
                &state.current.to_string(),
                &std::process::id().to_string(),
            ])
            .stdin(Stdio::from(daemon.0.try_clone()?))
            .spawn()?;
        let pid = launched.id();
        child = Some(launched);
        let deadline = Instant::now() + limit;
        while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
            if cancel.exists() || child.as_mut().unwrap().try_wait()?.is_some() {
                return Ok(false);
            }
            if storage::json::<(u64, u32, u32)>(&ready).ok() == Some((state.current, pid, protocol))
                && storage::Running::confirm(health, state.current).is_ok()
                && storage::recovery_health(root, health, SystemTime::now())
                    .is_ok_and(|h| h.eligible())
            {
                let Ok(_lock) = storage::lock(root, "update.lock") else {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                };
                let mut current: State = storage::json(&root.join("state.json"))?;
                if current != *state || cancel.exists() {
                    return Ok(false);
                }
                promote(root, &dir, &mut current)?;
                return Ok(true);
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        Ok(false)
    })();
    if matches!(result, Ok(true)) {
        return Ok(true);
    }
    if let Some(mut c) = child {
        let _ = c.kill();
        let _ = c.wait();
    }
    // The service also has a kernel parent-death signal on the robot.
    let _guard = storage::wait_lock(root, "update.lock")?;
    let current: State = storage::json(&root.join("state.json"))?;
    if current == *state {
        link(&dir.join("supervisor.rollback"), &root.join("supervisor"))?;
        let rolled = state.rollback()?;
        checkpoint("binary-restored");
        storage::persist(root, &rolled)?;
        checkpoint("rolled-back");
        let status = health.with_file_name("j15-update.json");
        if let Ok(mut info) = storage::json::<serde_json::Value>(&status) {
            info["installed"] = rolled.current.into();
            info["available"] = false.into();
            storage::write_json(&status, &info)?;
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    fn manifest(digest: String, protocol: Option<u32>) -> Manifest {
        Manifest {
            sequence: 2,
            version: "test".into(),
            channel: "beta".into(),
            service_sha256: String::new(),
            supervisor_sha256: digest,
            supervisor_protocol: protocol,
            installer_sha256: String::new(),
            ui_sha256: String::new(),
        }
    }

    #[test]
    fn running_identity_requires_exact_pid_ticks_and_installed_image() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let health = root.join("health");
        let receipt = health.with_file_name("j15-supervisor.pid");
        let pid = std::process::id();
        let ticks = storage::Running::observe(pid, 0).unwrap().start_ticks;
        let installed = root.join("supervisor");
        std::os::unix::fs::symlink(std::env::current_exe().unwrap(), &installed).unwrap();
        for invalid in [
            format!("{pid} {ticks} extra"),
            format!("{pid} {}", ticks + 1),
        ] {
            fs::write(&receipt, invalid).unwrap();
            assert!(verify_running(root, &health).is_err());
        }
        fs::write(&receipt, format!("{pid} {ticks}")).unwrap();
        verify_running(root, &health).unwrap();
        fs::remove_file(&installed).unwrap();
        fs::write(installed, b"other image").unwrap();
        assert!(verify_running(root, &health).is_err());
    }

    #[test]
    fn only_changed_versioned_images_start_probation() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let state = State::new(1);
        fs::create_dir_all(release(root, 1)).unwrap();
        let stage = root.join("stage");
        fs::create_dir(&stage).unwrap();
        fs::write(root.join("supervisor"), b"one").unwrap();
        fs::write(stage.join("supervisor"), b"two").unwrap();
        let digest = |bytes: &[u8]| hex::encode(Sha256::digest(bytes));
        for record in [
            manifest(digest(b"one"), Some(0)),
            manifest(digest(b"two"), None),
        ] {
            assert!(prepare(root, &state, &stage, &record).is_err());
        }
        for record in [
            manifest(String::new(), None),
            manifest(digest(b"one"), Some(1)),
        ] {
            prepare(root, &state, &stage, &record).unwrap();
            assert!(!stage.join("supervisor.rollback").exists());
        }
        prepare(root, &state, &stage, &manifest(digest(b"two"), Some(1))).unwrap();
        assert!(same(&root.join("supervisor"), &stage.join("supervisor.rollback")).unwrap());
    }

    #[test]
    fn exited_and_unresponsive_supervisors_restore_both_components() {
        use std::os::unix::fs::PermissionsExt;
        for script in ["#!/bin/sh\nexit 1\n", "#!/bin/sh\nexec sleep 60\n"] {
            let tmp =
                tempfile::tempdir_in(std::env::current_exe().unwrap().parent().unwrap()).unwrap();
            let root = tmp.path();
            let state = State::new(1).stage(2).unwrap();
            let dir = release(root, 2);
            for seq in [1, 2] {
                fs::create_dir_all(release(root, seq)).unwrap();
                fs::write(release(root, seq).join("service"), seq.to_string()).unwrap();
            }
            fs::write(root.join("supervisor"), b"known-good").unwrap();
            link(&root.join("supervisor"), &dir.join("supervisor.rollback")).unwrap();
            fs::write(dir.join("supervisor.target"), script).unwrap();
            fs::set_permissions(
                dir.join("supervisor.target"),
                fs::Permissions::from_mode(0o700),
            )
            .unwrap();
            storage::write_json(
                &dir.join("manifest.json"),
                &manifest(String::new(), Some(1)),
            )
            .unwrap();
            storage::persist(root, &state).unwrap();
            let health = root.join("health");
            storage::write_json(
                &health,
                &storage::Health {
                    quiet_until: u64::MAX,
                    firmware: true,
                    mqtt: true,
                    poll: true,
                    idle: true,
                    docked: true,
                    dnd: false,
                },
            )
            .unwrap();
            let lock = storage::lock(root, "daemon.lock").unwrap();
            assert!(
                !probation(
                    root,
                    &health,
                    &state,
                    &lock,
                    &AtomicBool::new(false),
                    Duration::from_secs(2)
                )
                .unwrap()
            );
            assert_eq!(
                storage::json::<State>(&root.join("state.json")).unwrap(),
                state.rollback().unwrap()
            );
            assert_eq!(fs::read(root.join("supervisor")).unwrap(), b"known-good");
            assert_eq!(fs::read(root.join("current/service")).unwrap(), b"1");
            assert!(dir.join("supervisor.started").is_file());
        }
    }

    // This subprocess is killed inside the production transition functions.
    #[test]
    fn power_cut_worker() {
        let Some(path) = std::env::var_os("J15_TEST_SUPERVISOR_ROOT") else {
            return;
        };
        let root = Path::new(&path);
        let stage = root.join("staging");
        let old = State::new(1);
        let mut state = old.stage(2).unwrap();
        prepare(
            root,
            &old,
            &stage,
            &manifest(hex::encode(Sha256::digest(b"new")), Some(1)),
        )
        .unwrap();
        let dir = release(root, 2);
        crate::update::commit_release(root, &stage, &state).unwrap();
        storage::write_atomic(&dir.join("supervisor.started"), b"1").unwrap();
        checkpoint("trial-started");
        if std::env::var("J15_TEST_SUPERVISOR_CUT")
            .unwrap()
            .contains("restore")
            || std::env::var("J15_TEST_SUPERVISOR_CUT").unwrap() == "rolled-back"
        {
            let daemon = storage::lock(root, "daemon.lock").unwrap();
            run_trial(
                root,
                &root.join("health"),
                &state,
                &daemon,
                &AtomicBool::new(false),
            )
            .unwrap();
        } else {
            promote(root, &dir, &mut state).unwrap();
        }
    }

    #[test]
    fn power_cut_at_each_durable_transition_keeps_boot_and_ledger_consistent() {
        for cut in [
            "previous-target",
            "staged-target",
            "release-renamed",
            "ledger-pending",
            "trial-started",
            "backup-linked",
            "binary-renamed",
            "ledger-confirmed",
            "accepted",
            "binary-restored",
            "rolled-back",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            fs::create_dir_all(release(root, 1)).unwrap();
            fs::create_dir(root.join("staging")).unwrap();
            fs::write(root.join("supervisor"), b"old").unwrap();
            fs::write(release(root, 1).join("service"), b"service1").unwrap();
            fs::write(root.join("staging/service"), b"service2").unwrap();
            fs::write(root.join("staging/supervisor"), b"new").unwrap();
            storage::persist(root, &State::new(1)).unwrap();
            let status = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "handoff::tests::power_cut_worker"])
                .env("J15_TEST_SUPERVISOR_CUT", cut)
                .env("J15_TEST_SUPERVISOR_ROOT", root)
                .status()
                .unwrap();
            assert_eq!(status.signal(), Some(9), "{cut}");
            let raw = fs::read(root.join("supervisor")).unwrap();
            assert!(raw == b"old" || raw == b"new");
            let mut state: State = storage::json(&root.join("state.json")).unwrap();
            if changed(root, &state) {
                let daemon = storage::lock(root, "daemon.lock").unwrap();
                assert!(
                    !run_trial(
                        root,
                        &root.join("health"),
                        &state,
                        &daemon,
                        &AtomicBool::new(false)
                    )
                    .unwrap()
                );
                state = storage::json(&root.join("state.json")).unwrap();
            }
            storage::reconcile(root, &state).unwrap();
            let (seq, high, bytes) = match cut {
                "previous-target" | "staged-target" | "release-renamed" => (1, 1, b"old"),
                "accepted" | "ledger-confirmed" => (2, 2, b"new"),
                _ => (1, 2, b"old"),
            };
            assert_eq!(
                (state.current, state.high_water, state.pending),
                (seq, high, false),
                "{cut}"
            );
            assert_eq!(fs::read(root.join("supervisor")).unwrap(), bytes, "{cut}");
            assert_eq!(
                fs::read_link(root.join("current")).unwrap(),
                Path::new("releases").join(seq.to_string())
            );
        }
    }
}
