// Linux exposes these measurements on both the J15 and the Linux simulator.
use crate::robot::{App, Error, Result};
use axum::{Json, extract::State};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs::File, io::Read, time::Duration};

fn proc_text(path: &str) -> Result<String> {
    let mut value = String::new();
    File::open(path)
        .and_then(|file| file.take(262_145).read_to_string(&mut value))
        .map_err(|_| Error::Storage)?;
    if value.len() > 262_144 {
        return Err(Error::Limit);
    }
    Ok(value)
}

fn field(text: &str, name: &str, index: usize) -> Result<u64> {
    text.lines()
        .find_map(|line| line.strip_prefix(name))
        .and_then(|v| v.split_whitespace().nth(index))
        .and_then(|v| v.parse().ok())
        .ok_or(Error::Storage)
}

fn cpu_sample(text: &str) -> BTreeMap<u32, [u64; 5]> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let id = parts.next()?.strip_prefix("cpu")?.parse::<u32>().ok()?;
            let values: Vec<u64> = parts
                .take(7)
                .map(str::parse)
                .collect::<std::result::Result<_, _>>()
                .ok()?;
            if values.len() < 7 {
                return None;
            }
            Some((id, [values[0], values[1], values[2], values[3], values[5]]))
        })
        .collect()
}

pub async fn host() -> Result<Json<Value>> {
    let first = cpu_sample(&proc_text("/proc/stat")?);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut cpus = Vec::new();
    for (id, end) in cpu_sample(&proc_text("/proc/stat")?) {
        let Some(start) = first.get(&id) else {
            continue;
        };
        let differences: [u64; 5] = std::array::from_fn(|i| end[i].saturating_sub(start[i]));
        let total = differences.iter().sum::<u64>() as f64;
        let [user, nice, sys, idle, irq] = differences.map(|value| {
            if total == 0.0 {
                0.0
            } else {
                (10000.0 * value as f64 / total).round() / 100.0
            }
        });
        cpus.push(json!({"usage":{"user":user,"nice":nice,"sys":sys,"idle":idle,"irq":irq}}));
    }
    if cpus.is_empty() {
        return Err(Error::Storage);
    }
    let load = proc_text("/proc/loadavg")?
        .split_whitespace()
        .take(3)
        .map(|v| v.parse::<f64>().map(|v| v / cpus.len() as f64))
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| Error::Storage)?;
    let [short, medium, long] = load.as_slice() else {
        return Err(Error::Storage);
    };
    let info = proc_text("/proc/meminfo")?;
    let status = proc_text("/proc/self/status")?;
    let uptime = proc_text("/proc/uptime")?
        .split_whitespace()
        .next()
        .and_then(|v| v.parse::<f64>().ok())
        .ok_or(Error::Storage)? as u64;
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        arch => arch,
    };
    let available = field(&info, "MemAvailable:", 0).or_else(|_| -> Result<u64> {
        Ok(field(&info, "MemFree:", 0)?
            + field(&info, "Buffers:", 0)?
            + field(&info, "Cached:", 0)?)
    })?;
    Ok(Json(
        json!({"hostname":proc_text("/proc/sys/kernel/hostname")?.trim(),"arch":arch,
        "uptime":uptime, "load":{"1":short,"5":medium,"15":long}, "cpus":cpus,
        "mem":{"total":field(&info,"MemTotal:",0)? * 1024,
        "free":available * 1024,
        "valetudo_current":field(&status,"VmRSS:",0)? * 1024,"valetudo_max":field(&status,"VmHWM:",0)? * 1024}}),
    ))
}

pub async fn runtime(State(app): State<App>) -> Result<Json<Value>> {
    let status = proc_text("/proc/self/status")?;
    let executable = std::env::current_exe().map_err(|_| Error::Storage)?;
    // Diagnostics expose display settings. Deployment environments and command lines can contain credentials.
    let env: BTreeMap<_, _> = ["LANG", "LC_ALL", "TZ"]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok().map(|value| (key, value)))
        .collect();
    Ok(Json(
        json!({"uptime":app.started.elapsed().as_secs(),"pid":std::process::id(),
        "argv":[executable],"execArgv":[],"execPath":executable,
        "uid":field(&status,"Uid:",1)?,"gid":field(&status,"Gid:",1)?,
        "versions":{"midea-service":crate::robot::SERVICE_VERSION},"env":env,
        "phoenix":{"canReincarnate":false,"generation":0}}),
    ))
}

fn crash_log(path: &std::path::Path) -> std::io::Result<Value> {
    use std::io::{Seek, SeekFrom};
    const LIMIT: u64 = 32 * 1024;
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    let truncated = length > LIMIT;
    file.seek(SeekFrom::Start(length.saturating_sub(LIMIT)))?;
    let mut bytes = Vec::new();
    file.take(LIMIT).read_to_end(&mut bytes)?;
    let mut timestamp = None;
    let mut last = None;
    let mut count = 0;
    let text = String::from_utf8_lossy(&bytes);
    for line in text.lines().skip(usize::from(truncated)) {
        // Project timestamps only. Raw vendor lines may contain private data.
        if let Some(date) = line.as_bytes().windows(19).find(|s| {
            s.iter().zip(b"dddd-dd-dd dd:dd:dd").all(|(byte, format)| {
                if *format == b'd' {
                    byte.is_ascii_digit()
                } else {
                    byte == format
                }
            })
        }) {
            timestamp = std::str::from_utf8(date).ok();
        }
        if line.contains("MapService::_cleanRecordUpload") {
            count += 1;
            last = timestamp.take();
        }
    }
    Ok(json!({"available":true,"truncated":truncated,"count":count,"lastTimestamp":last}))
}

/// A missing or stale supervisor sample is unknown, including after service-only OTA.
pub fn vendor_guard_report() -> Option<Value> {
    let path = std::env::var_os("J15_HEALTH_FILE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "/tmp/j15-health.json".into())
        .with_file_name("j15-vendor-guard.json");
    read_guard_report(&path)
}

fn read_guard_report(path: &std::path::Path) -> Option<Value> {
    use rustix::fs::{Mode, OFlags, open};
    use std::os::unix::fs::MetadataExt;
    let f = File::from(
        open(
            path,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK,
            Mode::empty(),
        )
        .ok()?,
    );
    let m = f.metadata().ok()?;
    if !m.is_file()
        || m.mode() & 0o022 != 0
        || m.uid() != rustix::process::geteuid().as_raw()
        || m.len() > 2048
        || m.modified().ok()?.elapsed().ok()?.as_secs() > 25
    {
        return None;
    }
    let mut bytes = Vec::new();
    f.take(2049).read_to_end(&mut bytes).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub async fn firmware(State(app): State<App>) -> Json<Value> {
    let path = app
        .embedded
        .root
        .join("userdata/logs/crash/crash_iot_node.txt");
    let log = tokio::task::spawn_blocking(move || crash_log(&path))
        .await
        .ok()
        .and_then(std::result::Result::ok)
        .unwrap_or_else(
            || json!({"available":false,"truncated":false,"count":null,"lastTimestamp":null}),
        );
    let status = proc_text("/proc/self/status").unwrap_or_default();
    let memory = ["VmRSS:", "VmHWM:", "RssAnon:", "RssFile:", "VmData:"]
        .into_iter()
        .map(|key| {
            (
                key.trim_end_matches(':').to_owned(),
                json!(field(&status, key, 0).ok()),
            )
        })
        .collect::<serde_json::Map<_, _>>();
    let map = app.link.map.borrow();
    let unknown = crate::unknown_requests::recent();
    let caches = json!({"unknownRequests":unknown.len(),"favorites":app.store.lock().ok().map(|v|v.len()),
        "events":app.events.lock().ok().map(|v|v.len()),"timers":app.timers.lock().ok().map(|v|v.len()),
        "mapSseClients":5-app.sse_slots.available_permits(),"mapSnapshots":usize::from(map.is_some()),
        "mapLayers":map.as_ref().and_then(|m|m.json["layers"].as_array()).map_or(0,Vec::len),
        "mapCompressedPixelValues":map.as_ref().and_then(|m|m.json["layers"].as_array()).into_iter().flatten()
            .filter_map(|layer|layer["compressedPixels"].as_array()).map(Vec::len).sum::<usize>(),
        "mapEntities":map.as_ref().and_then(|m|m.json["entities"].as_array()).map_or(0,Vec::len)});
    let (mqtt, https) = crate::accepted_handshakes();
    Json(
        json!({"vendorGuard":vendor_guard_report(),"mqttTlsAccepted":mqtt,"httpsTlsAccepted":https,"crashLog":log,"unknownRequests":unknown,"performance":crate::perf::report(),"memoryKiB":memory,"caches":caches,"serviceCaches":crate::perf::service_caches(),"firmwareFresh":app.snapshot().is_ok()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guard_sample_must_be_fresh_bounded_and_owner_controlled() {
        use std::{
            fs,
            os::unix::fs::{PermissionsExt, symlink},
            time::UNIX_EPOCH,
        };
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sample");
        assert!(read_guard_report(dir.path()).is_none());
        fs::write(&file, br#"{"present":true}"#).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(read_guard_report(&file), Some(json!({"present":true})));
        let link = dir.path().join("link");
        symlink(&file, &link).unwrap();
        assert!(read_guard_report(&link).is_none());
        fs::set_permissions(&file, fs::Permissions::from_mode(0o620)).unwrap();
        assert!(read_guard_report(&file).is_none());
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        fs::File::open(&file)
            .unwrap()
            .set_modified(UNIX_EPOCH)
            .unwrap();
        assert!(read_guard_report(&file).is_none());
        fs::write(&file, vec![b' '; 2049]).unwrap();
        assert!(read_guard_report(&file).is_none());
    }

    #[test]
    fn crash_diagnostics_return_only_record_counts_and_timestamps() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("crash");
        let prefix = "x".repeat(32 * 1024);
        std::fs::write(
            &path,
            format!(
                "{prefix}\nsynthetic detail 2026-01-02 03:04:05\nMapService::_cleanRecordUpload\n"
            ),
        )
        .unwrap();
        assert_eq!(
            crash_log(&path).unwrap(),
            json!({"available":true, "truncated":true,
            "count":1, "lastTimestamp":"2026-01-02 03:04:05"})
        );
    }

    #[test]
    fn bounded_proc_readings_reject_missing_or_truncated_diagnostics() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("proc-sample");
        let path = path.to_str().unwrap();
        assert!(matches!(proc_text(path), Err(Error::Storage)));
        std::fs::write(path, vec![b'x'; 262145]).unwrap();
        assert!(matches!(proc_text(path), Err(Error::Limit)));
        assert!(field("VmRSS: unknown kB", "VmRSS:", 0).is_err());
        let rows = "cpu0 1 2 3 4 5 6 7\ncpu1 1 2\ncpu2 bad\nother 1 2 3 4 5 6 7";
        assert_eq!(cpu_sample(rows), BTreeMap::from([(0, [1, 2, 3, 4, 6])]));
    }
}
