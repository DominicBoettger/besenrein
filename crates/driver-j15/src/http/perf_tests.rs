use super::*;
use crate::{Config, tls};
use tokio::net::TcpStream;
use tokio_rustls::rustls::{client::Resumption, pki_types::ServerName};

fn request(path: &str, body: &str) -> String {
    let method = if path.contains("ping") {
        "GET"
    } else if path.starts_with("/_valetudo") {
        "PUT"
    } else {
        "POST"
    };
    format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

#[tokio::test]
async fn https_peer_closing_before_client_hello_is_counted() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = Config {
        demo: true,
        https_bind: "127.0.0.1:0".parse().unwrap(),
        mqtt_bind: "127.0.0.1:0".parse().unwrap(),
        tls_dir: dir.path().into(),
    };
    let acceptor = tls::load(&cfg).unwrap().acceptor().unwrap();
    let listener = TcpListener::bind(cfg.https_bind).await.unwrap();
    let count = || {
        crate::tls_io::parameters()["handshakeFailures"]["https"]["earlyClose"]
            .as_u64()
            .unwrap()
    };
    let previous = count();
    drop(
        TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap(),
    );
    let (socket, _) = listener.accept().await.unwrap();
    assert!(tls::handshake(&acceptor, socket, true).await.is_err());
    assert!(count() > previous);
}

fn grids() -> Vec<String> {
    serde_json::from_str(include_str!(
        "../../../../fixtures/synthetic/idle-upload-grids.json"
    ))
    .unwrap()
}

fn workload(grid: &str) -> Vec<(usize, String)> {
    let part = json!({"mapPart":"map","data":grid}).to_string();
    let map = json!({"data":grid}).to_string();
    [
        (1323, "/v1/dev2pro/m7/map/part/upload", part.as_str()),
        (259, "/v1/dev2pro/m7/map/list/map", map.as_str()),
        (
            185,
            "/v1/dev2pro/m7/map/list/mop/forbidden",
            r#"{"data":"forbid_zone 1 1 2 2 1"}"#,
        ),
        (
            178,
            "/v1/dev2pro/m7/map/list/forbidden",
            r#"{"data":"forbid_zone 2 2 3 3 1"}"#,
        ),
        (177, "/v1/dev2pro/cruise/list/points", "{}"),
        (
            175,
            "/v1/dev2pro/m7/map/list/virtual",
            r#"{"data":"line 0 0 1 1 1"}"#,
        ),
        (65, "/v1/dev2pro/m7/map/list/track", r#"{"data":""}"#),
        (25, "/m7-server/actuator/health/ping", ""),
        (20, "/v1/biz/file/device/uploadFileUrl", "{}"),
        (20, "/_valetudo/fileUpload?ts=1", "synthetic"),
        (9, "/v3/dev2pro/robot/event", "event"),
        (3, "/v1/dev2pro/m7/map/list/adjacent", "{}"),
        (2, "/v1/dev2pro/m7/map/list/partition", "{}"),
        (1, "/v1/dev2pro/m7/map/list/3d", "{}"),
        (1, "/v1/dev2pro/m7/map/part/get", "{}"),
    ]
    .into_iter()
    .map(|(count, path, body)| (count, request(path, body)))
    .collect()
}
fn rss() -> usize {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|l| {
            l.strip_prefix("VmRSS:")?
                .split_whitespace()
                .next()?
                .parse::<usize>()
                .ok()
        })
        .unwrap()
        * 1024
}

#[tokio::test(start_paused = true)]
#[ignore = "Isolated native release RSS and virtual-clock gate"]
async fn vendor_https_soak() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = Config {
        demo: true,
        https_bind: "127.0.0.1:0".parse().unwrap(),
        mqtt_bind: "127.0.0.1:0".parse().unwrap(),
        tls_dir: dir.path().into(),
    };
    let identity = tls::load(&cfg).unwrap();
    let tls = identity.acceptor().unwrap();
    let resume = tls::simulator_connector(dir.path()).unwrap();
    let mut full = resume.config().as_ref().clone();
    full.resumption = Resumption::disabled();
    let full = tokio_rustls::TlsConnector::from(Arc::new(full));
    let listener = TcpListener::bind(cfg.https_bind).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let rooms = cfg.room_file();
    let uploads = Uploads::default();
    let (map, _) = watch::channel(None);
    let (_device, state) = watch::channel(Some(Snapshot {
        status: "docked".into(),
        battery: 80,
        raw: Arc::from([]),
    }));
    let mix = workload(&grids()[0]);
    let count: usize = mix.iter().map(|r| r.0).sum();
    let mut peak = 0;
    let mut low = usize::MAX;
    let mut high = 0;
    for i in 0..(4 * count) {
        // Spread route types throughout each cycle with a coprime stride.
        let mut slot = i * 101 % count;
        let request = &mix
            .iter()
            .find(|(weight, _)| {
                if slot < *weight {
                    true
                } else {
                    slot -= weight;
                    false
                }
            })
            .unwrap()
            .1;
        let server = async {
            let (socket, _) = listener.accept().await.unwrap();
            socket.set_nodelay(true).unwrap();
            let mut stream = tls::handshake(&tls, socket, true).await.unwrap();
            serve(&mut stream, &identity, &map, &state, &rooms, &uploads)
                .await
                .unwrap();
        };
        let client = async {
            let socket = TcpStream::connect(addr).await.unwrap();
            socket.set_nodelay(true).unwrap();
            let connector = if i < 3 { &resume } else { &full };
            let mut stream = connector
                .connect(ServerName::try_from("localhost").unwrap(), socket)
                .await
                .unwrap();
            stream.write_all(request.as_bytes()).await.unwrap();
            let mut out = Vec::new();
            stream.read_to_end(&mut out).await.unwrap();
            assert!(out.starts_with(b"HTTP/1.1 200"));
        };
        tokio::join!(client, server);
        tokio::time::advance(Duration::from_nanos(10_000_000_000 / 7)).await;
        if i % 128 == 0 {
            let sample = rss();
            peak = peak.max(sample);
            if i >= count {
                low = low.min(sample);
                high = high.max(sample);
            }
        }
    }
    let stats = perf::report();
    let tls = &stats["negotiatedTls"];
    assert!(tls["serverChainDerBytes"].as_u64().unwrap() > 0);
    for key in ["cipher", "protocol", "keyExchange"] {
        assert!(tls["https"][key].is_string());
    }
    let sum: u64 = stats["routes"]
        .as_object()
        .unwrap()
        .values()
        .map(|v| v["count"].as_u64().unwrap())
        .sum();
    assert_eq!(sum, (4 * count) as u64);
    assert_eq!(stats["stages"]["tlsResumed"]["count"], 2);
    assert_eq!(stats["stages"]["tlsFull"]["count"], sum - 2);
    assert!(stats["mapPartsSkipped"].as_u64().unwrap() > 7000);
    assert!(
        uploads
            .cache
            .lock()
            .await
            .signatures
            .iter()
            .flatten()
            .count()
            <= PARTS.len()
    );
    println!(
        "HTTPS connections {sum}, map applied {}, skipped {}, peakRSS {peak}, steadyRange {}",
        stats["mapPartsApplied"],
        stats["mapPartsSkipped"],
        high - low
    );
    assert!(peak <= 25_000_000 && high - low <= 1_000_000);
}

#[tokio::test]
async fn grid_cache_tracks_room_metadata_and_freshness() {
    let dir = tempfile::tempdir().unwrap();
    let rooms = dir.path().join("rooms");
    let uploads = Uploads::default();
    let (map, mut changes) = watch::channel(None);
    let (device, state) = watch::channel(Some(Snapshot {
        status: "docked".into(),
        battery: 80,
        raw: Arc::from([]),
    }));
    let scenario: Value =
        serde_json::from_str(include_str!("../../../../fixtures/scenarios/docked.json")).unwrap();
    let grid = scenario["map_record"].as_str().unwrap();
    uploads.apply(0, grid, &map, &state, &rooms).await;
    changes.borrow_and_update();
    uploads.apply(0, grid, &map, &state, &rooms).await;
    assert!(!changes.has_changed().unwrap());
    std::fs::write(&rooms, r#"{"rooms":[{"id":1,"name":"Test"}]}"#).unwrap();
    uploads.apply(0, grid, &map, &state, &rooms).await;
    assert!(changes.has_changed().unwrap());
    let live = device.send_replace(None);
    map.send_replace(None);
    uploads.apply(0, grid, &map, &state, &rooms).await;
    assert!(map.borrow().is_none());
    device.send_replace(live);
    uploads.apply(0, grid, &map, &state, &rooms).await;
    assert!(map.borrow().is_some());
}

// Small fixed input for instruction and allocation counting with Valgrind.
#[tokio::test]
#[ignore = "Run in isolation under Callgrind or DHAT"]
async fn repeated_grid_work() {
    let dir = tempfile::tempdir().unwrap();
    let (map, _) = watch::channel(None);
    let (_device, state) = watch::channel(Some(Snapshot {
        status: "docked".into(),
        battery: 80,
        raw: Arc::from([]),
    }));
    let input: Value =
        serde_json::from_str(include_str!("../../../../fixtures/scenarios/driving.json")).unwrap();
    let mut uploads = Uploads::default();
    let cold = std::env::var_os("J15_BENCH_COLD_GRID").is_some();
    for _ in 0..128 {
        if cold {
            uploads = Uploads::default();
        }
        uploads
            .apply(
                0,
                input["map_record"].as_str().unwrap(),
                &map,
                &state,
                dir.path(),
            )
            .await;
    }
    let report = perf::report();
    assert_eq!(
        report["mapPartsApplied"].as_u64().unwrap() + report["mapPartsSkipped"].as_u64().unwrap(),
        128
    );
}

#[tokio::test]
#[ignore = "Offline HTTP-only allocation control"]
async fn plaintext_route_control() {
    let dir = tempfile::tempdir().unwrap();
    let config = Config {
        demo: true,
        https_bind: "127.0.0.1:0".parse().unwrap(),
        mqtt_bind: "127.0.0.1:0".parse().unwrap(),
        tls_dir: dir.path().into(),
    };
    let identity = tls::load(&config).unwrap();
    let (map, _) = watch::channel(None);
    let (_device, state) = watch::channel(Some(Snapshot {
        status: "docked".into(),
        battery: 80,
        raw: Arc::from([]),
    }));
    let uploads = Uploads::default();
    let mixes: Vec<_> = grids().iter().map(|grid| workload(grid)).collect();
    let routes: Vec<_> = mixes[0]
        .iter()
        .enumerate()
        .flat_map(|(index, (weight, _))| std::iter::repeat_n(index, *weight))
        .collect();
    let mut samples = Vec::new();
    for i in 0..routes.len() * 4 {
        let request = &mixes[(i / 128) % mixes.len()][routes[i * 101 % routes.len()]].1;
        let (mut client, mut server) = tokio::io::duplex(8192);
        let response = async {
            client.write_all(request.as_bytes()).await.unwrap();
            let mut reply = vec![0; 512];
            let n = client.read(&mut reply).await.unwrap();
            assert!(reply[..n].starts_with(b"HTTP/1.1 200"));
        };
        let rooms = config.room_file();
        let ((), result) = tokio::join!(
            response,
            serve(&mut server, &identity, &map, &state, &rooms, &uploads)
        );
        result.unwrap();
        if i % 256 == 0 {
            samples.push(rss());
        }
    }
    println!("Plain HTTP handler (client and server in process) RSS bytes: {samples:?}");
    assert!(map.borrow().is_some());
}

#[tokio::test]
async fn completed_record_acknowledgements_survive_tls_reconnect() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = Config {
        demo: true,
        https_bind: "127.0.0.1:0".parse().unwrap(),
        mqtt_bind: "127.0.0.1:0".parse().unwrap(),
        tls_dir: dir.path().into(),
    };
    let identity = tls::load(&cfg).unwrap();
    let acceptor = identity.acceptor().unwrap();
    let connector = tls::simulator_connector(dir.path()).unwrap();
    let listener = TcpListener::bind(cfg.https_bind).await.unwrap();
    let (map, _) = watch::channel(None);
    let (_, state) = watch::channel(None);
    let rooms = cfg.room_file();
    for (setting, expected) in [
        (None, r#"{"code":"0","msg":"OK"}"#),
        (Some("numeric-data"), r#"{"code":0,"msg":"OK","data":{}}"#),
    ] {
        let uploads = Uploads {
            record_ack: RecordAck::from_setting(setting),
            ..Default::default()
        };
        for _ in 0..2 {
            let client = async {
                let sock = TcpStream::connect(listener.local_addr().unwrap())
                    .await
                    .unwrap();
                let mut stream = connector
                    .connect(ServerName::try_from("localhost").unwrap(), sock)
                    .await
                    .unwrap();
                stream.write_all(b"POST /v3/dev2pro/m7/work/status/upload/proto HTTP/1.1\r\nContent-Length: 3\r\n\r\n\x0a\x01x").await.unwrap();
                let mut response = String::new();
                stream.read_to_string(&mut response).await.unwrap();
                assert_eq!(
                    response,
                    format!(
                        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{expected}",
                        expected.len()
                    )
                );
            };
            let server = async {
                let (sock, _) = listener.accept().await.unwrap();
                let mut stream = acceptor.accept(sock).await.unwrap();
                serve(&mut stream, &identity, &map, &state, &rooms, &uploads)
                    .await
                    .unwrap();
            };
            tokio::join!(server, client);
        }
    }
}
