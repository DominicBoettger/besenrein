//! Firmware-side MQTT client. Only used by the host simulator and integration tests.
use crate::{Config, cloud::Envelope, decode, encode, invalid, tls, wire};
use bytes::BytesMut;
use mqttbytes::{QoS, v4::*};
use serde::Deserialize;
use serde_json::json;
use std::{io, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use tokio_rustls::{TlsConnector, rustls::pki_types::ServerName};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub poll: u32,
    pub work_status: u8,
    pub battery: u8,
    pub dock_status: Option<u8>,
    pub station_error: Option<u8>,
    #[serde(default)]
    pub drop_reply: bool,
    #[serde(default)]
    pub corrupt_checksum: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    #[serde(default)]
    pub drive: Option<crate::sim_drive::DriveConfig>,
    #[serde(default)]
    pub carpet_record: Option<String>,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub map_record: Option<String>,
    #[serde(default)]
    pub track_record: Option<String>,
    #[serde(default)]
    pub semantic_record: Option<String>,
}

impl Scenario {
    pub fn validate(&self) -> io::Result<()> {
        if self.steps.is_empty()
            || self.steps.len() > 1024
            || self.steps[0].poll != 1
            || self
                .steps
                .windows(2)
                .any(|pair| pair[0].poll >= pair[1].poll)
            || self
                .steps
                .iter()
                .any(|s| s.battery > 100 || !(1..=23).contains(&s.work_status))
        {
            return Err(invalid("Invalid simulator scenario steps"));
        }
        if let Some(map) = &self.map_record {
            crate::parse_map(map)?;
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct Machine {
    scenario: Scenario,
    poll: u32,
    next: usize,
    state: u8,
    battery: u8,
    settings: crate::sim_settings::Settings,
    rooms: crate::sim_map::Rooms,
    drive: Option<crate::sim_drive::Drive>,
    restart_requested: bool,
}

impl Machine {
    pub fn new(scenario: Scenario) -> io::Result<Self> {
        scenario.validate()?;
        let mut drive = scenario
            .drive
            .as_ref()
            .map(|cfg| {
                crate::sim_drive::Drive::new(cfg, scenario.map_record.as_deref().unwrap_or(""))
            })
            .transpose()?;
        if let Some(drive) = drive.as_mut() {
            drive.start(&[], &[], false);
        }
        Ok(Self {
            restart_requested: false,
            drive,
            state: scenario.steps[0].work_status,
            battery: scenario.steps[0].battery,
            scenario,
            poll: 0,
            next: 0,
            settings: Default::default(),
            rooms: Default::default(),
        })
    }
    /// Latest firmware-format coverage trace, available after a driving poll.
    pub fn track_record(&self) -> Option<&str> {
        self.scenario.track_record.as_deref()
    }
    pub fn respond(&mut self, wire: &[u8]) -> io::Result<Option<Vec<u8>>> {
        let frame = decode(wire)?;
        if frame.device != 0xb8 || !frame.payload.starts_with(&[0xaa, 1]) || frame.payload.len() < 3
        {
            return Err(invalid("Unexpected simulated firmware request"));
        }
        match (frame.kind, frame.payload) {
            (3, [0xaa, 1, 1]) => {
                self.poll = self.poll.saturating_add(1);
                let step = self
                    .scenario
                    .steps
                    .get(self.next)
                    .filter(|s| s.poll == self.poll);
                if let Some(s) = step {
                    if self.state == 1 && s.work_status == 18 {
                        self.settings.active_segments.clear();
                        self.settings.active_zones.clear();
                    }
                    if s.work_status == 1
                        && let Some(d) = self.drive.as_mut()
                    {
                        d.home();
                    }
                    self.state = s.work_status;
                    self.battery = s.battery;
                    if let Some(code) = s.dock_status {
                        self.settings.set_dock_status(code);
                    }
                    if let Some(code) = s.station_error {
                        self.settings.status[35] = code;
                    }
                    self.next += 1;
                    if s.drop_reply {
                        return Ok(None);
                    }
                }
                if let Some(d) = self.drive.as_mut() {
                    if self.settings.status[35] == 0
                        && d.advance(
                            &mut self.state,
                            &mut self.battery,
                            &mut self.settings.status[36],
                        )
                    {
                        self.settings.active_segments.clear();
                        self.settings.active_zones.clear();
                        self.restart_requested = self
                            .scenario
                            .drive
                            .as_ref()
                            .is_some_and(|cfg| cfg.restart_at_clean_end);
                    }
                    self.scenario.track_record = Some(d.track()?);
                }
                let mut payload = self.settings.report();
                payload[..3].copy_from_slice(&[0xaa, 1, 1]);
                payload[3] = self.state;
                payload[13] = self.battery;
                let mut result = encode(3, &payload)?;
                if step.is_some_and(|s| s.corrupt_checksum) {
                    *result.last_mut().unwrap() ^= 1;
                }
                Ok(Some(result))
            }
            (2, [0xaa, 1, 1, arg]) => {
                if let Some(d) = self.drive.as_mut() {
                    if *arg == 1 && d.ignore_home() {
                        return Ok(Some(encode(2, &[0xaa, 1, 1, 0, *arg])?));
                    }
                    match arg {
                        1 => d.home(),
                        7 | 10 => d.stop(),
                        4 => d.start(&[], &[], matches!(self.state, 2..=4 | 8 | 13 | 16 | 18)),
                        _ => (),
                    }
                }
                self.state = match arg {
                    1 => 1,
                    4 | 6 => 5,
                    5 => 6,
                    7 => 7,
                    10 => 12,
                    _ => return Err(invalid("Unknown simulated work action")),
                };
                if matches!(arg, 4 | 7 | 10) {
                    self.settings.active_segments.clear();
                    self.settings.active_zones.clear();
                }
                Ok(Some(encode(2, &[0xaa, 1, 1, 0, *arg])?))
            }
            (2, [0xaa, 1, 3, count @ 1..=10, slots @ ..]) if slots.len() == 100 => {
                let mut active = Vec::with_capacity(usize::from(*count));
                for slot in slots.as_chunks::<10>().0.iter().take(usize::from(*count)) {
                    let id = slot[0];
                    if !(1..=98).contains(&id)
                        || !(1..=3).contains(&slot[1])
                        || active.contains(&id)
                    {
                        return Err(invalid("Invalid simulated room selection"));
                    }
                    active.push(id);
                }
                // Active-segment readback enumerates membership independently of the requested order.
                if let Some(d) = self.drive.as_mut() {
                    let rooms: Vec<_> = slots
                        .as_chunks::<10>()
                        .0
                        .iter()
                        .take((*count).into())
                        .map(|s| (s[0], s[1]))
                        .collect();
                    d.start(&rooms, &[], matches!(self.state, 2..=4 | 8 | 13 | 16 | 18));
                }
                active.sort_unstable();
                self.settings.active_segments = active;
                self.settings.active_zones.clear();
                self.state = 5;
                Ok(Some(encode(2, &[0xaa, 1, 3, 0])?))
            }
            (2, [0xaa, 1, 5, args @ ..]) => {
                self.settings.select_zones(args)?;
                if let Some(d) = self.drive.as_mut() {
                    d.start(
                        &[],
                        &self.settings.active_zones,
                        matches!(self.state, 2..=4 | 8 | 13 | 16 | 18),
                    );
                }
                self.state = 5;
                Ok(Some(encode(2, &[0xaa, 1, 5, 0])?))
            }
            (2, [0xaa, 1, op @ (0x26 | 0x27 | 0x31), args @ ..]) => {
                let edit = self
                    .rooms
                    .edit(self.scenario.map_record.as_mut(), *op, args);
                let result = match edit {
                    Ok(()) => {
                        if let (Some(drive), Some(grid)) =
                            (&mut self.drive, &self.scenario.map_record)
                        {
                            drive.refresh_grid(grid)?;
                        }
                        0
                    }
                    Err(_) => 1,
                };
                Ok(Some(encode(2, &[0xaa, 1, *op, result])?))
            }
            (3, [0xaa, 1, id]) => self.settings.read(*id),
            (2, [0xaa, 1, id, args @ ..]) if self.settings.write(*id, args) => {
                let mut ack = vec![0xaa, 1, *id, 0];
                if matches!(id, 0x50 | 0x58 | 0x9c) {
                    ack.extend_from_slice(args);
                }
                Ok(Some(encode(2, &ack)?))
            }
            _ => Ok(None),
        }
    }
}

async fn upload_map(
    cfg: &Config,
    connector: &TlsConnector,
    part: &str,
    record: &str,
) -> io::Result<()> {
    let tcp = TcpStream::connect(cfg.https_bind).await?;
    let mut stream = connector
        .connect(ServerName::try_from("localhost").unwrap(), tcp)
        .await?;
    let body = json!({"data":record}).to_string();
    stream.write_all(format!("POST /v1/dev2pro/m7/map/list/{part} HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).as_bytes()).await?;
    stream.flush().await?;
    let mut reply = Vec::new();
    stream.take(4096).read_to_end(&mut reply).await?;
    if !reply.starts_with(b"HTTP/1.1 200 ") {
        return Err(invalid("Map upload failed"));
    }
    Ok(())
}

pub async fn run(cfg: &Config, scenario: Scenario) -> io::Result<()> {
    if !cfg.demo || !cfg.mqtt_bind.ip().is_loopback() || !cfg.https_bind.ip().is_loopback() {
        return Err(invalid("Simulator requires loopback demo endpoints"));
    }
    let mut machine = Machine::new(scenario)?;
    let connector = tls::simulator_connector(&cfg.tls_dir)?;
    loop {
        session(cfg, &connector, &mut machine).await?;
        tokio::task::yield_now().await;
    }
}

async fn session(cfg: &Config, connector: &TlsConnector, machine: &mut Machine) -> io::Result<()> {
    let tcp = TcpStream::connect(cfg.mqtt_bind).await?;
    let mut stream = connector
        .connect(ServerName::try_from("localhost").unwrap(), tcp)
        .await?;
    let mut buffer = BytesMut::new();
    wire::write(&mut stream, &Packet::Connect(Connect::new("j15-simulator"))).await?;
    if !matches!(
        wire::read(&mut stream, &mut buffer).await?,
        Packet::ConnAck(ConnAck {
            code: ConnectReturnCode::Success,
            ..
        })
    ) {
        return Err(invalid("Simulator connection refused"));
    }
    // The J15 uses a second MQTT/TLS connection alongside the MSmart channel.
    // Keep it scoped to this client session so a simulated restart drops both.
    let _aux = if machine.drive.is_some() {
        let tcp = TcpStream::connect(cfg.mqtt_bind).await?;
        let mut aux = connector
            .connect(ServerName::try_from("localhost").unwrap(), tcp)
            .await?;
        wire::write(
            &mut aux,
            &Packet::Connect(Connect::new("j15-simulator-aux")),
        )
        .await?;
        if !matches!(
            wire::read(&mut aux, &mut BytesMut::new()).await?,
            Packet::ConnAck(ConnAck {
                code: ConnectReturnCode::Success,
                ..
            })
        ) {
            return Err(invalid("Auxiliary simulator connection refused"));
        }
        Some(aux)
    } else {
        None
    };
    let mut sub = Subscribe::new("device/simulator/down", QoS::AtMostOnce);
    sub.pkid = 1;
    wire::write(&mut stream, &Packet::Subscribe(sub)).await?;
    loop {
        let packet = wire::read(&mut stream, &mut buffer).await?;
        if let Packet::Publish(p) = packet {
            let envelope: Envelope = serde_json::from_slice(&p.payload)?;
            let request = hex::decode(envelope.data)
                .map_err(|_| invalid("Invalid simulation command hex"))?;
            if let Some(reply) = machine.respond(&request)? {
                let bytes =
                    serde_json::to_vec(&json!({"nonce":envelope.nonce,"data":hex::encode(reply)}))?;
                wire::write(
                    &mut stream,
                    &Packet::Publish(Publish::new("device/simulator/up", QoS::AtMostOnce, bytes)),
                )
                .await?;
                let op = decode(&request)?.payload;
                if std::mem::take(&mut machine.restart_requested) {
                    return Ok(());
                }
                if op == [0xaa, 1, 1]
                    && machine.drive.is_some()
                    && let Some(track) = machine.track_record()
                {
                    tokio::time::timeout(
                        Duration::from_secs(3),
                        upload_map(cfg, connector, "track", track),
                    )
                    .await??;
                }
                if op == [0xaa, 1, 0x22] {
                    machine.rooms.persist_materials(&cfg.room_file())?;
                    let grid = machine
                        .drive
                        .as_ref()
                        .zip(machine.scenario.map_record.as_deref())
                        .map(|(d, record)| d.grid(record))
                        .transpose()?;
                    for (name, record) in [
                        (
                            "map",
                            grid.as_deref().or(machine.scenario.map_record.as_deref()),
                        ),
                        (
                            "user_defined_carpet",
                            machine.scenario.carpet_record.as_deref(),
                        ),
                        ("track", machine.track_record()),
                        ("semantic_data", machine.scenario.semantic_record.as_deref()),
                    ]
                    .into_iter()
                    .filter_map(|(name, record)| Some((name, record?)))
                    {
                        tokio::time::timeout(
                            Duration::from_secs(3),
                            upload_map(cfg, connector, name, record),
                        )
                        .await??;
                    }
                }
            }
        }
    }
}
