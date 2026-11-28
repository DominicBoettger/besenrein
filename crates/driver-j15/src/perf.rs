//! Fixed-cardinality counters. Request paths, payloads and credentials are never stored.
pub use besenrein_driver::metrics::{Cache, active, occupancy, service_caches};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

const ROUTES: &[&str] = &[
    "/m7-server/actuator/health/ping",
    "/acl/device/register",
    "/v1/dev2pro/m7/map/part/get",
    "/v1/dev2pro/m7/map/list/adjacent",
    "/v1/dev2pro/m7/map/list/partition",
    "/v1/dev2pro/m7/map/list/3d",
    "/v1/dev2pro/m7/map/list/map",
    "/v1/dev2pro/m7/map/list/track",
    "/v1/dev2pro/m7/map/list/virtual",
    "/v1/dev2pro/m7/map/list/forbidden",
    "/v1/dev2pro/m7/map/list/mop/forbidden",
    "/v1/dev2pro/m7/map/list/semantic_data",
    "/v1/dev2pro/m7/map/list/user_defined_carpet",
    "/v1/dev2pro/m7/map/part/upload",
    "/v1/biz/file/device/uploadFileUrl",
    "/sts/files/device-diagnoses",
    "/_valetudo/fileUpload",
    "/v3/dev2pro/enc/persistent/key",
    "/v3/dev2pro/enc/rtc/key",
    "/v3/dev2pro/login",
    "/v3/dev2pro/ability",
    "/v3/dev2pro/robot/event",
    "/v3/dev2pro/m7/work/status/upload/proto",
    "/v1/dev2pro/m7/work/status/upload",
    "/v1/ota/status/update",
    "/v1/dev2pro/m7/voice/check",
    "/package-management/v1/dev2pro/check",
    "/v1/ota/version/check",
    "/v1/dev/feedback/log/config",
    "/logService/v1/dev/event-tracking",
    "/v1/dev2pro/cruise/list/points",
    "other",
];

#[derive(Clone, Copy, Default, Serialize)]
struct Bytes {
    min: u64,
    max: u64,
    sum: u64,
}
impl Bytes {
    fn add(&mut self, n: u64, first: bool) {
        self.min = if first { n } else { self.min.min(n) };
        self.max = self.max.max(n);
        self.sum = self.sum.saturating_add(n);
    }
}
#[derive(Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Metric {
    count: u64,
    total_us: u64,
    max_us: u64,
    request_bytes: Bytes,
    response_bytes: Bytes,
}
impl Metric {
    fn add(&mut self, elapsed: Duration, input: u64, output: u64) {
        self.request_bytes.add(input, self.count == 0);
        self.response_bytes.add(output, self.count == 0);
        self.count = self.count.saturating_add(1);
        let us = u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX);
        self.total_us = self.total_us.saturating_add(us);
        self.max_us = self.max_us.max(us);
    }
}
static ROUTE_STATS: Mutex<[Metric; ROUTES.len()]> =
    Mutex::new([const { Metric::empty() }; ROUTES.len()]);
impl Metric {
    const fn empty() -> Self {
        let zero = Bytes {
            min: 0,
            max: 0,
            sum: 0,
        };
        Self {
            count: 0,
            total_us: 0,
            max_us: 0,
            request_bytes: zero,
            response_bytes: zero,
        }
    }
}
pub fn route(path: &str, start: Instant, input: usize, output: usize) {
    let slot = ROUTES
        .iter()
        .position(|p| *p == path)
        .unwrap_or(ROUTES.len() - 1);
    ROUTE_STATS.lock().unwrap()[slot].add(start.elapsed(), input as u64, output as u64);
}

#[derive(Clone, Copy)]
pub enum Stage {
    Accept,
    TlsFull,
    TlsResumed,
    Read,
    Decode,
    Map,
    Response,
    MqttPublish,
    TlsFailed,
    FirmwarePublish,
    GridInflate,
}
const STAGES: [&str; 11] = [
    "acceptDispatch",
    "tlsFull",
    "tlsResumed",
    "read",
    "decode",
    "map",
    "response",
    "mqttPublish",
    "tlsFailed",
    "firmwarePublish",
    "gridInflate",
];
static PHASE: Mutex<[Metric; STAGES.len()]> = Mutex::new([Metric::empty(); STAGES.len()]);
pub fn stage(kind: Stage, start: Instant, input: usize, output: usize) {
    PHASE.lock().unwrap()[kind as usize].add(start.elapsed(), input as u64, output as u64);
}

fn ticks(path: &str) -> Option<[u64; 2]> {
    let stat = std::fs::read_to_string(path).ok()?;
    let mut fields = stat.rsplit_once(')')?.1.split_whitespace().skip(11);
    Some([fields.next()?.parse().ok()?, fields.next()?.parse().ok()?])
}
static START: OnceLock<(Instant, Option<[u64; 2]>)> = OnceLock::new();
pub fn initialize() {
    START.get_or_init(|| (Instant::now(), ticks("/proc/thread-self/stat")));
}
static SKIPPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static APPLIED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub(crate) fn map_work(skipped: bool) {
    (if skipped { &SKIPPED } else { &APPLIED }).fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}
pub fn report() -> Value {
    let routes = *ROUTE_STATS.lock().unwrap();
    let phases = *PHASE.lock().unwrap();
    let group = |names: &[&str], stats: &[Metric]| {
        names
            .iter()
            .zip(stats)
            .filter(|(_, s)| s.count != 0)
            .map(|(n, s)| (n.to_string(), json!(s)))
            .collect::<serde_json::Map<_, _>>()
    };
    json!({"runtimeTasks":tokio::runtime::Handle::try_current().ok().map(|r|r.metrics().num_alive_tasks()),"negotiatedTls":crate::tls_io::parameters(),"mapPartsSkipped":SKIPPED.load(std::sync::atomic::Ordering::Relaxed),"mapPartsApplied":APPLIED.load(std::sync::atomic::Ordering::Relaxed),"routes":group(ROUTES,&routes),"stages":group(&STAGES,&phases),"runtimeTicksStart":START.get().and_then(|s|s.1),
    "processTicksNow":ticks("/proc/self/stat"),"runtimeTicksNow":ticks("/proc/thread-self/stat"),"elapsedMs":START.get().map(|s|s.0.elapsed().as_millis()),"ticksPerSecond":rustix::param::clock_ticks_per_second()})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aggregate_bytes_and_latency() {
        let mut m = Metric::default();
        m.add(Duration::from_micros(10), 10, 0);
        m.add(Duration::from_micros(4), 5, 20);
        assert_eq!((m.count, m.total_us, m.max_us), (2, 14, 10));
        assert_eq!(
            (
                m.request_bytes.min,
                m.request_bytes.max,
                m.request_bytes.sum
            ),
            (5, 10, 15)
        );
        assert_eq!(m.response_bytes.min, 0);
        initialize();
        assert!(report()["runtimeTicksNow"].is_array());
    }
}
