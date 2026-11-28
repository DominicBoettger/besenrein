//! Read the migrated time source and expose its status to the original frontend.
use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use rustix::time::{ClockId, Timespec, clock_settime};
use serde_json::{Value, json};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    net::UdpSocket,
    sync::{Mutex, watch},
    time,
};

#[derive(Clone)]
struct Client {
    config: watch::Sender<Value>,
    state: watch::Sender<Value>,
    file: PathBuf,
    write: Arc<Mutex<()>>,
}

fn valid(v: &Value) -> bool {
    v["enabled"].is_boolean()
        && v["server"]
            .as_str()
            .is_some_and(|s| !s.is_empty() && s.len() <= 253)
        && v["port"].as_u64().is_some_and(|n| (1..=65535).contains(&n))
        && v["interval"]
            .as_u64()
            .is_some_and(|n| (1000..=2_592_000_000).contains(&n))
        && v["timeout"]
            .as_u64()
            .is_some_and(|n| (1..=120_000).contains(&n))
}

fn state(kind: &str) -> Value {
    json!({"__class":format!("ValetudoNTPClient{kind}State"),"metaData":{},"timestamp":jiff::Timestamp::now().to_string()})
}

fn configured(v: &Value) -> Value {
    state(if v["enabled"] == true {
        "Enabled"
    } else {
        "Disabled"
    })
}

async fn config(State(c): State<Client>) -> Json<Value> {
    Json(c.config.borrow().clone())
}

async fn configure(State(c): State<Client>, Json(v): Json<Value>) -> StatusCode {
    if !valid(&v) {
        return StatusCode::BAD_REQUEST;
    }
    let _write = c.write.lock().await;
    if *c.config.borrow() != v {
        if crate::write_atomic(&c.file, v.to_string().as_bytes()).is_err() {
            return StatusCode::INTERNAL_SERVER_ERROR;
        }
        c.state.send_replace(configured(&v));
        c.config.send_replace(v);
    }
    StatusCode::OK
}

async fn status(State(c): State<Client>) -> Json<Value> {
    Json(json!({"state":*c.state.borrow(),"robotTime":jiff::Timestamp::now().to_string()}))
}

const EPOCH: i64 = 2_208_988_800;
fn reply(packet: &[u8], token: &[u8], local: i64) -> io::Result<Timespec> {
    if packet.len() < 48
        || packet[0] & 7 != 4
        || packet[0] >> 6 == 3
        || !(1..=15).contains(&packet[1])
        || packet[24..32] != *token
    {
        return Err(crate::config::invalid("Invalid time response"));
    }
    let stamp = u64::from_be_bytes(packet[40..48].try_into().unwrap());
    if stamp == 0 {
        return Err(crate::config::invalid("Empty time response"));
    }
    let seconds = (stamp >> 32) as i64;
    let era = (local + EPOCH - seconds + (1i64 << 31)).div_euclid(1i64 << 32);
    Ok(Timespec {
        tv_sec: era * (1i64 << 32) + seconds - EPOCH,
        tv_nsec: (((stamp as u32 as u64) * 1_000_000_000) >> 32) as _,
    })
}

async fn query(v: &Value) -> io::Result<Timespec> {
    let socket = UdpSocket::bind("0.0.0.0:0").await?;
    socket
        .connect((
            v["server"].as_str().unwrap(),
            v["port"].as_u64().unwrap() as u16,
        ))
        .await?;
    let mut packet = [0u8; 48];
    packet[0] = 0x23;
    let now = jiff::Timestamp::now();
    let sec = (now.as_second() + EPOCH) as u32;
    let fraction = ((now.subsec_nanosecond() as u64) << 32) / 1_000_000_000;
    let token = ((u64::from(sec) << 32) | fraction).to_be_bytes();
    packet[40..].copy_from_slice(&token);
    socket.send(&packet).await?;
    let mut bytes = [0u8; 512];
    let n = socket.recv(&mut bytes).await?;
    reply(&bytes[..n], &token, now.as_second())
}

async fn synchronize(
    v: &Value,
    set: impl Fn(Timespec) -> io::Result<()>,
) -> Result<i64, &'static str> {
    let timeout = Duration::from_millis(v["timeout"].as_u64().unwrap());
    let stamp = time::timeout(timeout, query(v))
        .await
        .map_err(|_| "connection")?
        .map_err(|_| "connection")?;
    let before = jiff::Timestamp::now().as_millisecond();
    set(stamp).map_err(|_| "persisting")?;
    Ok(stamp.tv_sec * 1000 + stamp.tv_nsec / 1_000_000 - before)
}

async fn run(
    mut cfg: watch::Receiver<Value>,
    output: watch::Sender<Value>,
    set: impl Fn(Timespec) -> io::Result<()>,
) {
    let mut delay = Duration::from_secs(10);
    let mut retry = Duration::from_secs(60);
    loop {
        let v = cfg.borrow_and_update().clone();
        let result = tokio::select! {
            changed = cfg.changed() => {
                if changed.is_err() {return;}
                delay = Duration::ZERO;
                retry = Duration::from_secs(60);
                continue;
            }
            result = async {time::sleep(delay).await; synchronize(&v, &set).await}, if v["enabled"] == true => result
        };
        match result {
            Ok(offset) => {
                let mut s = state("Synced");
                s["offset"] = json!(offset);
                output.send_replace(s);
                delay = Duration::from_millis(v["interval"].as_u64().unwrap());
                retry = Duration::from_secs(60);
            }
            Err(kind) => {
                let mut s = state("Error");
                s["type"] = json!(kind);
                s["message"] = json!("Time synchronization failed");
                output.send_replace(s);
                delay = retry;
                retry = (retry * 2).min(Duration::from_secs(8 * 3600));
            }
        }
    }
}

pub fn routes(root: &Path, original: &Value, embedded: bool) -> io::Result<Router> {
    let file = root.join("ntp.json");
    let v = match crate::read_limited(&file, 4096) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound && original.is_null() => {
            json!({"enabled":false,"server":"valetudo.pool.ntp.org","port":123,"interval":28800000,"timeout":10000})
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => original.clone(),
        Err(e) => return Err(e),
    };
    if !valid(&v) {
        return Err(crate::config::invalid("Invalid NTP configuration"));
    }
    let (output, _) = watch::channel(configured(&v));
    let (config_tx, rx) = watch::channel(v);
    if embedded {
        tokio::spawn(run(rx, output.clone(), |stamp| {
            clock_settime(ClockId::Realtime, stamp).map_err(Into::into)
        }));
    }
    Ok(Router::new()
        .route("/api/v2/ntpclient/config", get(config).put(configure))
        .route("/api/v2/ntpclient/status", get(status))
        .with_state(Client {
            config: config_tx,
            state: output,
            file,
            write: Arc::new(Mutex::new(())),
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use tower::ServiceExt;
    #[tokio::test(start_paused = true)]
    async fn polls_configured_server_and_reports_sync_and_write_failures() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let mut cfg = json!({"enabled":false,"server":"127.0.0.1","port":socket.local_addr().unwrap().port(),"timeout":5000,"interval":120000});
        let (send, rx) = watch::channel(cfg.clone());
        let (output, mut status) = watch::channel(configured(&cfg));
        let allowed = Arc::new(AtomicBool::new(true));
        let permit = allowed.clone();
        let task = tokio::spawn(run(rx, output, move |_| {
            if permit.load(Ordering::Relaxed) {
                Ok(())
            } else {
                Err(io::ErrorKind::PermissionDenied.into())
            }
        }));
        tokio::task::yield_now().await;
        cfg["enabled"] = json!(true);
        send.send_replace(cfg.clone());
        for expected in ["Synced", "Error"] {
            let mut packet = [0u8; 48];
            let (_, peer) = socket.recv_from(&mut packet).await.unwrap();
            packet[0] = 0x24;
            packet[1] = 1;
            packet.copy_within(40..48, 24);
            socket.send_to(&packet, peer).await.unwrap();
            status.changed().await.unwrap();
            assert_eq!(
                status.borrow()["__class"],
                format!("ValetudoNTPClient{expected}State")
            );
            allowed.store(false, Ordering::Relaxed);
        }
        cfg["timeout"] = json!(1);
        send.send_replace(cfg);
        status.changed().await.unwrap();
        assert_eq!(status.borrow()["type"], "connection");
        drop(send);
        task.await.unwrap();
    }

    #[tokio::test]
    async fn imports_original_settings_and_rejects_damaged_disk_state() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("ntp.json");
        let original = json!({"enabled":false,"server":"127.0.0.1","port":123,"interval":60000,"timeout":1000});
        let router = routes(root.path(), &original, true).unwrap();
        let res = router
            .clone()
            .oneshot(
                Request::get("/api/v2/ntpclient/config")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let got: Value =
            serde_json::from_slice(&to_bytes(res.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(got, original);
        std::fs::create_dir(&path).unwrap();
        let mut replacement = original.clone();
        replacement["port"] = json!(125);
        let res = router
            .oneshot(
                Request::put("/api/v2/ntpclient/config")
                    .header("content-type", "application/json")
                    .body(Body::from(replacement.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(routes(root.path(), &original, false).is_err());
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, "{}").unwrap();
        assert!(routes(root.path(), &original, false).is_err());
        std::fs::write(&path, "{").unwrap();
        assert!(routes(root.path(), &original, false).is_err());
    }
    #[test]
    fn validates_origin_stratum_and_era_rollover() {
        let mut packet = [0u8; 48];
        packet[0] = 0x24;
        packet[1] = 1;
        packet[40..48].copy_from_slice(&(1u64 << 32 | 1 << 31).to_be_bytes());
        let now = (1i64 << 32) - EPOCH;
        let ts = reply(&packet, &[0; 8], now).unwrap();
        assert_eq!((ts.tv_sec, ts.tv_nsec), (now + 1, 500_000_000));
        assert!(reply(&packet, &[1; 8], now).is_err());
        assert!(reply(&packet[..2], &[], now).is_err());
        packet[1] = 0;
        assert!(reply(&packet, &[0; 8], now).is_err());
        packet[1] = 2;
        packet[0] |= 0xc0;
        assert!(reply(&packet, &[0; 8], now).is_err());
        packet[0] = 3;
        assert!(reply(&packet, &[0; 8], now).is_err());
        packet[0] = 4;
        packet[40..].fill(0);
        assert!(reply(&packet, &[0; 8], now).is_err());
    }
    #[tokio::test]
    async fn reads_persists_and_reloads_time_source_without_sync_in_demo() {
        let root = tempfile::tempdir().unwrap();
        let app = routes(root.path(), &Value::Null, false).unwrap();
        let mut cfg =
            json!({"enabled":true,"server":"localhost","port":123,"timeout":1500,"interval":60000});
        for (field, bad) in [
            ("port", json!(0)),
            ("timeout", json!(0)),
            ("interval", json!(9)),
            ("server", json!("")),
            ("enabled", json!(1)),
        ] {
            let mut v = cfg.clone();
            v[field] = bad;
            assert!(!valid(&v));
        }
        for (path, method, data, want) in [
            ("config", "PUT", Value::Null, 400),
            ("config", "PUT", cfg.clone(), 200),
            ("config", "PUT", cfg.clone(), 200),
            ("status", "GET", Value::Null, 200),
            ("config", "GET", Value::Null, 200),
        ] {
            let res = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(format!("/api/v2/ntpclient/{path}"))
                        .method(method)
                        .header("content-type", "application/json")
                        .body(Body::from(data.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res.status(), want);
            if method == "GET" {
                let v: Value =
                    serde_json::from_slice(&to_bytes(res.into_body(), 4096).await.unwrap())
                        .unwrap();
                if path == "config" {
                    assert_eq!(cfg, v);
                } else {
                    assert_eq!(v["state"]["__class"], "ValetudoNTPClientEnabledState");
                }
            }
        }
        assert!(routes(root.path(), &Value::Null, false).is_ok());
        let port = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        cfg["port"] = json!(port.local_addr().unwrap().port());
        cfg["server"] = json!("127.0.0.1");
        tokio::spawn(async move {
            let mut b = [0; 48];
            let (_, peer) = port.recv_from(&mut b).await.unwrap();
            b[0] = 0x24;
            b[1] = 1;
            b.copy_within(40..48, 24);
            port.send_to(&b, peer).await.unwrap();
        });
        assert!(query(&cfg).await.is_ok());
    }
}
