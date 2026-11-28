#![forbid(unsafe_code)]

#[cfg(feature = "mimalloc")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod admin;
mod advertise;
mod commands;
mod config;
mod diagnostics;
mod discovery;
use besenrein_api::identity;
mod map;
mod mqtt;
mod ntp;
mod pressure;
mod status;
mod update;
mod web;

use axum::Router;
use besenrein_api::{AccessPolicy, protect};
use besenrein_firmware::{Driver, RobotDriver};
use config::{Settings, invalid};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Read, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{net::TcpListener, sync::watch, time};

fn read_limited(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(max + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(invalid("File exceeds size limit"));
    }
    Ok(bytes)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().ok_or(invalid("Missing parent directory"))?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    fs::File::open(parent)?.sync_all()
}

fn dnd_active(value: &Value, now: u32) -> Option<bool> {
    if !value["enabled"].as_bool()? {
        return Some(false);
    }
    let minutes = |v: &Value| -> Option<u32> {
        let h = v["hour"].as_u64()?;
        let m = v["minute"].as_u64()?;
        if h > 23 || m > 59 {
            return None;
        }
        Some((h * 60 + m) as u32)
    };
    let start = minutes(&value["start"])?;
    let end = minutes(&value["end"])?;
    Some(if start >= end {
        now >= start || now < end
    } else {
        now >= start && now < end
    })
}

async fn heartbeat(
    ctx: mqtt::Context,
    connected: watch::Receiver<bool>,
    path: PathBuf,
) -> io::Result<()> {
    let mut timer = time::interval(Duration::from_secs(5));
    loop {
        timer.tick().await;
        pressure::sample();
        admin::sample_log_readers();
        let fresh = ctx.state.borrow().is_some();
        let docked = ctx
            .state
            .borrow()
            .as_ref()
            .is_some_and(|s| Driver::status(s) == "docked");
        let config = if docked {
            time::timeout(
                Duration::from_secs(2),
                mqtt::read_api(
                    &ctx.router,
                    "/api/v2/robot/capabilities/DoNotDisturbCapability",
                ),
            )
            .await
            .ok()
            .flatten()
        } else {
            None
        };
        let now = jiff::Zoned::now();
        let dnd = config.and_then(|v| dnd_active(&v, now.hour() as u32 * 60 + now.minute() as u32));
        let live = fresh && ctx.state.borrow().is_some();
        let quiet_until = Driver::quiet_deadline(&ctx.quiet, &now, live && dnd.is_some());
        let report = json!({"firmware":live,"poll":live,"mqtt":*connected.borrow(),"docked":live&&docked,"idle":live&&docked,"dnd":dnd.unwrap_or(true),"quietUntil":quiet_until});
        write_atomic(&path, &serde_json::to_vec(&report)?)?;
    }
}

fn interface_networks(status: &str) -> Vec<ipnet::IpNet> {
    status
        .lines()
        .take(128)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let address = std::net::Ipv6Addr::from(u128::from_str_radix(fields.next()?, 16).ok()?);
            fields.next()?;
            let width = u8::from_str_radix(fields.next()?, 16).ok()?;
            if width == 0 {
                return None;
            }
            ipnet::Ipv6Net::new(address, width)
                .ok()
                .map(|net| net.trunc().into())
        })
        .collect()
}

fn access(cfg: &Value) -> io::Result<AccessPolicy> {
    let auth = &cfg["webserver"]["basicAuth"];
    let basic_auth = if auth["enabled"] == true {
        Some((
            auth["username"]
                .as_str()
                .ok_or(invalid("Missing web username"))?
                .to_owned(),
            auth["password"]
                .as_str()
                .ok_or(invalid("Missing web password"))?
                .to_owned(),
        ))
    } else {
        None
    };
    Ok(AccessPolicy {
        block_external: cfg["webserver"]["blockExternalAccess"]
            .as_bool()
            .unwrap_or(true),
        local_networks: interface_networks(&String::from_utf8_lossy(
            &read_limited("/proc/net/if_inet6".as_ref(), 16_384).unwrap_or_default(),
        )),
        basic_auth,
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Grid decoding and filesystem operations share one background worker.
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()?
        .block_on(run())
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    if let Ok(parent) = env::var("J15_SUPERVISOR_PID") {
        rustix::process::set_parent_process_death_signal(Some(rustix::process::Signal::KILL))?;
        if rustix::process::getppid().map(|p| p.as_raw_nonzero().get()) != Some(parent.parse()?) {
            return Err(invalid("Supervisor exited during startup").into());
        }
    }
    Driver::initialize_metrics();
    let demo = env::var("MIDEA_DEMO").as_deref() == Ok("1");
    let root = env::var_os("J15_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/userdata/j15".into());
    let cfg = Arc::new(Settings::load(demo, &root.join("config.json"))?);
    if env::args().nth(1).as_deref() == Some("migrate-identity") {
        if cfg.id.is_empty() {
            return Err(invalid(identity::UNAVAILABLE).into());
        }
        let mut document = cfg.document.clone();
        document["mqtt"]["identity"]["identifier"] = json!(cfg.id);
        admin::persist(&root.join("config.json"), &document)?;
        return Ok(());
    }
    if env::args().nth(1).as_deref() == Some("clear-extension-discovery") {
        mqtt::clear_extensions(&cfg).await?;
        return Ok(());
    }
    // Mark this particular release as supporting the restore subcommand. Older
    // service binaries ignore CLI arguments and would launch a second service.
    let current = root.join("current");
    if current.join("service").canonicalize().ok() == Some(env::current_exe()?) {
        let marker = current.join("supports-discovery-cleanup");
        if !marker.exists() {
            fs::write(marker, b"1")?;
        }
    }
    admin::initialize_log(&cfg.document["logLevel"]);
    let port = cfg
        .document
        .pointer("/webserver/port")
        .and_then(Value::as_u64)
        .unwrap_or(80);
    let addr: SocketAddr = env::var("J15_HTTP_BIND")
        .unwrap_or_else(|_| format!("[::]:{port}"))
        .parse()?;
    if demo && !addr.ip().is_loopback() {
        return Err(invalid("Demo HTTP must bind loopback").into());
    }
    fs::create_dir_all(&root)?;
    let _ = fs::write("/proc/self/oom_score_adj", b"666");
    let link = Driver::connect().await?;
    let state = Driver::states(&link);
    let map = Driver::maps(&link);
    let ui = env::var_os("J15_UI_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("current/ui"));
    let path = env::var_os("J15_HEALTH_FILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/tmp/j15-health.json".into());
    let update_file = path.with_file_name("j15-update.json");
    let listener = TcpListener::bind(addr).await?;
    let (reload, mut reconfigure) = watch::channel(());
    let quiet = Driver::quiet(&root, &link)?;
    let (platform, peer) = Driver::platform();
    let (api, event_updates) =
        besenrein_api::router_with_quiet(link, &root, ui, platform, peer, quiet.clone())?;
    let router: Router = api
        .nest(
            "/api/v2",
            admin::routes(&root, &cfg, listener.local_addr()?.port(), reload, demo),
        )
        .merge(update::routes(update_file.clone()))
        .merge(ntp::routes(
            &root,
            &cfg.document["ntpClient"],
            !demo && cfg.document.get("embedded") != Some(&Value::Bool(false)),
        )?);
    let ctx = mqtt::Context {
        quiet,
        config: cfg.clone(),
        update_file,
        event_updates,
        state,
        map,
        root,
        router: router.clone(),
    };
    let app = protect(
        router.layer(axum::middleware::from_fn(pressure::guard)),
        access(&cfg.document)?,
    );
    let _advertisement = if !demo
        && cfg.document.get("embedded") != Some(&Value::Bool(false))
        && advertise::enabled(&cfg.document)
    {
        match advertise::Advertisement::start(&cfg, listener.local_addr()?.port()) {
            Ok(handle) => Some(handle),
            Err(_) => {
                admin::log("warn", "Local service advertisement unavailable");
                None
            }
        }
    } else {
        None
    };
    let (online, connected) = watch::channel(false);
    if cfg.mqtt && cfg.id.is_empty() {
        admin::log("error", identity::UNAVAILABLE);
    } else if cfg.mqtt {
        tokio::spawn(mqtt::run(ctx.clone(), online));
    }

    admin::log("info", "Service started");
    let serve = web::serve(listener, app);
    tokio::select! {r=serve=>r?,r=heartbeat(ctx,connected,path)=>r?,_=tokio::signal::ctrl_c()=>{},
    result=reconfigure.changed()=>{
        result?;
        // Flush the successful settings response before replacing this process image.
        time::sleep(Duration::from_millis(250)).await;
        use std::os::unix::process::CommandExt;
        return Err(std::process::Command::new("/proc/self/exe").exec().into());
    }}
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ipv6_access_is_limited_to_on_link_prefixes() {
        let nets = interface_networks(
            "20010db8000100020000000000000001 02 40 00 80 eth0\ninvalid\n00000000000000000000000000000000 01 00 00 00 any",
        );
        assert_eq!(
            nets,
            vec!["2001:db8:1:2::/64".parse::<ipnet::IpNet>().unwrap()]
        );
    }
    #[test]
    fn overnight_quiet_hours_are_half_open() {
        let cfg =
            json!({"enabled":true,"start":{"hour":22,"minute":0},"end":{"hour":8,"minute":0}});
        for (t, want) in [
            (0, true),
            (479, true),
            (480, false),
            (1319, false),
            (1320, true),
        ] {
            assert_eq!(dnd_active(&cfg, t), Some(want));
        }
        assert_eq!(dnd_active(&json!({}), 0), None);
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests_extended;
