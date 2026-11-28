//! Count encrypted bytes until the server handshake finishes, without copying buffers.
use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
    time::Instant,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
};
use tokio_rustls::{TlsAcceptor, rustls::HandshakeKind, server::TlsStream};
pub(crate) struct Metered {
    io: TcpStream,
    received: usize,
    sent: usize,
    started: Option<Instant>,
    https: bool,
    failure: usize,
}
impl Drop for Metered {
    fn drop(&mut self) {
        if let Some(start) = self.started {
            FAILURES[usize::from(self.https)][self.failure]
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            crate::perf::stage(
                crate::perf::Stage::TlsFailed,
                start,
                self.received,
                self.sent,
            );
        }
    }
}
impl AsyncRead for Metered {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let result = Pin::new(&mut self.io).poll_read(cx, buf);
        self.received = self.received.saturating_add(buf.filled().len() - before);
        result
    }
}
impl AsyncWrite for Metered {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.io).poll_write(cx, buf);
        if let Poll::Ready(Ok(n)) = result {
            self.sent = self.sent.saturating_add(n);
        }
        result
    }
    fn is_write_vectored(&self) -> bool {
        self.io.is_write_vectored()
    }
    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.io).poll_write_vectored(cx, bufs);
        if let Poll::Ready(Ok(n)) = result {
            self.sent = self.sent.saturating_add(n);
        }
        result
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }
}
pub(crate) async fn handshake(
    acceptor: &TlsAcceptor,
    socket: TcpStream,
    https: bool,
) -> io::Result<TlsStream<Metered>> {
    let start = Instant::now();
    let mut stream = acceptor
        .accept(Metered {
            io: socket,
            received: 0,
            sent: 0,
            started: Some(start),
            https,
            failure: 3,
        })
        .into_fallible()
        .await
        .map_err(|(err, mut socket)| {
            socket.failure = failure_kind(err.kind());
            err
        })?;
    let (io, conn) = stream.get_mut();
    io.started = None;
    let info = Negotiation {
        protocol: conn.protocol_version(),
        cipher: conn.negotiated_cipher_suite().map(|s| s.suite()),
        group: conn.negotiated_key_exchange_group().map(|g| g.name()),
    };
    LATEST.lock().unwrap()[usize::from(https)] = Some(info);
    let stage = if conn.handshake_kind() == Some(HandshakeKind::Resumed) {
        crate::perf::Stage::TlsResumed
    } else {
        crate::perf::Stage::TlsFull
    };
    crate::perf::stage(stage, start, io.received, io.sent);
    Ok(stream)
}

#[derive(Clone, Copy)]
struct Negotiation {
    protocol: Option<tokio_rustls::rustls::ProtocolVersion>,
    cipher: Option<tokio_rustls::rustls::CipherSuite>,
    group: Option<tokio_rustls::rustls::NamedGroup>,
}
static LATEST: std::sync::Mutex<[Option<Negotiation>; 2]> = std::sync::Mutex::new([None, None]);
pub(crate) static CHAIN_BYTES: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);
use std::sync::atomic::{AtomicU64, Ordering};
static FAILURES: [[AtomicU64; 5]; 2] = [const { [const { AtomicU64::new(0) }; 5] }; 2];

fn failure_kind(kind: io::ErrorKind) -> usize {
    match kind {
        io::ErrorKind::ConnectionReset
        | io::ErrorKind::ConnectionAborted
        | io::ErrorKind::BrokenPipe => 0,
        io::ErrorKind::UnexpectedEof => 1,
        io::ErrorKind::InvalidData => 2,
        io::ErrorKind::TimedOut => 3,
        _ => 4,
    }
}

static SESSION_FAILURES: [[AtomicU64; 5]; 2] = [const { [const { AtomicU64::new(0) }; 5] }; 2];
pub(crate) fn session_failure(https: bool, error: &io::Error) {
    SESSION_FAILURES[usize::from(https)][failure_kind(error.kind())]
        .fetch_add(1, Ordering::Relaxed);
}

fn failures(counters: &[AtomicU64; 5]) -> serde_json::Value {
    let [reset, early_close, protocol, timeout, other] =
        counters.each_ref().map(|c| c.load(Ordering::Relaxed));
    serde_json::json!({"reset":reset,"earlyClose":early_close,"protocol":protocol,"timeoutOrCancelled":timeout,"other":other})
}

pub(crate) fn parameters() -> serde_json::Value {
    let [mqtt, https] = *LATEST.lock().unwrap();
    let format = |n: Option<Negotiation>| {
        n.map(|n|serde_json::json!({"protocol":n.protocol.map(|v|format!("{v:?}")),"cipher":n.cipher.map(|v|format!("{v:?}")),"keyExchange":n.group.map(|v|format!("{v:?}"))}))
    };
    serde_json::json!({"handshakeFailures":{"mqtt":failures(&FAILURES[0]),"https":failures(&FAILURES[1])},"sessionFailures":{"mqtt":failures(&SESSION_FAILURES[0]),"https":failures(&SESSION_FAILURES[1])},"mqtt":format(mqtt),"https":format(https),"serverChainDerBytes":CHAIN_BYTES.load(std::sync::atomic::Ordering::Relaxed)})
}
