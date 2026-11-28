//! Modified Rust adaptation of Valetudo protocol or compatibility behavior. See NOTICE.
use crate::perf::{self, Stage};
use crate::{
    MapSnapshot, Snapshot, invalid,
    map::{GridScratch, parse_grid_with},
    tls::Identity,
};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use std::{io, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpListener,
    sync::{Semaphore, watch},
};
use tokio_rustls::TlsAcceptor;

#[cfg(test)]
use crate::map::parse_grid;

#[derive(serde::Deserialize)]
struct Upload<'a> {
    #[serde(default, borrow, rename = "mapPart")]
    part: std::borrow::Cow<'a, str>,
    #[serde(default, borrow)]
    data: Option<&'a serde_json::value::RawValue>,
}

const BODY_LIMIT: usize = 2 * 1024 * 1024;

pub(crate) async fn listen(
    listener: TcpListener,
    tls: TlsAcceptor,
    id: Arc<Identity>,
    map: watch::Sender<Option<MapSnapshot>>,
    state: watch::Receiver<Option<Snapshot>>,
    rooms: std::path::PathBuf,
    generation: Arc<AtomicU64>,
) {
    let slots = Arc::new(Semaphore::new(2));
    let previous_grid = Arc::new(Uploads {
        record_ack: RecordAck::from_setting(std::env::var("J15_RECORD_ACK").ok().as_deref()),
        generation,
        ..Default::default()
    });
    while let Ok((sock, _)) = listener.accept().await {
        let accepted = Instant::now();
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            continue;
        };
        let (tls, id, map, state, rooms) = (
            tls.clone(),
            id.clone(),
            map.clone(),
            state.clone(),
            rooms.clone(),
        );
        let previous_grid = previous_grid.clone();
        tokio::spawn(async move {
            perf::stage(Stage::Accept, accepted, 0, 0);
            let _live = crate::perf::active(crate::perf::Cache::FirmwareHttps);
            let _slot = slot;
            let mut negotiated = false;
            let completed = tokio::time::timeout(Duration::from_secs(10), async {
                let mut stream = crate::tls::handshake(&tls, sock, true).await?;
                negotiated = true;
                crate::tls::HTTPS_ACCEPTED.fetch_add(1, Ordering::Relaxed);
                let result = serve(&mut stream, &id, &map, &state, &rooms, &previous_grid).await;
                if let Err(e) = &result {
                    crate::tls_io::session_failure(true, e);
                }
                result
            })
            .await;
            if completed.is_err() && negotiated {
                crate::tls_io::session_failure(true, &io::ErrorKind::TimedOut.into());
            }
        });
    }
}

fn publish_grid(
    map: &watch::Sender<Option<MapSnapshot>>,
    previous_grid: &AtomicU64,
    id: u64,
    mut next: MapSnapshot,
) {
    map.send_modify(|current| {
        if previous_grid.swap(id, Ordering::Relaxed) == id
            && let Some(old) = current.as_ref()
            && (old.left, old.bottom, old.width, old.height)
                == (next.left, next.bottom, next.width, next.height)
        {
            Arc::make_mut(&mut next.json)["entities"] = old.json["entities"].clone();
        }
        *current = Some(next);
    });
}

const PARTS: [&str; 7] = [
    "map",
    "track",
    "virtual",
    "forbidden",
    "mop_forbidden",
    "semantic_data",
    "user_defined_carpet",
];
#[derive(Default, Clone, Copy)]
enum RecordAck {
    #[default]
    History,
    NumericData,
}

impl RecordAck {
    fn from_setting(value: Option<&str>) -> Self {
        match value {
            Some("numeric-data") => Self::NumericData,
            _ => Self::History,
        }
    }

    fn body(self) -> &'static str {
        match self {
            Self::History => r#"{"code":"0","msg":"OK"}"#,
            Self::NumericData => r#"{"code":0,"msg":"OK","data":{}}"#,
        }
    }
}

#[derive(Default)]
struct Uploads {
    record_ack: RecordAck,
    generation: Arc<AtomicU64>,
    grid_id: AtomicU64,
    cache: tokio::sync::Mutex<PartCache>,
}
#[derive(Default)]
struct PartCache {
    signatures: [Option<[u8; 32]>; 7],
    room_stamp: Option<(u64, i64, i64)>,
    track: std::sync::Weak<Value>,
    track_docked: bool,
    scratch: GridScratch,
}

impl Uploads {
    async fn apply(
        &self,
        slot: usize,
        data: &str,
        map: &watch::Sender<Option<MapSnapshot>>,
        state: &watch::Receiver<Option<Snapshot>>,
        rooms: &std::path::Path,
    ) {
        use std::os::unix::fs::MetadataExt;
        let epoch = self.generation.load(Ordering::Relaxed);
        let mut cache = self.cache.lock().await;
        let Some(docked) = state.borrow().as_ref().map(|s| s.status == "docked") else {
            return;
        };
        if self.generation.load(Ordering::Relaxed) != epoch {
            return;
        }
        let digest = ring::digest::digest(&ring::digest::SHA256, data.as_bytes());
        let signature: [u8; 32] = digest.as_ref().try_into().unwrap();
        let stamp = if slot == 0 {
            tokio::fs::metadata(rooms)
                .await
                .ok()
                .map(|m| (m.ino(), m.ctime(), m.ctime_nsec()))
        } else {
            None
        };
        let same = map.borrow().as_ref().is_some_and(|m| match slot {
            0 => stamp == cache.room_stamp,
            1 => cache.track_docked == docked && cache.track.ptr_eq(&Arc::downgrade(&m.json)),
            _ => true,
        });
        if same && cache.signatures[slot] == Some(signature) {
            perf::map_work(true);
            return;
        }
        if self.generation.load(Ordering::Relaxed) != epoch {
            return;
        }
        if slot == 0 {
            let record = data.to_owned();
            let rooms = rooms.to_path_buf();
            let mut scratch = std::mem::take(&mut cache.scratch);
            let task = tokio::task::spawn_blocking(move || {
                let grid = parse_grid_with(&record, &mut scratch).map(|(id, mut map)| {
                    let _ = map.room_metadata(&rooms);
                    (id, map)
                });
                scratch.trim();
                (scratch, grid)
            });
            let Ok((scratch, grid)) = task.await else {
                return;
            };
            cache.scratch = scratch;
            if let Ok((id, result)) = grid
                && self.generation.load(Ordering::Relaxed) == epoch
            {
                publish_grid(map, &self.grid_id, id, result);
                cache.signatures.fill(None);
                cache.room_stamp = stamp;
            } else {
                return;
            }
        } else if !map.send_if_modified(|m| {
            m.as_mut()
                .is_some_and(|m| m.update_part(PARTS[slot], data, docked).unwrap_or(false))
        }) {
            return;
        }
        if slot == 1 {
            cache.track = map
                .borrow()
                .as_ref()
                .map(|m| Arc::downgrade(&m.json))
                .unwrap_or_default();
            cache.track_docked = docked;
        }
        cache.signatures[slot] = Some(signature);
        perf::occupancy(
            perf::Cache::UploadSignatures,
            cache.signatures.iter().flatten().count(),
        );
        perf::map_work(false);
    }
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    s: &mut S,
    id: &Identity,
    map: &watch::Sender<Option<MapSnapshot>>,
    state: &watch::Receiver<Option<Snapshot>>,
    rooms: &std::path::Path,
    uploads: &Uploads,
) -> io::Result<()> {
    let started = Instant::now();
    let request_epoch = uploads.generation.load(Ordering::Relaxed);
    let mut bytes = Vec::new();
    let mut buf = [0; 2048];
    let (start, len, method, path, host, nonce) = loop {
        let mut headers = [httparse::EMPTY_HEADER; 48];
        let mut req = httparse::Request::new(&mut headers);
        if let httparse::Status::Complete(start) = req
            .parse(&bytes)
            .map_err(|_| invalid("Invalid HTTPS request"))?
        {
            let mut len = None;
            let mut host = "localhost";
            let mut nonce = "";
            for h in req.headers.iter() {
                if h.name.eq_ignore_ascii_case("content-length") {
                    if len.is_some() {
                        return Err(invalid("Duplicate content length"));
                    }
                    len = Some(
                        std::str::from_utf8(h.value)
                            .ok()
                            .and_then(|v| v.parse::<usize>().ok())
                            .ok_or(invalid("Invalid content length"))?,
                    );
                }
                if h.name.eq_ignore_ascii_case("transfer-encoding") {
                    return Err(invalid("Unsupported transfer encoding"));
                }
                if h.name.eq_ignore_ascii_case("nonce") {
                    nonce = std::str::from_utf8(h.value)
                        .map_err(|_| invalid("Invalid request nonce"))?;
                }
                if h.name.eq_ignore_ascii_case("host") {
                    host = std::str::from_utf8(h.value).map_err(|_| invalid("Invalid host"))?;
                }
            }
            break (
                start,
                len.unwrap_or(0),
                req.method.unwrap_or(""),
                req.path.unwrap_or("").split('?').next().unwrap_or(""),
                host.split(':').next().unwrap_or(""),
                nonce,
            );
        }
        if bytes.len() >= 8192 {
            return Err(invalid("HTTPS headers too large"));
        }
        let n = s.read(&mut buf).await?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        bytes.extend_from_slice(&buf[..n]);
    };
    if len > BODY_LIMIT {
        return Err(invalid("Firmware upload too large"));
    }
    let prefix = &bytes[start..(start + len).min(bytes.len())];
    // Only registration, OTA queries and decoded map records need a complete body.
    let needs_body = method == "POST"
        && (matches!(
            path,
            "/acl/device/register"
                | "/v1/ota/version/check"
                | "/v1/dev2pro/m7/map/part/upload"
                | "/v1/dev2pro/m7/map/part/get"
        ) || (path.starts_with("/v1/dev2pro/m7/map/list/")
            && !matches!(
                path,
                "/v1/dev2pro/m7/map/list/adjacent"
                    | "/v1/dev2pro/m7/map/list/partition"
                    | "/v1/dev2pro/m7/map/list/3d"
            )));
    let mut unread = len - prefix.len();
    let mut remaining_body = Vec::new();
    if needs_body && unread > 0 {
        remaining_body.reserve_exact(len);
        remaining_body.extend_from_slice(prefix);
    }
    while unread > 0 {
        let remaining = unread.min(buf.len());
        let n = s.read(&mut buf[..remaining]).await?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if needs_body {
            remaining_body.extend_from_slice(&buf[..n]);
        }
        unread -= n;
    }
    perf::stage(Stage::Read, started, len, 0);
    let body = if remaining_body.is_empty() {
        prefix
    } else {
        &remaining_body
    };
    let parsed = || serde_json::from_slice::<Value>(body).map_err(|_| invalid("Invalid JSON body"));
    let mut static_body = "";
    let (status, value) = match (method, path) {
        ("GET", "/m7-server/actuator/health/ping") => ("200 OK", Some(json!({"status":"UP"}))),
        ("POST", "/acl/device/register") => {
            let b = parsed()?;
            let uuid = b["uuid"]
                .as_str()
                .ok_or(invalid("Missing registration ID"))?;
            (
                "200 OK",
                Some(
                    json!({"errorCode":"0","msg":"success","data":{"deviceId":uuid,"mqttInfo":{"clientId":uuid,"serverAddress":host,"authType":1,"certificatePem":id.client_cert,"privateKey":id.client_key},"extra":{"mapHost":format!("http://{host}"),"otaHost":format!("http://{host}"),"logHost":format!("http://{host}"),"voiceHost":format!("http://{host}"),"videoHost":format!("https://{host}")}}}),
                ),
            )
        }
        ("POST", "/v1/dev2pro/m7/map/part/get") => {
            parsed()?;
            ("200 OK", Some(json!({"data":{}})))
        }
        (
            "POST",
            "/v1/dev2pro/m7/map/list/adjacent"
            | "/v1/dev2pro/m7/map/list/partition"
            | "/v1/dev2pro/m7/map/list/3d",
        ) => ("200 OK", None),
        ("POST", p)
            if p.starts_with("/v1/dev2pro/m7/map/list/")
                || p == "/v1/dev2pro/m7/map/part/upload" =>
        {
            let decode = Instant::now();
            let b: Upload =
                serde_json::from_slice(body).map_err(|_| invalid("Invalid map upload"))?;
            perf::stage(Stage::Decode, decode, len, 0);
            let processing = Instant::now();
            let part = p
                .strip_prefix("/v1/dev2pro/m7/map/list/")
                .map(|v| {
                    if v == "mop/forbidden" {
                        "mop_forbidden"
                    } else {
                        v
                    }
                })
                .unwrap_or(&b.part);
            if request_epoch == uploads.generation.load(Ordering::Relaxed)
                && let Some(slot) = PARTS.iter().position(|p| *p == part)
            {
                let raw = b.data.map_or(r#""""#, |d| d.get());
                let data = serde_json::from_str::<&str>(raw)
                    .map(std::borrow::Cow::Borrowed)
                    .or_else(|_| serde_json::from_str::<String>(raw).map(std::borrow::Cow::Owned));
                if let Ok(data) = data {
                    uploads.apply(slot, &data, map, state, rooms).await;
                }
            }
            perf::stage(Stage::Map, processing, len, 0);
            ("200 OK", None)
        }
        ("POST", "/v1/biz/file/device/uploadFileUrl" | "/sts/files/device-diagnoses") => {
            let timestamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            let url = format!("https://{host}/_valetudo/fileUpload?ts={timestamp}");
            let value = if path == "/sts/files/device-diagnoses" {
                json!({"errorCode":"0","data":{"url":url},"nonce":uuid::Uuid::new_v4().to_string()})
            } else {
                json!({"code":"0","msg":"OK","data":{"url":url}})
            };
            ("200 OK", Some(value))
        }
        ("POST", "/v3/dev2pro/enc/persistent/key" | "/v3/dev2pro/enc/rtc/key") => (
            "200 OK",
            Some(
                json!({"code":"0","msg":"success","requestId":"00000000000000000000000000000000",
                "data":"bdEiySS/DuNs7FZXXNQwQu5iV3r/xcyOWcHivLL6N2By/Ra5Vd0saBQg98NnsSnL"}),
            ),
        ),
        ("POST", "/v3/dev2pro/login") => ("200 OK", Some(json!({"data":"i-am-not-a-token"}))),
        ("POST", "/v3/dev2pro/ability") => {
            ("200 OK", Some(json!({"data":{"videoImageEnc":false}})))
        }
        ("POST", "/v3/dev2pro/robot/event") => ("200 OK", None),
        ("POST", "/v3/dev2pro/m7/work/status/upload/proto") => {
            static_body = uploads.record_ack.body();
            ("200 OK", None)
        }
        ("POST", "/v1/dev2pro/m7/work/status/upload" | "/v1/ota/status/update") => {
            ("200 OK", Some(json!({"msg":"OK","code":"0"})))
        }
        ("POST", "/v1/dev2pro/m7/voice/check") => (
            "200 OK",
            Some(json!({"code":"0","data":"","md5":"","msg":"OK","nonce":nonce,"voiceId":""})),
        ),
        ("POST", "/package-management/v1/dev2pro/check") => (
            "200 OK",
            Some(json!({"code":"0","msg":"OK","nonce":nonce,"data":null})),
        ),
        ("POST", "/v1/ota/version/check") => {
            let body = parsed()?;
            let module = body.get("isModule").cloned().unwrap_or(json!("0"));
            (
                "200 OK",
                Some(
                    json!({"errorCode":"0","msg":"success","reason":"success","data":{"isModule":module,"hasNew":"0","md5":"","productName":"","sn8":"","url":"","version":"","forceUpdate":"","fwSign":"","sh256":"","rsaSign":""}}),
                ),
            )
        }
        ("POST", "/v1/dev/feedback/log/config") => ("200 OK", Some(json!({}))),
        ("POST", "/logService/v1/dev/event-tracking" | "/v1/dev2pro/cruise/list/points")
        | ("PUT", "/_valetudo/fileUpload") => ("200 OK", None),
        _ => {
            crate::unknown_requests::observe(method, path);
            ("404 Not Found", None)
        }
    };
    let response = Instant::now();
    let serialized = value.map(|v| v.to_string());
    let payload = serialized.as_deref().unwrap_or(static_body);
    if payload.is_empty() && status == "200 OK" {
        s.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: 0\r\n\r\n").await?;
    } else {
        s.write_all(format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",payload.len()).as_bytes()).await?;
        s.write_all(payload.as_bytes()).await?;
    }
    static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *TRACE.get_or_init(|| std::env::var("J15_EMULATION_TRACE").as_deref() == Ok("1")) {
        match (method, path, status) {
            ("POST", "/v1/biz/file/device/uploadFileUrl", "200 OK") => {
                eprintln!("emu: upload URL returned")
            }
            ("POST", "/sts/files/device-diagnoses", "200 OK") => {
                eprintln!("emu: diagnostic upload URL returned")
            }
            ("POST", "/v3/dev2pro/m7/work/status/upload/proto", "200 OK") => {
                eprintln!("emu: clean record acknowledged")
            }
            ("PUT", "/_valetudo/fileUpload", "200 OK") => eprintln!("emu: file PUT accepted"),
            _ => {}
        }
    }
    s.shutdown().await?;
    perf::stage(Stage::Response, response, 0, payload.len());
    perf::route(path, started, len, payload.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, tls};
    use tokio::io::duplex;

    async fn exchange(id: &Identity, request: &str) -> io::Result<String> {
        let (map, _) = watch::channel(None);
        let (_, state) = watch::channel(None);
        exchange_state(id, request, &map, &state).await
    }
    async fn exchange_state(
        id: &Identity,
        request: &str,
        map: &watch::Sender<Option<MapSnapshot>>,
        state: &watch::Receiver<Option<Snapshot>>,
    ) -> io::Result<String> {
        let (mut client, mut server) = duplex(65536);
        client.write_all(request.as_bytes()).await?;
        client.shutdown().await?;
        serve(
            &mut server,
            id,
            map,
            state,
            std::path::Path::new(""),
            &Uploads::default(),
        )
        .await?;
        let mut response = String::new();
        client.read_to_string(&mut response).await?;
        Ok(response)
    }
    #[tokio::test]
    async fn replays_observed_vendor_route_mix_with_negotiated_put() {
        let tmp = tempfile::tempdir().unwrap();
        let id = tls::load(&Config {
            demo: true,
            mqtt_bind: "127.0.0.1:0".parse().unwrap(),
            https_bind: "127.0.0.1:0".parse().unwrap(),
            tls_dir: tmp.path().into(),
        })
        .unwrap();
        let scenario: Value =
            serde_json::from_str(include_str!("../../../fixtures/scenarios/docked.json")).unwrap();
        let (_, state) = watch::channel(Some(Snapshot {
            status: "docked".into(),
            battery: 83,
            raw: Arc::from([]),
        }));
        let (map, _) = watch::channel(None);
        for (path, payload) in [
            (
                "part/upload",
                json!({"mapPart":"map","data":scenario["map_record"]}),
            ),
            (
                "list/mop/forbidden",
                json!({"data":"forbid_zone 1 1 2 2 1"}),
            ),
            ("list/forbidden", json!({"data":"forbid_zone 3 3 4 4 1"})),
            (
                "part/upload",
                json!({"mapPart":"ignored","data":{"synthetic":true}}),
            ),
        ] {
            let body = payload.to_string();
            let req = format!(
                "POST /v1/dev2pro/m7/map/{path} HTTP/1.1\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            assert!(
                exchange_state(&id, &req, &map, &state)
                    .await
                    .unwrap()
                    .starts_with("HTTP/1.1 200 OK")
            );
        }
        let rendered = map.borrow().as_ref().unwrap().json.clone();
        let entities = rendered["entities"].as_array().unwrap();
        for kind in ["no_mop_area", "no_go_area"] {
            assert!(entities.iter().any(|e| e["type"] == kind));
        }
        for (path, count) in [
            ("map/part/upload", 1323),
            ("map/list/map", 259),
            ("map/list/mop/forbidden", 185),
            ("map/list/forbidden", 178),
            ("map/list/virtual", 175),
            ("map/list/track", 65),
            ("map/list/adjacent", 3),
            ("map/list/partition", 2),
            ("map/list/3d", 1),
            ("map/part/get", 1),
        ] {
            let request =
                format!("POST /v1/dev2pro/m7/{path} HTTP/1.1\r\nContent-Length: 2\r\n\r\n{{}}");
            for _ in 0..count {
                let reply = exchange(&id, &request).await.unwrap();
                let (head, body) = reply.split_once("\r\n\r\n").unwrap();
                assert!(head.starts_with("HTTP/1.1 200 OK"));
                assert_eq!(
                    body,
                    if path == "map/part/get" {
                        r#"{"data":{}}"#
                    } else {
                        ""
                    }
                );
            }
        }
        for (method, path, count, body) in [
            (
                "GET",
                "/m7-server/actuator/health/ping",
                25,
                r#"{"status":"UP"}"#,
            ),
            ("POST", "/v3/dev2pro/robot/event", 9, ""),
            ("POST", "/v1/dev2pro/cruise/list/points", 177, ""),
        ] {
            for _ in 0..count {
                let reply = exchange(&id, &format!("{method} {path} HTTP/1.1\r\n\r\n"))
                    .await
                    .unwrap();
                assert!(reply.starts_with("HTTP/1.1 200 OK"));
                assert_eq!(reply.split_once("\r\n\r\n").unwrap().1, body);
            }
        }
        for kind in ["persistent", "rtc"] {
            let reply = exchange(
                &id,
                &format!("POST /v3/dev2pro/enc/{kind}/key HTTP/1.1\r\n\r\n"),
            )
            .await
            .unwrap();
            assert!(reply.starts_with("HTTP/1.1 200 OK"));
            let body: Value =
                serde_json::from_str(reply.split_once("\r\n\r\n").unwrap().1).unwrap();
            assert_eq!(
                body,
                json!({"code":"0","msg":"success","requestId":"0".repeat(32),
                "data":"bdEiySS/DuNs7FZXXNQwQu5iV3r/xcyOWcHivLL6N2By/Ra5Vd0saBQg98NnsSnL"})
            );
        }
        for _ in 0..20 {
            let reply=exchange(&id,"POST /v1/biz/file/device/uploadFileUrl HTTP/1.1\r\nHost: euprod.mzrobo.com\r\n\r\n").await.unwrap();
            let value: Value =
                serde_json::from_str(reply.split_once("\r\n\r\n").unwrap().1).unwrap();
            assert_eq!(value["code"], "0");
            let url = value["data"]["url"].as_str().unwrap();
            let path = url.strip_prefix("https://euprod.mzrobo.com").unwrap();
            assert!(
                path.strip_prefix("/_valetudo/fileUpload?ts=")
                    .unwrap()
                    .parse::<u64>()
                    .is_ok()
            );
            let reply = exchange(
                &id,
                &format!("PUT {path} HTTP/1.1\r\nContent-Length: 6\r\n\r\nrecord"),
            )
            .await
            .unwrap();
            assert!(reply.starts_with("HTTP/1.1 200 OK") && reply.ends_with("\r\n\r\n"));
        }
    }
    #[tokio::test]
    async fn provisions_with_expected_shape_and_serves_discovery_endpoints() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = Config {
            demo: true,
            mqtt_bind: "127.0.0.1:8883".parse().unwrap(),
            https_bind: "127.0.0.1:8443".parse().unwrap(),
            tls_dir: tmp.path().into(),
        };
        let id = tls::load(&cfg).unwrap();
        let cases = [
            ("POST", "/acl/device/register", r#"{"uuid":"simulated"}"#),
            ("GET", "/m7-server/actuator/health/ping", ""),
            ("POST", "/v3/dev2pro/login", ""),
            (
                "POST",
                "/v1/dev2pro/m7/map/part/get",
                r#"{"mapPart":"semantic_node_config"}"#,
            ),
            ("POST", "/v1/dev2pro/m7/map/part/get", "{}"),
            ("POST", "/v1/dev2pro/m7/map/part/upload", "{}"),
            ("POST", "/v1/biz/file/device/uploadFileUrl", "{}"),
            ("POST", "/sts/files/device-diagnoses", "{}"),
            ("POST", "/v3/dev2pro/m7/work/status/upload/proto", "record"),
            ("PUT", "/_valetudo/fileUpload?ts=123", "record"),
            ("POST", "/v3/dev2pro/ability", ""),
            ("POST", "/v3/dev2pro/robot/event", ""),
            ("POST", "/v1/dev2pro/m7/work/status/upload", ""),
            ("POST", "/v1/dev2pro/m7/voice/check", ""),
            ("POST", "/package-management/v1/dev2pro/check", ""),
            ("POST", "/v1/ota/version/check", "{}"),
            ("POST", "/v1/dev/feedback/log/config", ""),
            ("POST", "/logService/v1/dev/event-tracking", ""),
        ];
        for (method, path, body) in cases {
            let text=exchange(&id,&format!("{method} {path} HTTP/1.1\r\nHost: example.local:443\r\nNonce: synthetic\r\nContent-Length: {}\r\n\r\n{body}",body.len())).await.unwrap();
            let (headers, body) = text.split_once("\r\n\r\n").unwrap();
            assert!(headers.starts_with("HTTP/1.1 200"), "{path}");
            if path == "/v1/dev2pro/m7/map/part/get" {
                assert_eq!(
                    serde_json::from_str::<Value>(body).unwrap(),
                    json!({"data":{}})
                );
            }
            if matches!(
                path,
                "/v1/biz/file/device/uploadFileUrl" | "/sts/files/device-diagnoses"
            ) {
                let reply: Value = serde_json::from_str(body).unwrap();
                if path == "/sts/files/device-diagnoses" {
                    assert_eq!(reply["errorCode"], "0");
                    assert_eq!(
                        uuid::Uuid::parse_str(reply["nonce"].as_str().unwrap())
                            .unwrap()
                            .get_version_num(),
                        4
                    );
                } else {
                    assert_eq!(reply["code"], "0");
                }
                let url = reply["data"]["url"].as_str().unwrap();
                let timestamp = url
                    .strip_prefix("https://example.local/_valetudo/fileUpload?ts=")
                    .unwrap();
                assert!(timestamp.parse::<u64>().is_ok());
                let destination = url.strip_prefix("https://example.local").unwrap();
                let put = exchange(
                    &id,
                    &format!("PUT {destination} HTTP/1.1\r\nContent-Length: 4\r\n\r\ntest"),
                )
                .await
                .unwrap();
                assert_eq!(put.split_once("\r\n\r\n").unwrap().1, "");
                assert!(put.starts_with("HTTP/1.1 200 OK"));
            }
            if path == "/acl/device/register" {
                let value: Value = serde_json::from_str(body).unwrap();
                assert_eq!(value["data"]["deviceId"], "simulated");
                assert_eq!(value["data"]["mqttInfo"]["serverAddress"], "example.local");
                assert_eq!(value["data"]["mqttInfo"]["certificatePem"], id.client_cert);
                assert_eq!(value["data"]["mqttInfo"]["privateKey"], id.client_key);
                assert_ne!(id.client_cert, id.cert);
            }
        }
        assert!(
            exchange(&id, "GET /missing HTTP/1.1\r\n\r\n")
                .await
                .unwrap()
                .starts_with("HTTP/1.1 404")
        );
        let oversized = format!("GET / HTTP/1.1\r\nHost: {}", "a".repeat(9000));
        assert!(exchange(&id, &oversized).await.is_err());
        let large_body = format!("{{\"mapPart\":\"{}\"}}", "b".repeat(3000));
        assert!(
            exchange(
                &id,
                &format!(
                    "POST /v1/dev2pro/m7/map/part/get HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}",
                    large_body.len(),
                    large_body
                )
            )
            .await
            .unwrap()
            .starts_with("HTTP/1.1 200")
        );
        for req in [
            "GET /",
            "broken\r\n\r\n",
            "POST / HTTP/1.1\r\nContent-Length: x\r\n\r\n",
            "POST / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n",
            "POST / HTTP/1.1\r\nContent-Length: 2097153\r\n\r\n",
            "POST / HTTP/1.1\r\nContent-Length: 3\r\n\r\nx",
            "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
            "POST /acl/device/register HTTP/1.1\r\n\r\n",
        ] {
            assert!(exchange(&id, req).await.is_err());
        }
    }
}

#[cfg(test)]
mod capture_contract {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write;
    fn packed(bytes: &[u8]) -> String {
        let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
        z.write_all(bytes).unwrap();
        STANDARD.encode(z.finish().unwrap())
    }

    #[test]
    fn c5_envelope_with_fabricated_rooms_and_carpets_survives_grid_refresh() {
        // The owner withheld geometry. Only these counts, entity types and field shapes were observed.
        let record = format!(
            "info_map 1 0 0 5 2 {}",
            packed(&[
                170, 99, 99, 99, 99, 99, 1, 2, 3, 4, 5, 6, 7, 8, 9, 99, 99, 99
            ])
        );
        let (id, mut grid) = parse_grid(&record).unwrap();
        let mut carpets = vec![2, 7];
        for n in 0..7u8 {
            carpets.extend([n, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 2, 0, 1]);
        }
        grid.update_part("user_defined_carpet", &packed(&carpets), true)
            .unwrap();
        grid.map_reply(
            0x24,
            &crate::encode(3, &[0xaa, 1, 0x24, 1, 1, 0, 1, 0, 0, 0]).unwrap(),
            true,
        )
        .unwrap();
        let value = &grid.json;
        assert_eq!(value["pixelSize"], 5);
        assert_eq!(value["metaData"]["version"], 2);
        let layers = value["layers"].as_array().unwrap();
        assert_eq!(layers.len(), 10);
        assert_eq!(layers.iter().filter(|l| l["type"] == "wall").count(), 1);
        assert_eq!(layers.iter().filter(|l| l["type"] == "segment").count(), 9);
        assert!(
            layers
                .iter()
                .all(|l| l["dimensions"]["pixelCount"].is_number()
                    && l["compressedPixels"].is_array())
        );
        let entities = value["entities"].as_array().unwrap();
        assert_eq!(entities.iter().filter(|e| e["type"] == "carpet").count(), 7);
        assert_eq!(
            entities
                .iter()
                .filter(|e| e["type"] == "charger_location")
                .count(),
            1
        );
        assert_eq!(
            entities
                .iter()
                .filter(|e| e["type"] == "robot_position")
                .count(),
            1
        );
        assert_eq!(
            entities[0],
            json!({"__class":"PolygonMapEntity","type":"carpet","points":[5,0,15,0,15,5,5,5],"metaData":{"id":0}})
        );
        let (map, snap) = watch::channel(None);
        let previous = AtomicU64::new(0);
        publish_grid(&map, &previous, id, grid);
        publish_grid(&map, &previous, id, parse_grid(&record).unwrap().1);
        assert_eq!(
            snap.borrow().as_ref().unwrap().json["entities"]
                .as_array()
                .unwrap()
                .len(),
            9
        );
        publish_grid(&map, &previous, 2, parse_grid(&record).unwrap().1);
        assert_eq!(snap.borrow().as_ref().unwrap().json["entities"], json!([]));
        let mut grid = parse_grid(&record).unwrap().1;
        for bytes in [&[1, 0][..], &[2, 2, 0, 0]] {
            assert!(
                grid.update_part("user_defined_carpet", &packed(bytes), false)
                    .is_err()
            );
        }
        grid.update_part("user_defined_carpet", "", true).unwrap();
        assert_eq!(grid.json["entities"], json!([]));
    }

    #[test]
    fn february_marks_only_cell_100_as_unsegmented_floor() {
        let record = format!("info_map 2 0 0 4 0 {}", packed(&[170, 100, 101, 109, 99]));
        let (_, grid) = parse_grid(&record).unwrap();
        assert_eq!(grid.json["layers"][0]["compressedPixels"], json!([1, 0, 1]));
        assert_eq!(grid.json["metaData"]["totalLayerArea"], 50);
    }
}

#[cfg(test)]
mod perf_tests;
