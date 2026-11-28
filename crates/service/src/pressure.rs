//! Shed optional media work before the supervisor's 25 MB resident limit.
use axum::{
    extract::Request,
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Normal,
    Images,
    Maps,
}

static LEVEL: AtomicU8 = AtomicU8::new(0);

fn classify(status: &str) -> Option<Level> {
    let line = status.lines().find_map(|s| s.strip_prefix("VmRSS:"))?;
    let kib: u64 = line.split_whitespace().next()?.parse().ok()?;
    Some(match kib.saturating_mul(1024) {
        23_000_000.. => Level::Maps,
        20_000_000.. => Level::Images,
        _ => Level::Normal,
    })
}

pub fn sample() {
    if let Ok(bytes) = crate::read_limited("/proc/self/status".as_ref(), 32_768)
        && let Some(level) = std::str::from_utf8(&bytes).ok().and_then(classify)
    {
        LEVEL.store(level as u8, Ordering::Relaxed);
    }
}

pub fn current() -> Level {
    match LEVEL.load(Ordering::Relaxed) {
        2 => Level::Maps,
        1 => Level::Images,
        _ => Level::Normal,
    }
}

fn defer(level: Level, path: &str) -> bool {
    (level != Level::Normal
        && path.starts_with("/api/v2/robot/capabilities/ObstacleImagesCapability/img/"))
        || (level == Level::Maps
            && matches!(
                path,
                "/api/v2/robot/state/map" | "/api/v2/robot/state/map/sse"
            ))
}

pub async fn guard(req: Request, next: Next) -> Response {
    if defer(current(), req.uri().path()) {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            [("retry-after", "5")],
            "Media temporarily unavailable",
        )
            .into_response()
    } else {
        next.run(req).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn media_returns_retry_status_and_control_remains_live() {
        let marker = "J15_TEST_PRESSURE_HTTP";
        if std::env::var_os(marker).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "pressure::tests::media_returns_retry_status_and_control_remains_live",
                ])
                .env(marker, "1")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        use axum::{Router, body::Body, routing::get};
        use tower::ServiceExt;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async {
            let router = Router::new()
                .fallback(get(|| async { "ready" }))
                .layer(axum::middleware::from_fn(guard));
            for (level, path, status) in [
                (
                    1,
                    "/api/v2/robot/capabilities/ObstacleImagesCapability/img/1",
                    503,
                ),
                (1, "/api/v2/robot/state/map", 200),
                (2, "/api/v2/robot/state/map", 503),
                (2, "/api/v2/robot/state/attributes", 200),
                (0, "/api/v2/robot/state/map/sse", 200),
            ] {
                LEVEL.store(level, Ordering::Relaxed);
                let res = router
                    .clone()
                    .oneshot(Request::get(path).body(Body::empty()).unwrap())
                    .await
                    .unwrap();
                assert_eq!(res.status(), status);
                if status == 503 {
                    assert_eq!(res.headers()["retry-after"], "5");
                }
            }
        });
    }
    #[test]
    fn preserves_control_and_recovers_when_rss_falls() {
        let img = "/api/v2/robot/capabilities/ObstacleImagesCapability/img/id";
        for (kib, level, photo, map) in [
            (1, Level::Normal, false, false),
            (20000, Level::Images, true, false),
            (23000, Level::Maps, true, true),
            (1000, Level::Normal, false, false),
        ] {
            assert_eq!(
                classify(&format!("Name: service\nVmRSS: {kib} kB")),
                Some(level)
            );
            assert_eq!(defer(level, img), photo);
            assert_eq!(defer(level, "/api/v2/robot/state/map/sse"), map);
            assert!(!defer(level, "/api/v2/robot/state/attributes"));
        }
        assert_eq!(classify("VmRSS: unknown"), None);
        assert_eq!(classify("Name: service"), None);
    }
}
