//! Modified Rust adaptation of Valetudo protocol or compatibility behavior. See NOTICE.
use crate::{Config, MapSnapshot, Snapshot, decode, encode, http, invalid, tls, wire};
use bytes::BytesMut;
use mqttbytes::{QoS, v4::*};
use serde::{Deserialize, Serialize};
use std::{
    io,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpListener,
    sync::{Semaphore, mpsc, oneshot, watch},
    time::{Instant, MissedTickBehavior, interval, timeout},
};
use uuid::Uuid;

pub struct Command {
    pub packet: Vec<u8>,
    pub reply: oneshot::Sender<io::Result<Vec<u8>>>,
}

pub struct Link {
    pub state: watch::Receiver<Option<Snapshot>>,
    pub commands: mpsc::Sender<Command>,
    pub map: watch::Receiver<Option<MapSnapshot>>,
    pub mqtt_addr: std::net::SocketAddr,
    pub https_addr: std::net::SocketAddr,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Envelope {
    pub data: String,
    pub nonce: String,
    pub version: u8,
    pub timestamp: u64,
    #[serde(rename = "productId")]
    pub product_id: String,
}

#[derive(Deserialize)]
struct Response {
    data: String,
    #[serde(default)]
    nonce: Option<String>,
}

enum Report {
    Status(Snapshot),
    ActiveZones(Vec<u8>),
}

enum Event {
    Device(u64, String, mpsc::Sender<Packet>),
    Response(u64, Response),
    Report(u64, Report),
    Lost(u64),
}
impl Response {
    fn event(self, session: u64) -> Option<Event> {
        // The kind-4 report has an independent nonce. It cannot acknowledge a pending request.
        if self.data.get(18..20) == Some("04") {
            let frame = hex::decode(&self.data).ok()?;
            let packet = decode(&frame).ok()?;
            if packet.device != 0xb8 {
                return None;
            }
            let report = match packet.payload {
                [0xaa, 1, 0x22, zones @ ..] => Report::ActiveZones(zones.to_vec()),
                [0xaa, 1, 1, ..] => Report::Status(Snapshot::parse(&frame).ok()?),
                _ => return None,
            };
            return Some(Event::Report(session, report));
        }
        Some(Event::Response(session, self))
    }
}
const DEADLINE: Duration = Duration::from_secs(5);

async fn session<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    id: u64,
    events: &mpsc::Sender<Event>,
) -> io::Result<()> {
    let mut buffer = BytesMut::new();
    if !matches!(
        timeout(DEADLINE, wire::read(&mut stream, &mut buffer)).await??,
        Packet::Connect(_)
    ) {
        return Err(invalid("MQTT CONNECT required"));
    }
    wire::write(
        &mut stream,
        &Packet::ConnAck(ConnAck::new(ConnectReturnCode::Success, false)),
    )
    .await?;
    let (output, mut writes) = mpsc::channel(2);
    let mut device = false;
    loop {
        tokio::select! {
            Some(msg)=writes.recv()=>timeout(DEADLINE,wire::write(&mut stream,&msg)).await??,
            packet=wire::read(&mut stream,&mut buffer)=>{
                let reply=match packet?{
                    Packet::PingReq=>Some(Packet::PingResp),
                    Packet::Disconnect=>return Ok(()),
                    Packet::Subscribe(s)=>{
                        let mut codes=Vec::with_capacity(s.filters.len());
                        for filter in s.filters{
                            let valid=filter.path.len()<=512;
                            if valid && filter.path.starts_with("device/") && filter.path.ends_with("/down") {
                                events.send(Event::Device(id,filter.path,output.clone())).await.map_err(|_|invalid("Cloud closed"))?;
                                device=true;
                            }
                            codes.push(if valid {SubscribeReasonCode::Success(QoS::AtMostOnce)}else{SubscribeReasonCode::Failure});
                        }
                        Some(Packet::SubAck(SubAck::new(s.pkid,codes)))
                    }
                    Packet::Publish(p)=>{
                        if device && let Ok(resp)=serde_json::from_slice::<Response>(&p.payload) && resp.data.len()<=512 && resp.nonce.as_ref().is_none_or(|v|v.len()<=64) && let Some(event)=resp.event(id) {
                            events.send(event).await.map_err(|_|invalid("Cloud closed"))?;
                        }
                        match p.qos { QoS::AtMostOnce=>None,QoS::AtLeastOnce=>Some(Packet::PubAck(PubAck::new(p.pkid))),_=>return Err(invalid("MQTT QoS 2 unsupported")) }
                    }
                    _=>return Err(invalid("Unexpected MQTT message")),
                };
                if let Some(reply)=reply{timeout(DEADLINE,wire::write(&mut stream,&reply)).await??;}
            }
        }
    }
}

async fn listen(
    listener: TcpListener,
    tls: tokio_rustls::TlsAcceptor,
    events: mpsc::Sender<Event>,
) {
    let mut sequence = 0u64;
    let slots = Arc::new(Semaphore::new(4));
    while let Ok((sock, _)) = listener.accept().await {
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            continue;
        };
        sequence = sequence.wrapping_add(1);
        let id = sequence;
        let (tls, ev) = (tls.clone(), events.clone());
        tokio::spawn(async move {
            let _live = crate::perf::active(crate::perf::Cache::FirmwareMqtt);
            let _slot = slot;
            if let Ok(Ok(s)) = timeout(DEADLINE, tls::handshake(&tls, sock, false)).await {
                tls::MQTT_ACCEPTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if let Err(e) = session(s, id, &ev).await {
                    crate::tls_io::session_failure(false, &e);
                }
            }
            let _ = ev.send(Event::Lost(id)).await;
        });
    }
}

pub async fn start(cfg: Config) -> io::Result<Link> {
    if !cfg.mqtt_bind.ip().is_loopback() || !cfg.https_bind.ip().is_loopback() {
        return Err(invalid("Local cloud requires loopback endpoints"));
    }
    let mqtt = TcpListener::bind(cfg.mqtt_bind).await?;
    let https = TcpListener::bind(cfg.https_bind).await?;
    let mqtt_addr = mqtt.local_addr()?;
    let https_addr = https.local_addr()?;
    let identity = tls::load(&cfg)?;
    let tls = identity.acceptor()?;
    let (events, rx) = mpsc::channel(16);
    let (commands, cmd) = mpsc::channel(8);
    let (state_tx, state) = watch::channel(None);
    let (map_tx, map) = watch::channel(None);
    let generation = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let https_task = tokio::spawn(http::listen(
        https,
        tls.clone(),
        identity,
        map_tx.clone(),
        state.clone(),
        cfg.room_file(),
        generation.clone(),
    ));
    let mqtt_task = tokio::spawn(listen(mqtt, tls, events));
    tokio::spawn(async move {
        actor_with_generation(rx, cmd, state_tx, map_tx, generation).await;
        https_task.abort();
        mqtt_task.abort();
    });
    Ok(Link {
        commands,
        state,
        map,
        mqtt_addr,
        https_addr,
    })
}

struct Device {
    id: u64,
    topic: String,
    out: mpsc::Sender<Packet>,
}
enum Request {
    Status,
    Map(u8),
    Command(oneshot::Sender<io::Result<Vec<u8>>>),
}
struct Pending {
    nonce: String,
    request: Request,
    since: Instant,
}

fn issue(device: &Device, wire: &[u8], request: Request) -> io::Result<Pending> {
    let nonce = Uuid::new_v4().to_string();
    let envelope = Envelope {
        data: hex::encode(wire),
        nonce: nonce.clone(),
        version: 1,
        timestamp: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        product_id: "valetudo".into(),
    };
    let packet = Packet::Publish(Publish::new(
        device.topic.clone(),
        QoS::AtMostOnce,
        serde_json::to_vec(&envelope)?,
    ));
    device
        .out
        .try_send(packet)
        .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
    Ok(Pending {
        nonce,
        request,
        since: Instant::now(),
    })
}

fn invalidate(state: &watch::Sender<Option<Snapshot>>, map: &watch::Sender<Option<MapSnapshot>>) {
    state.send_if_modified(|s| s.take().is_some());
    map.send_if_modified(|s| s.take().is_some());
}

fn fail(pending: Option<Pending>) {
    if let Some(Pending {
        request: Request::Command(reply),
        ..
    }) = pending
    {
        let _ = reply.send(Err(io::ErrorKind::TimedOut.into()));
    }
}

#[cfg(test)]
async fn actor(
    events: mpsc::Receiver<Event>,
    commands: mpsc::Receiver<Command>,
    state: watch::Sender<Option<Snapshot>>,
    map: watch::Sender<Option<MapSnapshot>>,
) {
    actor_with_generation(events, commands, state, map, Default::default()).await;
}

async fn actor_with_generation(
    mut events: mpsc::Receiver<Event>,
    mut commands: mpsc::Receiver<Command>,
    state: watch::Sender<Option<Snapshot>>,
    map: watch::Sender<Option<MapSnapshot>>,
    generation: Arc<std::sync::atomic::AtomicU64>,
) {
    let invalidate = |state: &watch::Sender<Option<Snapshot>>,
                      map: &watch::Sender<Option<MapSnapshot>>| {
        generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        invalidate(state, map)
    };
    let (mut device, mut pending): (Option<Device>, Option<Pending>) = (None, None);
    let mut last = None;
    let mut last_map = None;
    let mut force_poll = true;
    let mut detail_index = 0;
    let mut tick = interval(Duration::from_millis(250));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            event=events.recv()=>match event{
                Some(Event::Device(id,topic,out))=>{
                    if device.as_ref().is_none_or(|d|d.id!=id){
                        invalidate(&state,&map);last=None;last_map=None;detail_index=0;fail(pending.take());
                    }
                    device=Some(Device{id,topic,out});tick.reset_immediately();
                }
                Some(Event::Lost(id)) if device.as_ref().is_some_and(|d|d.id==id)=>{
                    device=None;invalidate(&state,&map);last=None;fail(pending.take());
                }
                Some(Event::Report(id,report)) if device.as_ref().is_some_and(|d|d.id==id)
                    && last.is_some_and(|t:Instant|t.elapsed()<DEADLINE)=>{
                        // Poll health is independent of unsolicited status updates.
                        match report {
                            Report::Status(snapshot)=>{state.send_replace(Some(snapshot));},
                            Report::ActiveZones(zones)=>{map.send_if_modified(|m|m.as_mut().is_some_and(|m|m.active_zones(&zones).is_ok()));}
                        }
                    }
                Some(Event::Response(id,r)) if device.as_ref().is_some_and(|d|d.id==id) && pending.as_ref().is_some_and(|p|Some(&p.nonce)==r.nonce.as_ref())=>{
                        let p=pending.take().expect("Matched pending nonce");
                        let parsed=hex::decode(&r.data).ok().filter(|b|decode(b).is_ok_and(|f|f.device==0xb8));
                        match p.request{
                            Request::Status=>{
                                if let Some(s)=parsed.and_then(|b|Snapshot::parse(&b).ok()){state.send_replace(Some(s));last=Some(Instant::now());}
                                else {invalidate(&state,&map);last=None;}
                            }
                            Request::Command(reply)=>{let _=reply.send(parsed.ok_or(invalid("Invalid firmware reply")));tick.reset_immediately();force_poll=true;}
                            Request::Map(op)=>{
                                if op!=0x22 && let Some(packet)=parsed{
                                    let docked=state.borrow().as_ref().is_some_and(|s|s.status=="docked");
                                    map.send_if_modified(|map|map.as_mut().is_some_and(|m|m.map_reply(op,&packet,docked).is_ok()));
                                }
                            }
                        }
                }
                None=>break,_=>(),
            },
            cmd=commands.recv(), if (pending.is_none() && !force_poll) || state.borrow().is_none()=>{
                let Some(cmd)=cmd else {break};
                if last.is_none_or(|t:Instant|t.elapsed()>=DEADLINE) || device.is_none() {
                    let _=cmd.reply.send(Err(io::ErrorKind::NotConnected.into()));
                }else if decode(&cmd.packet).is_err(){let _=cmd.reply.send(Err(invalid("Invalid command frame")));}
                else if let Some(d)=device.as_ref(){pending=issue(d,&cmd.packet,Request::Command(cmd.reply)).ok();}
            }
            _=tick.tick()=>{
                if last.is_some_and(|t:Instant|t.elapsed()>=DEADLINE){invalidate(&state,&map);last=None;}
                if pending.as_ref().is_some_and(|p|p.since.elapsed()>=match p.request{Request::Status=>DEADLINE,_=>Duration::from_secs(2)}){
                    if pending.as_ref().is_some_and(|p|matches!(p.request,Request::Status)){invalidate(&state,&map);last=None;}
                    fail(pending.take());force_poll=true;
                }
                if pending.is_none() && let Some(d)=device.as_ref(){
                    if force_poll || last.is_none_or(|t|t.elapsed()>=Duration::from_secs(1)) {
                        force_poll=false;
                        pending=issue(d,&encode(3,&[0xaa,1,1]).expect("Status poll fits"),Request::Status).ok();
                    } else if detail_index>0 || last_map.is_none_or(|t:Instant|t.elapsed()>=Duration::from_secs(10)) {
                        let op=[0x22,0x24,0x27,0x30][detail_index];
                        detail_index=(detail_index+1)%4;last_map=Some(Instant::now());
                        pending=issue(d,&encode(3,&[0xaa,1,op]).expect("Map poll fits"),Request::Map(op)).ok();
                    }
                }
            }
        }
    }
    fail(pending);
    invalidate(&state, &map);
}

#[cfg(test)]
mod tests {
    use super::*;
    async fn envelope(out: &mut mpsc::Receiver<Packet>) -> Envelope {
        let Packet::Publish(packet) = out.recv().await.unwrap() else {
            panic!("Expected command")
        };
        serde_json::from_slice(&packet.payload).unwrap()
    }
    async fn respond(events: &mpsc::Sender<Event>, nonce: String, wire: Vec<u8>) {
        events
            .send(Event::Response(
                8,
                Response {
                    nonce: Some(nonce),
                    data: hex::encode(wire),
                },
            ))
            .await
            .unwrap();
    }
    #[tokio::test(start_paused = true)]
    async fn missing_auxiliary_reply_preserves_fresh_state_until_status_poll_deadline() {
        let (events, rx) = mpsc::channel(16);
        let (commands, cmd) = mpsc::channel(8);
        let (state, mut state_rx) = watch::channel(None);
        let (map, _) = watch::channel(None);
        let (out, mut packets) = mpsc::channel(4);
        tokio::spawn(actor(rx, cmd, state, map));
        events
            .send(Event::Device(8, "device/test/down".into(), out))
            .await
            .unwrap();
        let first = envelope(&mut packets).await;
        let good = hex::decode(include_str!("../../../fixtures/source-derived/status.hex").trim())
            .unwrap();
        respond(&events, first.nonce, good.clone()).await;
        state_rx.wait_for(|s| s.is_some()).await.unwrap();
        let (reply, ack) = oneshot::channel();
        commands
            .send(Command {
                packet: encode(3, &[0xaa, 1, 0xf0]).unwrap(),
                reply,
            })
            .await
            .unwrap();
        let auxiliary = envelope(&mut packets).await;
        assert_eq!(
            decode(&hex::decode(auxiliary.data).unwrap())
                .unwrap()
                .payload[2],
            0xf0
        );
        tokio::time::advance(Duration::from_millis(2250)).await;
        assert_eq!(
            ack.await.unwrap().unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        assert!(state_rx.borrow().is_some());
        let poll = envelope(&mut packets).await;
        assert_eq!(poll.data, hex::encode(encode(3, &[0xaa, 1, 1]).unwrap()));
        respond(&events, "wrong".into(), good.clone()).await;
        tokio::time::advance(Duration::from_secs(6)).await;
        state_rx.wait_for(|s| s.is_none()).await.unwrap();
        let next = envelope(&mut packets).await;
        respond(&events, next.nonce, good).await;
        state_rx.wait_for(|s| s.is_some()).await.unwrap();
    }
}

#[cfg(test)]
mod connection_tests {
    use super::*;
    use tokio::io::{AsyncWriteExt, duplex};

    #[tokio::test]
    async fn handles_auxiliary_subscriptions_keepalive_and_delivery_qos() {
        let (mut client, server) = duplex(16384);
        let (events, mut event_rx) = mpsc::channel(8);
        let task = tokio::spawn(async move { session(server, 42, &events).await });
        let mut buf = BytesMut::new();
        wire::write(&mut client, &Packet::Connect(Connect::new("simulator")))
            .await
            .unwrap();
        assert!(matches!(
            wire::read(&mut client, &mut buf).await.unwrap(),
            Packet::ConnAck(_)
        ));
        let invalid_publish = Packet::Publish(Publish::new(
            "device/sim/up",
            QoS::AtMostOnce,
            br#"{"data":"aa"}"#.as_slice(),
        ));
        wire::write(&mut client, &invalid_publish).await.unwrap();
        let mut sub = Subscribe::new("ai/sim/down", QoS::AtMostOnce);
        sub.pkid = 1;
        sub.add("device/sim/up".into(), QoS::AtMostOnce);
        sub.add("device/sim/down".into(), QoS::AtMostOnce)
            .add("a".repeat(513), QoS::AtMostOnce);
        wire::write(&mut client, &Packet::Subscribe(sub))
            .await
            .unwrap();
        let Packet::SubAck(ack) = wire::read(&mut client, &mut buf).await.unwrap() else {
            panic!("Missing subscription acknowledgement")
        };
        assert_eq!(ack.return_codes.len(), 4);
        assert_eq!(ack.return_codes[3], SubscribeReasonCode::Failure);
        let Event::Device(42, _, writer) = event_rx.recv().await.unwrap() else {
            panic!("Missing device session")
        };
        for data in [
            vec![0xff],
            serde_json::to_vec(&serde_json::json!({"data":"a".repeat(513)})).unwrap(),
            serde_json::to_vec(&serde_json::json!({"data":"aa","nonce":"x".repeat(65)})).unwrap(),
        ] {
            wire::write(
                &mut client,
                &Packet::Publish(Publish::new("device/sim/up", QoS::AtMostOnce, data)),
            )
            .await
            .unwrap();
        }
        writer
            .send(Packet::Publish(Publish::new(
                "device/sim/down",
                QoS::AtMostOnce,
                vec![1, 2],
            )))
            .await
            .unwrap();
        assert!(matches!(
            wire::read(&mut client, &mut buf).await.unwrap(),
            Packet::Publish(_)
        ));
        client.write_all(&[0xc0, 0]).await.unwrap();
        assert!(matches!(
            wire::read(&mut client, &mut buf).await.unwrap(),
            Packet::PingResp
        ));
        let mut p = Publish::new(
            "device/sim/up",
            QoS::AtLeastOnce,
            br#"{"data":"aa","nonce":"test"}"#.as_slice(),
        );
        p.pkid = 14;
        wire::write(&mut client, &Packet::Publish(p)).await.unwrap();
        assert!(matches!(
            event_rx.recv().await.unwrap(),
            Event::Response(42, _)
        ));
        assert!(matches!(
            wire::read(&mut client, &mut buf).await.unwrap(),
            Packet::PubAck(PubAck { pkid: 14 })
        ));
        client.write_all(&[0xe0, 0]).await.unwrap();
        task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn rejects_bad_connect_or_oversize_mqtt_packet() {
        for input in [vec![0xc0, 0], vec![0x10, 0x81, 0x80, 0x04], vec![0xff, 0]] {
            let (mut c, s) = duplex(2048);
            let (tx, _) = mpsc::channel(1);
            c.write_all(&input).await.unwrap();
            c.shutdown().await.unwrap();
            assert!(session(s, 1, &tx).await.is_err());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn new_primary_discards_old_nonce_and_handles_bad_status() {
        let (events, rx) = mpsc::channel(8);
        let (cmd, c) = mpsc::channel(8);
        let (state, state_rx) = watch::channel(None);
        let (map, _) = watch::channel(None);
        let handle = tokio::spawn(actor(rx, c, state, map));
        let (reply, answer) = oneshot::channel();
        cmd.send(Command {
            packet: vec![],
            reply,
        })
        .await
        .unwrap();
        assert_eq!(
            answer.await.unwrap().unwrap_err().kind(),
            io::ErrorKind::NotConnected
        );
        let (out, mut packets) = mpsc::channel(4);
        events
            .send(Event::Device(1, "device/old/down".into(), out))
            .await
            .unwrap();
        packets.recv().await.unwrap();
        let (out, mut packets) = mpsc::channel(4);
        events
            .send(Event::Device(2, "device/new/down".into(), out))
            .await
            .unwrap();
        let Packet::Publish(p) = packets.recv().await.unwrap() else {
            panic!("Missing status poll")
        };
        let request: Envelope = serde_json::from_slice(&p.payload).unwrap();
        let good = include_str!("../../../fixtures/source-derived/status.hex").trim();
        events
            .send(Event::Response(
                1,
                Response {
                    data: good.into(),
                    nonce: Some(request.nonce.clone()),
                },
            ))
            .await
            .unwrap();
        events
            .send(Event::Response(
                2,
                Response {
                    data: "ff".into(),
                    nonce: Some(request.nonce),
                },
            ))
            .await
            .unwrap();
        events.send(Event::Lost(1)).await.unwrap();
        tokio::time::advance(Duration::from_millis(250)).await;
        assert!(state_rx.borrow().is_none());
        drop(cmd);
        handle.await.unwrap();
    }
}

#[cfg(test)]
mod soak;

#[cfg(test)]
mod actor_contract;
