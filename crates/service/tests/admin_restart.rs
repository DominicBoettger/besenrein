//! Exercise the original UI's authentication settings through a real HTTP listener.
use serde_json::json;
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

fn service(root: &Path, http: SocketAddr, mqtt: SocketAddr, https: SocketAddr) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_besenrein-service"));
    cmd.env_clear()
        .env("MIDEA_DEMO", "1")
        .env("J15_ROOT", root)
        .env("J15_HTTP_BIND", http.to_string())
        .env("MIDEA_MQTT_BIND", mqtt.to_string())
        .env("MIDEA_HTTPS_BIND", https.to_string())
        .env("MIDEA_EMBEDDED_ROOT", root.join("platform"))
        .env("MIDEA_TLS_DIR", root.join("tls"))
        .env("J15_HEALTH_FILE", root.join("health.json"));
    if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
        cmd.env("LLVM_PROFILE_FILE", profile);
    }
    cmd
}
struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn request(address: SocketAddr, body: Option<&str>, auth: bool) -> std::io::Result<String> {
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_millis(250))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let verb = if body.is_some() { "PUT" } else { "GET" };
    let auth = if auth {
        "Authorization: Basic dXNlcjpwYXNz\r\n"
    } else {
        ""
    };
    let body = body.unwrap_or_default();
    write!(
        stream,
        "{verb} /api/v2/valetudo/config/interfaces/http/auth/basic HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    Ok(response)
}

fn until(child: &mut Child, mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !predicate() {
        assert!(
            child.try_wait().unwrap().is_none(),
            "Service exited during reconfiguration"
        );
        assert!(
            Instant::now() < deadline,
            "Timed out waiting for HTTP status"
        );
        std::thread::yield_now();
    }
}

#[test]
fn changes_take_effect_after_reexec_and_demo_rejects_remote_mqtt_before_binding() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("config.json");
    let listeners: Vec<_> = (0..3)
        .map(|_| TcpListener::bind("127.0.0.1:0").unwrap())
        .collect();
    let addrs: Vec<_> = listeners.iter().map(|l| l.local_addr().unwrap()).collect();
    let addr = addrs[0];
    let mut cmd = service(root.path(), addr, addrs[1], addrs[2]);
    let invalid = json!({"mqtt":{"enabled":true,"connection":{"host":"192.0.2.1","port":1883}}});
    std::fs::write(&file, invalid.to_string()).unwrap();
    let blocked = cmd.output().unwrap();
    assert!(!blocked.status.success());
    assert!(
        String::from_utf8(blocked.stderr)
            .unwrap()
            .contains("Demo MQTT must use the local broker")
    );
    assert!(!root.path().join("tls").exists());

    std::fs::write(&file, r#"{"mqtt":{"enabled":false}}"#).unwrap();
    drop(listeners);
    let mut service = ChildGuard(cmd.stderr(Stdio::inherit()).spawn().unwrap());
    until(&mut service.0, || {
        request(addr, None, false).is_ok_and(|r| r.starts_with("HTTP/1.1 200"))
    });
    let updated = request(
        addr,
        Some(r#"{"enabled":true,"username":"user","password":"pass"}"#),
        false,
    )
    .unwrap();
    assert!(updated.starts_with("HTTP/1.1 200"), "{updated}");
    until(&mut service.0, || {
        request(addr, None, false).is_ok_and(|r| r.starts_with("HTTP/1.1 401"))
    });
    let authenticated = request(addr, None, true).unwrap();
    assert!(authenticated.starts_with("HTTP/1.1 200"));
    assert!(authenticated.ends_with(r#"{"enabled":true,"password":"","username":"user"}"#));
}

#[test]
fn startup_rejects_an_orphan_invalid_time_configuration_and_bad_addresses() {
    let dir = tempfile::tempdir().unwrap();
    let local = "127.0.0.1:0".parse().unwrap();
    let build = || service(dir.path(), local, local, local);
    for (name, value, expected) in [
        ("J15_SUPERVISOR_PID", "0", "Supervisor exited"),
        ("J15_SUPERVISOR_PID", "not-a-pid", "ParseIntError"),
        ("J15_HTTP_BIND", "invalid", "AddrParseError"),
        ("MIDEA_HTTPS_BIND", "198.51.100.1:0", "loopback"),
    ] {
        let output = build().env(name, value).output().unwrap();
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(expected),
            "{:?}",
            output.stderr
        );
    }
    std::fs::write(dir.path().join("ntp.json"), "{}").unwrap();
    let output = build().output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Invalid NTP configuration"));
}
