//! Transient firmware diagnostics. Keep only known protocol vocabulary in paths.
use serde::Serialize;
use std::{
    collections::VecDeque,
    sync::{LazyLock, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Serialize)]
pub struct UnknownRequest {
    time: u64,
    method: &'static str,
    path: String,
    status: u16,
}

static RECENT: LazyLock<Mutex<VecDeque<UnknownRequest>>> = LazyLock::new(Default::default);

fn record(entries: &mut VecDeque<UnknownRequest>, method: &str, path: &str) {
    let method = match method {
        "GET" => "GET",
        "POST" => "POST",
        "PUT" => "PUT",
        "DELETE" => "DELETE",
        _ => "OTHER",
    };
    let mut shape = String::new();
    for part in path
        .split('?')
        .next()
        .unwrap_or_default()
        .split('/')
        .filter(|s| !s.is_empty())
        .take(10)
    {
        shape.push('/');
        shape.push_str(match part {
            "v1" | "v2" | "v3" | "dev2pro" | "m7" | "map" | "work" | "status" | "upload"
            | "proto" | "file" | "device" | "robot" | "event" | "log" | "record" | "biz"
            | "part" | "ota" | "feedback" | "config" | "check" => part,
            _ => "*",
        });
    }
    if entries.len() == 32 {
        entries.pop_front();
    }
    entries.push_back(UnknownRequest {
        time: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        method,
        path: shape,
        status: 404,
    });
}
pub(crate) fn observe(method: &str, path: &str) {
    record(&mut RECENT.lock().unwrap(), method, path);
}
pub fn recent() -> Vec<UnknownRequest> {
    RECENT.lock().unwrap().iter().cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_request_history_is_bounded_and_strips_private_segments() {
        let mut entries = VecDeque::new();
        record(&mut entries, "GET", "/old");
        for _ in 0..32 {
            record(&mut entries, "PRIVATE", "/v1/serial123/record?token=secret");
        }
        assert_eq!(entries.len(), 32);
        assert!(
            entries
                .iter()
                .all(|r| r.path == "/v1/*/record" && r.method == "OTHER")
        );
    }
}
