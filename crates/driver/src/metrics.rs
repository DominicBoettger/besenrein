use serde_json::{Value, json};

/// Latest occupancy of service-owned structures. Each slot has one writer.
#[derive(Clone, Copy)]
pub enum Cache {
    LogLines,
    LogReaders,
    HttpClients,
    StatusTopics,
    Segments,
    FavoriteButtons,
    UploadSignatures,
    TlsSessions,
    FirmwareHttps,
    FirmwareMqtt,
}
static OCCUPANCY: [std::sync::atomic::AtomicUsize; 10] =
    [const { std::sync::atomic::AtomicUsize::new(0) }; 10];
pub fn occupancy(key: Cache, size: usize) {
    OCCUPANCY[key as usize].store(size, std::sync::atomic::Ordering::Relaxed);
}
pub struct Active(Cache);
pub fn active(cache: Cache) -> Active {
    OCCUPANCY[cache as usize].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Active(cache)
}
impl Drop for Active {
    fn drop(&mut self) {
        OCCUPANCY[self.0 as usize].fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}
pub fn service_caches() -> Value {
    [
        "logLines",
        "logSseReaders",
        "httpClients",
        "mqttStatusTopics",
        "mqttSegments",
        "mqttFavoriteButtons",
        "uploadSignatures",
        "tlsSessions",
        "firmwareHttpsClients",
        "firmwareMqttClients",
    ]
    .iter()
    .zip(&OCCUPANCY)
    .map(|(key, value)| {
        (
            key.to_string(),
            json!(value.load(std::sync::atomic::Ordering::Relaxed)),
        )
    })
    .collect::<serde_json::Map<_, _>>()
    .into()
}
