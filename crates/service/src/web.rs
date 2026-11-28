use axum::{Extension, Router, extract::ConnectInfo};
use hyper::server::conn::http1;
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use std::{io, sync::Arc, time::Duration};
use tokio::{net::TcpListener, sync::Semaphore};
use tower::Layer;

/// Slow readers and concurrent event streams share the same connection budget.
pub async fn serve(listener: TcpListener, app: Router) -> io::Result<()> {
    let slots = Arc::new(Semaphore::new(16));
    loop {
        let permit = slots
            .clone()
            .acquire_owned()
            .await
            .map_err(io::Error::other)?;
        let (client, peer) = listener.accept().await?;
        let service = TowerToHyperService::new(Extension(ConnectInfo(peer)).layer(app.clone()));
        tokio::spawn(async move {
            let _live = besenrein_firmware::metrics::active(
                besenrein_firmware::metrics::Cache::HttpClients,
            );
            let _ = http1::Builder::new()
                .max_headers(64)
                .max_buf_size(32768)
                .timer(TokioTimer::new())
                .header_read_timeout(Duration::from_secs(10))
                .serve_connection(TokioIo::new(client), service)
                .await;
            drop(permit);
        });
    }
}
