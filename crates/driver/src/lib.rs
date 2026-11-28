//! Build-time robot integration contract. Model-specific transport and command
//! handlers stay behind the router and publish state through the existing link.
#![forbid(unsafe_code)]
use axum::Router;
use serde_json::Value;
use std::{
    io,
    net::SocketAddr,
    path::{Path, PathBuf},
};
use tokio::sync::watch;

pub mod identity;
pub mod metrics;

pub const SERVICE_VERSION: &str = match option_env!("J15_BUILD_VERSION") {
    Some(value) => value,
    None => env!("CARGO_PKG_VERSION"),
};

/// Marks capability requests originating at the local MQTT bridge.
#[derive(Clone, Copy)]
pub struct BrokerCommand;

pub trait RobotDriver {
    type Link;
    type Snapshot: Clone + Eq;
    type Map: Clone;
    type Quiet: Clone;
    fn states(link: &Self::Link) -> watch::Receiver<Option<Self::Snapshot>>;
    fn maps(link: &Self::Link) -> watch::Receiver<Option<Self::Map>>;
    fn status(state: &Self::Snapshot) -> &str;
    fn map_json(map: &Self::Map) -> &std::sync::Arc<Value>;
    fn quiet(data: &Path, link: &Self::Link) -> io::Result<Self::Quiet>;
    fn quiet_settings(control: &Self::Quiet) -> (bool, u8);
    fn quiet_deadline(control: &Self::Quiet, now: &jiff::Zoned, dnd_known: bool) -> i64;
    fn platform() -> (PathBuf, SocketAddr);
    fn initialize_metrics();
    fn mqtt_published(start: std::time::Instant, bytes: usize);
    const MODEL: &'static str;
    const MANUFACTURER: &'static str;
    const DISCOVERY_MODEL: &'static str;
    /// Stable HA identifier suffix and display name of the monitored firmware client.
    const GUARD_SENSOR: (&'static str, &'static str);
    const DISCOVERY_TEMPLATE: &'static str;
    const OPTIONAL_CAPABILITIES: &'static [&'static str];

    /// Start the model's local transport using its persisted configuration.
    fn connect() -> impl Future<Output = io::Result<Self::Link>>;
    /// Construct handlers for the robot contract, including firmware operations.
    fn routes(
        link: Self::Link,
        data: &Path,
        platform: PathBuf,
        peer: SocketAddr,
        quiet: Self::Quiet,
    ) -> io::Result<(Router, watch::Receiver<()>)>;
    fn attributes(state: &Self::Snapshot) -> Vec<Value>;
    fn status_topics(state: &Self::Snapshot, put: impl FnMut(&str, String));
    fn guard_report() -> Option<Value>;
}
