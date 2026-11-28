#![forbid(unsafe_code)]
mod access;
pub use access::{AccessPolicy, protect};
use axum::{
    Router,
    response::{IntoResponse, Response},
};
pub use besenrein_firmware::{BrokerCommand, SERVICE_VERSION, identity, quiet};
use besenrein_firmware::{Driver, Link, RobotDriver};
use std::{
    io,
    path::{Path, PathBuf},
};
use tower_http::services::ServeDir;

pub use besenrein_firmware::Snapshot;
pub fn attributes(state: &Snapshot) -> Vec<serde_json::Value> {
    Driver::attributes(state)
}
pub fn vendor_guard_report() -> Option<serde_json::Value> {
    Driver::guard_report()
}

pub fn router(link: Link, data_dir: &Path, ui_dir: PathBuf) -> io::Result<Router> {
    router_with_event_updates(link, data_dir, ui_dir).map(|(router, _)| router)
}

pub fn router_with_event_updates(
    link: Link,
    data_dir: &Path,
    ui_dir: PathBuf,
) -> io::Result<(Router, tokio::sync::watch::Receiver<()>)> {
    let (root, peer) = Driver::platform();
    router_with_platform_and_event_updates(link, data_dir, ui_dir, root, peer)
}

/// Construct the same router against an isolated filesystem and a loopback provisioning peer.
pub fn router_with_platform(
    link: Link,
    data_dir: &Path,
    ui_dir: PathBuf,
    root: PathBuf,
    provision_addr: std::net::SocketAddr,
) -> io::Result<Router> {
    router_with_platform_and_event_updates(link, data_dir, ui_dir, root, provision_addr)
        .map(|(router, _)| router)
}

pub fn router_with_platform_and_event_updates(
    link: Link,
    data_dir: &Path,
    ui_dir: PathBuf,
    root: PathBuf,
    provision_addr: std::net::SocketAddr,
) -> io::Result<(Router, tokio::sync::watch::Receiver<()>)> {
    let quiet = Driver::quiet(data_dir, &link)?;
    router_with_quiet(link, data_dir, ui_dir, root, provision_addr, quiet)
}
pub fn router_with_quiet(
    link: Link,
    data_dir: &Path,
    ui_dir: PathBuf,
    root: PathBuf,
    provision_addr: std::net::SocketAddr,
    quiet: quiet::Quiet,
) -> io::Result<(Router, tokio::sync::watch::Receiver<()>)> {
    let (router, updates) = Driver::routes(link, data_dir, root, provision_addr, quiet)?;
    let assets = Router::new()
        .fallback_service(ServeDir::new(ui_dir).precompressed_gzip())
        .layer(axum::middleware::from_fn(asset_headers));
    Ok((
        router
            .route("/api/v2/valetudo/version", axum::routing::get(version))
            .fallback_service(assets),
        updates,
    ))
}

async fn asset_headers(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    use axum::http::{HeaderValue, StatusCode, header};
    let path = req.uri().path();
    let asset = path.strip_prefix("/assets/").filter(|name| {
        name.len() <= 150
            && name.contains('-')
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    });
    let tag = asset.map(|name| format!("W/\"{name}\""));
    let unchanged = tag.as_ref().is_some_and(|tag| {
        req.headers()
            .get(header::IF_NONE_MATCH)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.split(',').any(|entry| entry.trim() == tag))
    });
    let mut response = next.run(req).await;
    if response.status() != StatusCode::OK {
        return response;
    }
    if unchanged {
        response = StatusCode::NOT_MODIFIED.into_response();
    }
    let headers = response.headers_mut();
    if let Some(tag) = tag {
        headers.insert(
            header::ETAG,
            HeaderValue::from_str(&tag).expect("validated asset name"),
        );
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=31536000, immutable"),
        );
    } else {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    }
    headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self'; object-src 'none'; base-uri 'none'"));
    response
}

async fn version() -> axum::Json<serde_json::Value> {
    axum::Json(
        serde_json::json!({"release":SERVICE_VERSION,"commit":option_env!("J15_BUILD_COMMIT").unwrap_or("development")}),
    )
}
