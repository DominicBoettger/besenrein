use super::*;
use crate::storage::State;
use std::io::Cursor;

fn files(root: &Path, seq: u64) {
    let dir = release(root, seq);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("service"), "binary").unwrap();
}

#[test]
fn releases_recover_on_both_sides_of_atomic_commit() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let first = State::new(1);
    files(root, 1);
    files(root, 2);
    persist(root, &first).unwrap();
    let second = first.stage(2).unwrap();
    assert!(second.pending);
    assert!(second.stage(3).is_err());
    reconcile(root, &first).unwrap();
    assert_eq!(
        fs::read_link(root.join("current")).unwrap(),
        Path::new("releases/1")
    );
    storage::write_json(&root.join("state.json"), &second).unwrap();
    reconcile(root, &json(&root.join("state.json")).unwrap()).unwrap();
    assert_eq!(
        fs::read_link(root.join("previous")).unwrap(),
        Path::new("releases/1")
    );
    assert_eq!(
        fs::read_link(root.join("current")).unwrap(),
        Path::new("releases/2")
    );
    mutate_current(root, &root.join("j15-update.json"), 2, false).unwrap();
    let rolled: State = json(&root.join("state.json")).unwrap();
    assert_eq!(rolled.current, 1);
    assert!(rolled.stage(2).is_err());
    assert!(rolled.stage(3).is_ok());
    assert!(rolled.rollback().is_err());
    assert!(!release(root, 2).exists());
    assert!(mutate_current(root, &root.join("j15-update.json"), 9, true).is_err());
}

#[test]
fn health_requires_fresh_complete_positive_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("health");
    let mut h = storage::Health {
        quiet_until: u64::MAX,
        firmware: true,
        mqtt: true,
        poll: true,
        idle: true,
        docked: true,
        dnd: false,
    };
    storage::write_json(&path, &h).unwrap();
    let time = fs::metadata(&path).unwrap().modified().unwrap();
    assert!(
        health(&path, time + Duration::from_secs(30))
            .unwrap()
            .eligible()
    );
    assert!(health(&path, time + Duration::from_secs(31)).is_err());
    assert!(health(&path, time - Duration::from_secs(1)).is_err());
    h.quiet_until = 0;
    assert!(!h.eligible());
    h.quiet_until = u64::MAX;
    storage::write_json(
        &dir.path().join("quiet-volume.json"),
        &serde_json::json!({}),
    )
    .unwrap();
    fs::File::open(dir.path().join("quiet-volume.json"))
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(time + Duration::from_secs(1)))
        .unwrap();
    assert!(
        !storage::recovery_health(dir.path(), &path, time)
            .unwrap()
            .eligible()
    );
    h.dnd = true;
    assert!(!h.eligible());
    h.dnd = false;
    h.idle = false;
    assert!(!h.eligible());
    h.idle = true;
    h.docked = false;
    assert!(!h.eligible());
    h.docked = true;
    h.poll = false;
    assert!(!h.live());
    fs::write(&path, [b' '; 1025]).unwrap();
    assert!(health(&path, SystemTime::now()).is_err());
}

#[test]
fn restart_policy_and_candidate_deadline_use_elapsed_time() {
    assert_eq!(backoff(0).as_secs(), 1);
    assert_eq!(backoff(6).as_secs(), 32);
    assert_eq!(backoff(u32::MAX).as_secs(), 60);
    assert_eq!(probation_result(false, false, Duration::MAX), None);
    assert_eq!(
        probation_result(true, false, Duration::from_secs(299)),
        None
    );
    assert_eq!(
        probation_result(true, false, Duration::from_secs(300)),
        Some(false)
    );
    assert_eq!(probation_result(true, true, Duration::ZERO), Some(true));
}

#[test]
fn simultaneous_updates_cannot_modify_selection() {
    let dir = tempfile::tempdir().unwrap();
    let guard = lock(dir.path(), "update.lock").unwrap();
    assert!(lock(dir.path(), "update.lock").is_err());
    drop(guard);
    assert!(lock(dir.path(), "update.lock").is_ok());
}

#[test]
fn memory_logger_rotates_and_keeps_top_five_processes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("meminfo"), "MemAvailable: 123 kB\n").unwrap();
    for i in 1..=6 {
        let pid = root.join(i.to_string());
        fs::create_dir(&pid).unwrap();
        fs::write(pid.join("comm"), format!("proc-{i}")).unwrap();
        fs::write(pid.join("status"), format!("VmRSS: {} kB\n", i * 10)).unwrap();
    }
    fs::write(root.join("memory.log"), vec![0; 65536]).unwrap();
    memory_log(root, root).unwrap();
    let log = fs::read_to_string(root.join("memory.log")).unwrap();
    assert!(log.contains("Some(123)"));
    assert!(log.contains("(60, 6, \"proc-6\")"));
    assert!(!log.contains("(10, 1, \"proc-1\")"));
    assert_eq!(
        fs::metadata(root.join("memory.previous.log"))
            .unwrap()
            .len(),
        65536
    );
}

fn archive(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut tar = tar::Builder::new(Vec::new());
    for &(name, data) in members {
        let mut header = tar::Header::new_ustar();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append_data(&mut header, name, Cursor::new(data))
            .unwrap();
    }
    tar.into_inner().unwrap()
}

// Public verification vectors for synthetic manifests. Hosted tests do not sign releases.
fn manifest_vector(name: &str) -> Vec<u8> {
    let vectors: std::collections::BTreeMap<String, String> =
        serde_json::from_str(include_str!("../tests/manifest-vectors.json")).unwrap();
    hex::decode(&vectors[name]).unwrap()
}

#[test]
fn release_verification_requires_registered_key_channel_digest_and_members() {
    use sha2::{Digest, Sha256};
    let key = manifest_vector("public_key");
    let ui = archive(&[("index.html", b"hello"), ("static/main.js", b"app")]);
    let bin = b"test artifact";
    let digest = hex::encode(Sha256::digest(bin));
    let doc = serde_json::to_vec(&update::Manifest {
        sequence: 2,
        version: "0.2.0".into(),
        channel: "stable".into(),
        service_sha256: digest.clone(),
        supervisor_protocol: None,
        supervisor_sha256: digest.clone(),
        installer_sha256: digest,
        ui_sha256: hex::encode(Sha256::digest(&ui)),
    })
    .unwrap();
    let sig = manifest_vector("release");
    let members = [
        ("manifest.json", doc.as_slice()),
        ("manifest.sig", sig.as_ref()),
        ("service", bin.as_slice()),
        ("supervisor", bin),
        ("install.sh", bin),
        ("ui.tar", ui.as_slice()),
    ];
    let decode = |members: &[(&str, &[u8])], key: &[u8], channel: &str, allow: bool| {
        let dir = tempfile::tempdir().unwrap();
        let report = update::unpack(
            Cursor::new(archive(members)),
            dir.path(),
            key,
            channel,
            |_| if allow { Ok(()) } else { fail("rejected") },
        );
        if report.is_ok() {
            assert_eq!(
                fs::read(dir.path().join("ui/static/main.js")).unwrap(),
                b"app"
            );
        }
        report.is_ok()
    };
    let pubkey = key.as_slice();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("supervisor"), bin).unwrap();
    files(root, 1);
    files(root, 2);
    persist(root, &State::new(1)).unwrap();
    let healthy = storage::Health {
        quiet_until: u64::MAX,
        firmware: true,
        mqtt: true,
        poll: true,
        docked: true,
        idle: true,
        dnd: false,
    };
    let report_path = root.join("health");
    let tar = root.join("signed.tar");
    fs::write(&tar, archive(&members)).unwrap();
    storage::write_json(
        &root.join("j15-running.json"),
        &storage::Running::observe(std::process::id(), 1).unwrap(),
    )
    .unwrap();
    let apply =
        || update::install_signed(root, &report_path, tar.to_str().unwrap(), "stable", pubkey);
    assert!(apply().is_err());
    let mut quiet = healthy.clone();
    quiet.dnd = true;
    storage::write_json(&report_path, &quiet).unwrap();
    assert!(apply().is_err());
    storage::write_json(&report_path, &healthy).unwrap();
    apply().unwrap();
    let candidate: State = json(&root.join("state.json")).unwrap();
    assert!(candidate.pending);
    assert_eq!(candidate.current, 2);
    assert!(apply().is_err());
    mutate_current(root, &root.join("j15-update.json"), 2, true).unwrap();
    assert!(apply().is_err());
    mutate_current(root, &root.join("j15-update.json"), 2, false).unwrap();
    assert!(!release(root, 2).exists());
    assert!(decode(&members, pubkey, "stable", true));
    assert!(!decode(&members, pubkey, "beta", true));
    assert!(!decode(&members, pubkey, "stable", false));
    assert!(!decode(&members, &[0; 32], "stable", true));
    for idx in 0..members.len() {
        let mut damaged = members;
        damaged[idx].1 = b"changed";
        assert!(!decode(&damaged, pubkey, "stable", true));
    }
    assert!(!decode(&members[..5], pubkey, "stable", true));
    let mut extra = members.to_vec();
    extra.push(("extra", bin));
    assert!(!decode(&extra, pubkey, "stable", true));
}

#[test]
fn ui_extraction_refuses_symlinks_and_missing_entry_point() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut stream = tar::Builder::new(File::create(root.join("ui.tar")).unwrap());
    let mut header = tar::Header::new_ustar();
    header.set_entry_type(tar::EntryType::Symlink);
    header.set_size(0);
    stream
        .append_link(&mut header, "index.html", "/tmp/elsewhere")
        .unwrap();
    stream.finish().unwrap();
    assert!(update::unpack_ui(root).is_err());
    let other = tempfile::tempdir().unwrap();
    fs::write(other.path().join("ui.tar"), archive(&[("wrong", b"")])).unwrap();
    assert!(update::unpack_ui(other.path()).is_err());
}

#[test]
fn monitored_trial_accepts_fresh_state_and_rolls_back_when_firmware_stays_silent() {
    use std::cell::Cell;
    use std::os::unix::fs::PermissionsExt;
    for healthy in [true, false] {
        let dir = tempfile::tempdir_in(
            std::env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| ".".into()),
        )
        .unwrap();
        let root = dir.path();
        let heartbeat = root.join("health");
        files(root, 1);
        files(root, 2);
        // Blocking FIFO open keeps the test child available until the monitor stops it.
        let fifo = root.join("pipe");
        assert!(
            Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        for version in [1, 2] {
            let file = release(root, version).join("service");
            fs::write(&file, "#!/bin/sh\nread -r input < \"$J15_ROOT/pipe\"\n").unwrap();
            fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
        }
        persist(root, &State::new(1).stage(2).unwrap()).unwrap();
        let base = Instant::now();
        let seconds = Cell::new(0);
        let stop = AtomicBool::new(false);
        monitor_with(
            root,
            &heartbeat,
            &stop,
            || base + Duration::from_secs(seconds.get()),
            || {
                if seconds.get() == 0 && healthy {
                    storage::write_json(
                        &heartbeat,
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
                }
                // Jump past the probation deadline on the second call, without wall-clock delays.
                seconds.set(seconds.get() + 301);
                if seconds.get() >= 602 {
                    stop.store(true, Ordering::Relaxed);
                }
            },
        )
        .unwrap();
        let result: State = json(&root.join("state.json")).unwrap();
        assert_eq!(result.current, if healthy { 2 } else { 1 });
        assert!(!result.pending);
        assert_eq!(result.high_water, 2);
    }
}

#[test]
fn https_update_stream_uses_the_configured_device_ca_bundle() {
    use std::io::{BufRead, BufReader, Read};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let run_openssl = |args: &[&str]| {
        assert!(
            Command::new("openssl")
                .args(args)
                .current_dir(root)
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success()
        );
    };
    run_openssl(&[
        "req",
        "-new",
        "-x509",
        "-newkey",
        "ec",
        "-pkeyopt",
        "ec_paramgen_curve:prime256v1",
        "-nodes",
        "-subj",
        "/CN=Test CA",
        "-days",
        "1",
        "-keyout",
        "ca.key",
        "-out",
        "ca.crt",
    ]);
    run_openssl(&[
        "req",
        "-new",
        "-newkey",
        "ec",
        "-pkeyopt",
        "ec_paramgen_curve:prime256v1",
        "-nodes",
        "-subj",
        "/CN=localhost",
        "-keyout",
        "server.key",
        "-out",
        "server.csr",
    ]);
    fs::write(
        root.join("ext"),
        "subjectAltName=IP:127.0.0.1\nbasicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\n",
    )
    .unwrap();
    run_openssl(&[
        "x509",
        "-req",
        "-in",
        "server.csr",
        "-CA",
        "ca.crt",
        "-CAkey",
        "ca.key",
        "-CAcreateserial",
        "-days",
        "1",
        "-extfile",
        "ext",
        "-out",
        "server.crt",
    ]);
    let listener = r#"
import socket,ssl
ctx=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain('server.crt','server.key')
with socket.socket() as listener:
    listener.bind(('127.0.0.1',0));listener.listen();print(listener.getsockname()[1],flush=True)
    conn,_=listener.accept()
    with ctx.wrap_socket(conn,server_side=True) as sock:
        sock.recv(4096);sock.sendall(b'HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK')
"#;
    let mut proc = Process(Some(
        Command::new("python3")
            .args(["-c", listener])
            .current_dir(root)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    ));
    let mut port = String::new();
    BufReader::new(proc.0.as_mut().unwrap().stdout.take().unwrap())
        .read_line(&mut port)
        .unwrap();
    let url = format!("https://127.0.0.1:{}/release", port.trim());
    let mut body = String::new();
    update::stream_with_ca(&url, &root.join("ca.crt"))
        .unwrap()
        .read_to_string(&mut body)
        .unwrap();
    assert_eq!(body, "OK");
    assert!(update::stream_with_ca(&url, &root.join("ext")).is_err());
    assert!(update::stream("http://127.0.0.1").is_err());
}

#[test]
fn activation_refuses_missing_binary_or_blocked_link() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert!(reconcile(root, &State::new(77)).is_err());
    files(root, 77);
    fs::create_dir(root.join("previous")).unwrap();
    assert!(reconcile(root, &State::new(77)).is_err());
    assert_eq!(
        fs::read_link(root.join("current")).unwrap(),
        Path::new("releases/77")
    );
}

#[test]
fn transitions_to_unavailable_gate_both_polling_and_updates() {
    for (firmware, mqtt, poll) in [
        (false, true, true),
        (true, false, true),
        (true, true, false),
    ] {
        let h = storage::Health {
            quiet_until: u64::MAX,
            firmware,
            mqtt,
            poll,
            idle: true,
            docked: true,
            dnd: false,
        };
        assert!(!h.live());
        assert!(!h.eligible());
    }
}

#[test]
fn signed_bad_versions_and_malformed_archive_metadata_are_rejected() {
    let key = manifest_vector("public_key");
    let validate = |bytes, channel| {
        let dir = tempfile::tempdir().unwrap();
        update::unpack(Cursor::new(bytes), dir.path(), &key, channel, |_| Ok(())).is_err()
    };
    let overlong = "&".repeat(65);
    for (case, seq, version, expected_channel) in [
        ("zero_sequence", 0, "1", "stable"),
        ("empty_version", 1, "", "stable"),
        ("long_version", 1, overlong.as_str(), "stable"),
        ("wrong_channel", 1, "1", "preview"),
    ] {
        let doc = serde_json::to_vec(&update::Manifest {
            sequence: seq,
            version: version.into(),
            channel: "stable".into(),
            service_sha256: String::new(),
            supervisor_protocol: None,
            supervisor_sha256: String::new(),
            installer_sha256: String::new(),
            ui_sha256: String::new(),
        })
        .unwrap();
        let sig = manifest_vector(case);
        // Confirm the signature so a stale fixture cannot satisfy a rejection case.
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &key)
            .verify(&doc, &sig)
            .unwrap();
        assert!(validate(
            archive(&[("manifest.json", &doc), ("manifest.sig", sig.as_ref())]),
            expected_channel
        ));
    }
    assert!(validate(archive(&[("wrong", &[])]), "stable"));
    assert!(validate(
        archive(&[("manifest.json", &[0; 4097])]),
        "stable"
    ));
    let mut tar = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_ustar();
    header.set_entry_type(tar::EntryType::Symlink);
    header.set_size(0);
    tar.append_link(&mut header, "manifest.json", "other")
        .unwrap();
    assert!(validate(tar.into_inner().unwrap(), "stable"));
}

fn await_observation<T>(mut observation: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(value) = observation() {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "worker observation deadline exceeded"
        );
        std::thread::yield_now();
    }
}

#[test]
fn high_rss_child_is_stopped_and_respawned_with_backoff() {
    use std::cell::Cell;
    use std::os::unix::fs::PermissionsExt;
    let dir =
        tempfile::tempdir_in(std::env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| ".".into()))
            .unwrap();
    let root = dir.path();
    files(root, 1);
    let child = release(root, 1).join("service");
    fs::write(
        &child,
        r#"#!/usr/bin/python3
import os, pathlib
allocation=bytearray(32000000)
root=pathlib.Path(os.environ['J15_ROOT'])
(root/'ready').write_text(str(os.getpid()))
with (root/'pipe').open() as stream: stream.read()
"#,
    )
    .unwrap();
    fs::set_permissions(&child, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(root.join("pipe"))
            .status()
            .unwrap()
            .success()
    );
    persist(root, &State::new(1)).unwrap();
    let ticks = Cell::new(0);
    let base = Instant::now();
    let stop = AtomicBool::new(false);
    let first = Cell::new(0u32);
    monitor_with(
        root,
        &root.join("health"),
        &stop,
        || base + Duration::from_secs(ticks.get()),
        || {
            match ticks.get() {
                0 => {
                    first.set(await_observation(|| {
                        fs::read_to_string(root.join("ready")).ok()?.parse().ok()
                    }));
                }
                1 => {
                    assert!(!Path::new("/proc").join(first.get().to_string()).exists());
                }
                2 => {
                    let new_pid = json::<storage::Running>(&root.join("j15-running.json"))
                        .unwrap()
                        .pid
                        .to_string();
                    assert_ne!(first.get().to_string(), new_pid);
                    stop.store(true, Ordering::Relaxed);
                }
                _ => unreachable!(),
            }
            ticks.set(ticks.get() + 1);
        },
    )
    .unwrap();
}

#[test]
fn failed_exec_and_child_exit_wait_for_retry() {
    use std::cell::Cell;
    use std::os::unix::fs::PermissionsExt;
    let dir =
        tempfile::tempdir_in(std::env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| ".".into()))
            .unwrap();
    let root = dir.path();
    files(root, 1);
    let file = release(root, 1).join("service");
    assert!(
        Command::new("mkfifo")
            .arg(root.join("continue"))
            .status()
            .unwrap()
            .success()
    );
    persist(root, &State::new(1)).unwrap();
    let ticks = Cell::new(0);
    let stop = AtomicBool::new(false);
    let base = Instant::now();
    // The first attempt fails to exec. Once executable, the service exits with a simulated crash.
    monitor_with(
        root,
        &root.join("health"),
        &stop,
        || base + Duration::from_secs(ticks.get()),
        || {
            match ticks.get() {
                0 => {
                    assert!(!root.join("j15-running.json").exists());
                    fs::write(
                        &file,
                        "#!/bin/sh\nread -r event < \"$J15_ROOT/continue\"\nexit 3\n",
                    )
                    .unwrap();
                    fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
                }
                1 => {
                    let pid = json::<storage::Running>(&root.join("j15-running.json"))
                        .unwrap()
                        .pid;
                    fs::write(root.join("continue"), b"finish\n").unwrap();
                    await_observation(|| {
                        fs::read_to_string(format!("/proc/{pid}/stat"))
                            .ok()?
                            .contains(") Z ")
                            .then_some(())
                    });
                }
                3 => {
                    stop.store(true, Ordering::Relaxed);
                }
                _ => {}
            }
            ticks.set(ticks.get() + 1);
        },
    )
    .unwrap();
}

#[test]
fn incomplete_and_unrecognized_releases_do_not_replace_active_links() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    files(root, 1);
    files(root, 2);
    fs::create_dir(root.join("releases/.tmp-crash")).unwrap();
    fs::write(root.join("releases/note"), "operator note").unwrap();
    fs::create_dir(root.join("releases/diagnostics")).unwrap();
    let state = State::new(1).stage(2).unwrap();
    clean_releases(root, &state).unwrap();
    for name in ["1", "2", "note", "diagnostics"] {
        assert!(root.join("releases").join(name).exists());
    }
    assert!(!root.join("releases/.tmp-crash").exists());
    assert!(update::validate_key(None).is_err());
    assert!(update::validate_key(Some("zz")).is_err());
    assert!(update::validate_key(Some("00")).is_err());
    assert_eq!(
        update::validate_key(Some(&"ff".repeat(32))).unwrap(),
        vec![255; 32]
    );
}

#[test]
fn ui_archive_rejects_duplicate_members_traversal_and_unreasonable_counts() {
    fn raw_asset(path: &str, size: u64, data: &[u8]) -> Vec<u8> {
        let mut head = tar::Header::new_ustar();
        head.as_mut_bytes()[..path.len()].copy_from_slice(path.as_bytes());
        head.set_size(size);
        head.set_cksum();
        let mut out = head.as_bytes().to_vec();
        out.extend_from_slice(data);
        out
    }
    let count: Vec<_> = (0..2049)
        .map(|i| (format!("file{i}"), b"".as_slice()))
        .collect();
    let members: Vec<_> = count
        .iter()
        .map(|(name, bytes)| (name.as_str(), *bytes))
        .collect();
    for data in [
        raw_asset("../outside", 0, &[0; 512]),
        raw_asset("/absolute", 0, &[0; 512]),
        raw_asset("huge", 10_000_001, &[]),
        raw_asset("short", 512, b"truncated"),
        archive(&[("index.html", b""), ("index.html", b"x")]),
        archive(&members),
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("ui.tar"), data).unwrap();
        assert!(update::unpack_ui(dir.path()).is_err());
    }
}

#[test]
fn diagnostic_ring_rotates_and_tolerates_unwritable_log() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("j15-supervisor.log"), vec![0; 32768]).unwrap();
    let mut log = Diagnostics::new(root);
    log.log("Service started");
    assert!(
        fs::read_to_string(root.join("j15-supervisor.log"))
            .unwrap()
            .contains("Service started")
    );
    assert_eq!(
        fs::metadata(root.join("j15-supervisor.previous.log"))
            .unwrap()
            .len(),
        32768
    );
    fs::remove_file(root.join("j15-supervisor.previous.log")).unwrap();
    fs::create_dir(root.join("j15-supervisor.previous.log")).unwrap();
    fs::write(root.join("j15-supervisor.log"), vec![0; 32768]).unwrap();
    log.log("Service exited");
    assert_eq!(
        fs::metadata(root.join("j15-supervisor.log")).unwrap().len(),
        32768
    );
    Diagnostics::new(&root.join("missing")).log("Service exited");
}

#[test]
fn recent_health_cannot_authorize_a_different_process_or_release() {
    let dir = tempfile::tempdir().unwrap();
    let health = dir.path().join("health");
    let mut identity = storage::Running::observe(std::process::id(), 1).unwrap();
    let path = dir.path().join("j15-running.json");
    storage::write_json(&path, &identity).unwrap();
    assert!(storage::Running::confirm(&health, 2).is_err());
    identity.start_ticks += 1;
    storage::write_json(&path, &identity).unwrap();
    assert!(storage::Running::confirm(&health, 1).is_err());
}
