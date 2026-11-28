#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn ctl(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_besenrein-supervisor"))
        .args(args)
        .env("J15_ROOT", root)
        .env("J15_HEALTH_FILE", root.join("health"))
        .output()
        .unwrap()
}

fn process_identity(root: &Path, sequence: u64) {
    let stat = fs::read_to_string("/proc/self/stat").unwrap();
    let start_ticks = stat
        .rsplit_once(')')
        .unwrap()
        .1
        .split_whitespace()
        .nth(19)
        .unwrap()
        .parse::<u64>()
        .unwrap();
    let identity =
        serde_json::json!({"pid":std::process::id(),"sequence":sequence,"start_ticks":start_ticks});
    fs::write(root.join("j15-running.json"), identity.to_string()).unwrap();
}

#[test]
fn control_reports_real_root_state_without_exposing_config() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("releases/7")).unwrap();
    fs::write(root.join("releases/7/service"), "data").unwrap();
    assert!(!ctl(root, &["initialize", "0"]).status.success());
    assert!(ctl(root, &["initialize", "7"]).status.success());
    assert!(!ctl(root, &["initialize", "7"]).status.success());
    assert!(!ctl(root, &["ctl", "status"]).status.success());
    fs::write(
        root.join("health"),
        r#"{"firmware":true,"mqtt":true,"poll":true,"idle":true,"docked":true,"dnd":false}"#,
    )
    .unwrap();
    process_identity(root, 7);
    let out = ctl(root, &["ctl", "doctor"]);
    assert!(out.status.success());
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["sequence"], 7);
    assert!(report["storage"].as_str().unwrap().contains("Filesystem"));
    assert_eq!(report["health"]["poll"], true);
    assert!(!ctl(root, &["ctl", "rollback"]).status.success());
    assert!(
        !ctl(root, &["ctl", "update", "/nonexistent"])
            .status
            .success()
    );
    assert!(
        !ctl(root, &["ctl", "update", "/nonexistent", "stable"])
            .status
            .success()
    );
    assert!(!ctl(root, &["invalid"]).status.success());
}

#[test]
fn installer_exclusivity_and_failed_preparation_propagate_to_caller() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let script = root.join("test.sh");
    fs::write(
        &script,
        "test \"$J15_INSTALL_LOCKED\" = 1 && test \"$1\" = --target && test \"$2\" = install",
    )
    .unwrap();
    let args = [
        "install-lock",
        root.to_str().unwrap(),
        script.to_str().unwrap(),
        "install",
        "/",
        "stage",
    ];
    assert!(ctl(root, &args).status.success());
    fs::write(&script, "exit 7").unwrap();
    assert!(!ctl(root, &args).status.success());
    assert!(
        !ctl(root, &["prepare", root.to_str().unwrap()])
            .status
            .success()
    );
}

#[test]
fn command_alias_reports_installed_version_and_live_service_memory() {
    let dir =
        tempfile::tempdir_in(std::env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| ".".into()))
            .unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("releases/1")).unwrap();
    fs::write(root.join("releases/1/service"), "test").unwrap();
    assert!(ctl(root, &["initialize", "1"]).status.success());
    let manifest = serde_json::json!({"version":"1.0","sequence":1,"channel":"stable","service_sha256":"","supervisor_sha256":"","installer_sha256":"","ui_sha256":""});
    fs::write(root.join("releases/1/manifest.json"), manifest.to_string()).unwrap();
    let health = serde_json::json!({"firmware":true,"mqtt":true,"poll":true,"idle":true,"docked":true,"dnd":false});
    fs::write(root.join("health"), health.to_string()).unwrap();
    process_identity(root, 1);
    fs::write(
        root.join("feed.json"),
        r#"{"source":"https://127.0.0.1","channel":"stable"}"#,
    )
    .unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_besenrein-supervisor"), root.join("ctl"))
        .unwrap();
    let out = Command::new(root.join("ctl"))
        .arg("doctor")
        .env("J15_ROOT", root)
        .env("J15_HEALTH_FILE", root.join("health"))
        .env("J15_CA_BUNDLE", root.join("absent"))
        .output()
        .unwrap();
    assert!(out.status.success());
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["version"], "1.0");
    assert!(doc["service_rss_kib"].as_u64().is_some_and(|v| v > 0));
    assert_eq!(doc["update_feed_https"], false);
}

#[test]
fn monitor_refuses_duplicate_start_and_stops_the_child_on_shutdown() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};
    let dir =
        tempfile::tempdir_in(std::env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| ".".into()))
            .unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("releases/1")).unwrap();
    let service = root.join("releases/1/service");
    fs::write(&service,"#!/bin/sh\nprintf '%s\\n' \"$$\" > \"$J15_ROOT/ready\"\nread -r input < \"$J15_ROOT/events\"\n").unwrap();
    fs::set_permissions(&service, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(root.join("events"))
            .status()
            .unwrap()
            .success()
    );
    assert!(ctl(root, &["initialize", "1"]).status.success());
    fs::write(root.join("health"), "stale").unwrap();
    let mut monitor = Command::new(env!("CARGO_BIN_EXE_besenrein-supervisor"))
        .arg("run")
        .env("J15_ROOT", root)
        .env("J15_HEALTH_FILE", root.join("health"))
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !root.join("ready").exists() {
        if Instant::now() >= deadline {
            monitor.kill().unwrap();
            monitor.wait().unwrap();
            panic!("child did not start");
        }
        std::thread::yield_now();
    }
    assert!(!root.join("health").exists());
    assert!(!ctl(root, &["run"]).status.success());
    assert!(
        Command::new("kill")
            .args(["-TERM", &monitor.id().to_string()])
            .status()
            .unwrap()
            .success()
    );
    assert!(monitor.wait().unwrap().success());
    let pid = fs::read_to_string(root.join("ready")).unwrap();
    assert!(!Path::new("/proc").join(pid.trim()).exists());
}
