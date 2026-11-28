//! Modified Rust adaptation of Valetudo protocol or compatibility behavior. See NOTICE.
#![forbid(unsafe_code)]

mod cloud;
mod codec;
mod http;
mod map;
mod obstacles;
pub mod perf;
mod sim_drive;
mod sim_map;
mod sim_settings;
pub mod simulator;
mod tls;
mod tls_io;
pub mod unknown_requests;
mod wire;

pub use cloud::{Command, Link, start};
pub use codec::{Frame, Snapshot, decode, encode, work_command};
pub use map::{MapSnapshot, parse_map};
pub use tls::accepted_handshakes;

use std::{env, io, net::SocketAddr, path::PathBuf};

#[derive(Clone, Debug)]
pub struct Config {
    pub mqtt_bind: SocketAddr,
    pub https_bind: SocketAddr,
    pub tls_dir: PathBuf,
    pub demo: bool,
}

impl Config {
    fn room_file(&self) -> PathBuf {
        if self.demo {
            self.tls_dir.join("simulated-rooms.json")
        } else {
            PathBuf::from("/oem/slam/room_cfg02.settings")
        }
    }

    pub fn from_env() -> io::Result<Self> {
        let bind = |key, default: &str| -> io::Result<SocketAddr> {
            let addr: SocketAddr = env::var(key)
                .unwrap_or_else(|_| default.to_owned())
                .parse()
                .map_err(|_| invalid("Invalid local cloud address"))?;
            if !addr.ip().is_loopback() {
                return Err(invalid("The firmware cloud requires a loopback address"));
            }
            Ok(addr)
        };
        Ok(Self {
            mqtt_bind: bind("MIDEA_MQTT_BIND", "127.0.13.37:8883")?,
            https_bind: bind("MIDEA_HTTPS_BIND", "127.0.13.37:443")?,
            tls_dir: env::var_os("MIDEA_TLS_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| "/userdata/midea-service/tls".into()),
            demo: env::var("MIDEA_DEMO").as_deref() == Ok("1"),
        })
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

mod robot;
use besenrein_driver::RobotDriver;
pub use robot::quiet;

/// Eureka J15 Max Ultra, firmware V6.65.529.
pub struct J15;
impl RobotDriver for J15 {
    type Link = Link;
    type Snapshot = Snapshot;
    type Map = MapSnapshot;
    type Quiet = quiet::Quiet;
    fn states(link: &Link) -> tokio::sync::watch::Receiver<Option<Snapshot>> {
        link.state.clone()
    }
    fn maps(link: &Link) -> tokio::sync::watch::Receiver<Option<MapSnapshot>> {
        link.map.clone()
    }
    fn status(state: &Snapshot) -> &str {
        &state.status
    }
    fn map_json(map: &MapSnapshot) -> &std::sync::Arc<serde_json::Value> {
        &map.json
    }
    fn quiet(data: &std::path::Path, link: &Link) -> io::Result<Self::Quiet> {
        quiet::Quiet::open(data, link.state.clone(), link.commands.clone())
    }
    fn quiet_settings(control: &Self::Quiet) -> (bool, u8) {
        let schedule = control.schedule();
        (schedule.enabled, schedule.quiet_volume)
    }
    fn quiet_deadline(control: &Self::Quiet, now: &jiff::Zoned, dnd_known: bool) -> i64 {
        control.permit_until(now, dnd_known)
    }
    fn platform() -> (PathBuf, SocketAddr) {
        let root = env::var_os("MIDEA_EMBEDDED_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| "/".into());
        (root, "127.0.0.1:9999".parse().unwrap())
    }
    fn initialize_metrics() {
        perf::initialize();
    }
    fn mqtt_published(start: std::time::Instant, bytes: usize) {
        perf::stage(perf::Stage::MqttPublish, start, 0, bytes);
    }

    const MODEL: &'static str = "J15 Max Ultra";
    const MANUFACTURER: &'static str = "Eureka";
    const DISCOVERY_MODEL: &'static str = "Eureka J15 Max Ultra";
    const GUARD_SENSOR: (&'static str, &'static str) =
        ("iot_node_healthy", "Firmware client (iot_node) healthy");
    const DISCOVERY_TEMPLATE: &'static str =
        include_str!("../../../fixtures/source-derived/discovery.json");
    const OPTIONAL_CAPABILITIES: &'static [&'static str] = &[
        "SpeakerVolumeControlCapability",
        "CarpetModeControlCapability",
        "CarpetSensorModeControlCapability",
        "ObstacleAvoidanceControlCapability",
        "PetObstacleAvoidanceControlCapability",
        "KeyLockCapability",
        "CurrentStatisticsCapability",
    ];
    async fn connect() -> io::Result<Link> {
        start(Config::from_env()?).await
    }
    fn routes(
        link: Link,
        data: &std::path::Path,
        platform: PathBuf,
        peer: SocketAddr,
        quiet: quiet::Quiet,
    ) -> io::Result<(axum::Router, tokio::sync::watch::Receiver<()>)> {
        robot::router_with_quiet(link, data, platform, peer, quiet)
    }
    fn attributes(state: &Snapshot) -> Vec<serde_json::Value> {
        robot::attributes(state)
    }
    fn guard_report() -> Option<serde_json::Value> {
        robot::vendor_guard_report()
    }
    fn status_topics(state: &Snapshot, mut put: impl FnMut(&str, String)) {
        let data = &state.raw;
        if data.len() >= 37 {
            let area = (u32::from(data[22] & 15) * 256 + u32::from(data[9])) * 10_000;
            let duration = (u32::from(data[22] >> 4) * 256 + u32::from(data[14])) * 60;
            put("CurrentStatisticsCapability/area", area.to_string());
            put("CurrentStatisticsCapability/time", duration.to_string());
            put("SpeakerVolumeControlCapability/value", data[11].to_string());
            for (name, index, bit) in [
                ("KeyLockCapability", 45, 1),
                ("PetObstacleAvoidanceControlCapability", 50, 128),
                ("ObstacleAvoidanceControlCapability", 68, 8),
            ] {
                if let Some(v) = data.get(index) {
                    put(
                        &format!("{name}/enabled"),
                        if v & bit != 0 { "ON" } else { "OFF" }.into(),
                    );
                }
            }
        }
    }
}
