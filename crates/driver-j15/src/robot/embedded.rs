use crate::robot::{App, Error, Result};
use axum::{
    body::Body,
    extract::{Path as Param, State},
    http::header,
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    process::Command,
};
use tokio_util::io::ReaderStream;
use uuid::Uuid;

pub(crate) struct Embedded {
    pub root: PathBuf,
    pub provision_addr: SocketAddr,
}
impl Embedded {
    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }
    async fn command(&self, program: &str, args: &[&str]) -> Result<String> {
        let program = if self.root == Path::new("/") {
            PathBuf::from(program)
        } else {
            self.root.join("bin").join(program)
        };
        let mut child = Command::new(program)
            .args(args)
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| Error::Offline)?;
        let mut pipe = child
            .stdout
            .take()
            .ok_or(Error::Offline)?
            .take(128 * 1024 + 1);
        let mut bytes = Vec::new();
        let outcome = tokio::time::timeout(Duration::from_secs(6), async {
            pipe.read_to_end(&mut bytes).await?;
            if bytes.len() > 128 * 1024 {
                return Err(std::io::Error::other("Output limit"));
            }
            child.wait().await
        })
        .await
        .map_err(|_| Error::Offline)?
        .map_err(|_| Error::Protocol)?;
        if !outcome.success() {
            return Err(Error::Offline);
        }
        String::from_utf8(bytes).map_err(|_| Error::Protocol)
    }

    pub async fn sound(&self) -> Result<()> {
        self.command("mp3aplay", &["/oem/sound/2.mp3"])
            .await
            .map(|_| ())
    }
    pub async fn wifi(&self, scan: bool) -> Result<Value> {
        if scan {
            let text = self.command("iw", &["dev", "wlan0", "scan"]).await?;
            let mut networks = Vec::new();
            let mut current = None;
            for line in text.lines() {
                if let Some(line) = line.strip_prefix("BSS ") {
                    if let Some(network) = current.take() {
                        networks.push(network);
                    }
                    if networks.len() == 50 {
                        break;
                    }
                    let id = line.split(['(', ' ']).next().unwrap_or_default();
                    current = Some(
                        json!({"__class":"ValetudoWifiNetwork","metaData":{},"bssid":id,"details":{}}),
                    );
                } else if let Some(network) = &mut current {
                    parse_wifi_line(&mut network["details"], line);
                }
            }
            if let Some(network) = current {
                networks.push(network);
            }
            return Ok(json!(networks));
        }
        let text = self.command("iw", &["dev", "wlan0", "link"]).await?;
        let mut value =
            json!({"__class":"ValetudoWifiStatus","metaData":{},"state":"unknown","details":{}});
        if let Some(rest) = text.strip_prefix("Connected to ") {
            value["state"] = json!("connected");
            let details = &mut value["details"];
            details["bssid"] = json!(rest.split_whitespace().next().ok_or(Error::Protocol)?);
            for line in text.lines() {
                parse_wifi_line(details, line);
            }
            details["frequency"] = json!("2.4ghz");
            let ips = self.command("ip", &["-o", "addr", "show"]).await?;
            let mut addrs: Vec<_> = ips
                .lines()
                .filter_map(|l| {
                    let parts: Vec<_> = l.split_whitespace().collect();
                    let index = parts.iter().position(|k| *k == "inet" || *k == "inet6")?;
                    let addr = parts
                        .get(index + 1)?
                        .split('/')
                        .next()?
                        .parse::<std::net::IpAddr>()
                        .ok()?;
                    (!addr.is_loopback()).then(|| addr.to_string())
                })
                .collect();
            addrs.sort();
            addrs.dedup();
            details["ips"] = json!(addrs);
        } else if text.trim() == "Not connected." {
            value["state"] = json!("not_connected");
        }
        Ok(value)
    }

    pub async fn provision(&self, body: &Value) -> Result<()> {
        let ssid = body["ssid"].as_str().ok_or(Error::Invalid)?;
        let creds = &body["credentials"];
        let password = creds["typeSpecificSettings"]["password"]
            .as_str()
            .ok_or(Error::Invalid)?;
        if creds["type"] != "wpa2_psk"
            || ssid.is_empty()
            || ssid.len() > 32
            || password.len() > 64
            || [ssid, password]
                .iter()
                .any(|s| s.contains(['\r', '\n', '\0']))
        {
            return Err(Error::Invalid);
        }
        tokio::time::timeout(Duration::from_secs(15),async{
            let mut stream=TcpStream::connect(self.provision_addr).await.map_err(|_|Error::Offline)?;
            stream.write_all(&provision_packet(213,&[0])).await.map_err(|_|Error::Offline)?;
            let mut sent=false;
            loop{
                let mut header=[0;6];stream.read_exact(&mut header).await.map_err(|_|Error::Offline)?;
                if header[..2]!=[0xee,1]{return Err(Error::Protocol)}
                let id=u16::from_be_bytes([header[2],header[3]]);
                let len=u16::from_be_bytes([header[4],header[5]]) as usize;
                if len>1024{return Err(Error::Protocol)}
                let mut data=vec![0;len+1];stream.read_exact(&mut data).await.map_err(|_|Error::Offline)?;
                if header[2..].iter().chain(&data[..len]).copied().fold(0u8,u8::wrapping_add)!=data[len]{return Err(Error::Protocol)}
                match id{
                    0x80d5 if !sent && len>1=>{
                        let nonce=u64::from_le_bytes(Uuid::new_v4().as_bytes()[..8].try_into().unwrap());
                        let contents=format!("{ssid}\n{password}\nhttps://euprod.mzrobo.com/\nGMT+00:00\n{nonce}\n1,13\nDE");
                        stream.write_all(&provision_packet(208,contents.as_bytes())).await.map_err(|_|Error::Offline)?;
                        sent=true;
                    }
                    0x80d0 if sent=>return if len>0&&data[0]==0{Ok(())}else{Err(Error::Protocol)},
                    _=>()
                }
            }
        }).await.map_err(|_|Error::Offline)?
    }
}

fn provision_packet(id: u16, body: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0xee, 1];
    bytes.extend(id.to_be_bytes());
    bytes.extend((body.len() as u16).to_be_bytes());
    bytes.extend(body);
    bytes.push(bytes[2..].iter().copied().fold(0u8, u8::wrapping_add));
    bytes
}

fn parse_wifi_line(details: &mut Value, line: &str) {
    if let Some((key, val)) = line.trim().split_once(':') {
        let val = val.trim();
        match key {
            "SSID" => details["ssid"] = json!(val),
            "signal" | "tx bitrate" => {
                if let Some(n) = val
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse::<f64>().ok())
                {
                    details[if key == "signal" { "signal" } else { "upspeed" }] = json!(n);
                }
            }
            _ => (),
        }
    }
}

pub async fn image(State(app): State<App>, Param(id): Param<String>) -> Result<Response> {
    if app.snapshot()?.raw.get(70).ok_or(Error::Protocol)? & 8 == 0 {
        return Err(Error::Missing);
    }
    let map = app.map()?;
    let path = map.json["entities"]
        .as_array()
        .and_then(|entries| {
            entries
                .iter()
                .find(|e| e["type"] == "obstacle" && e["metaData"]["id"] == id)
        })
        .and_then(|e| e["metaData"]["image"].as_str())
        .ok_or(Error::Missing)?;
    let filename = path
        .strip_prefix("/userdata/aiimgs/")
        .filter(|name| !name.contains('/') && name.ends_with(".jpg"))
        .ok_or(Error::Missing)?;
    let dir = app.embedded.path("userdata/aiimgs");
    let path = tokio::fs::canonicalize(dir.join(filename))
        .await
        .map_err(|_| Error::Missing)?;
    if path.parent() != Some(dir.as_path()) {
        return Err(Error::Missing);
    }
    let file = tokio::fs::File::open(path)
        .await
        .map_err(|_| Error::Missing)?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::CONTENT_DISPOSITION, "inline"),
        ],
        Body::from_stream(ReaderStream::with_capacity(file, 32 * 1024)),
    )
        .into_response())
}

impl Embedded {
    pub fn rename(&self, id: u8, name: &str) -> Result<()> {
        use std::{
            fs,
            io::{Read, Write},
            os::unix::fs::{MetadataExt, OpenOptionsExt},
        };
        if name.chars().count() > 64 {
            return Err(Error::Invalid);
        }
        let path = self.path("oem/slam/room_cfg02.settings");
        let mut bytes = Vec::new();
        let file = fs::File::open(&path).map_err(|_| Error::Missing)?;
        let metadata = file.metadata().map_err(|_| Error::Storage)?;
        file.take(100001)
            .read_to_end(&mut bytes)
            .map_err(|_| Error::Storage)?;
        if bytes.len() > 100000 {
            return Err(Error::Limit);
        }
        let mut doc: Value = serde_json::from_slice(&bytes).map_err(|_| Error::Protocol)?;
        let room = doc["rooms"]
            .as_array_mut()
            .and_then(|rooms| {
                rooms
                    .iter_mut()
                    .find(|r| crate::robot::maps::segment_id(&r["id"]) == Ok(id))
            })
            .ok_or(Error::Invalid)?;
        room["name"] = json!(name);
        let tmp = path.with_file_name(format!(".rooms-{}", Uuid::new_v4()));
        let write = || -> std::io::Result<()> {
            let mut out = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)?;
            out.write_all(&serde_json::to_vec(&doc)?)?;
            std::os::unix::fs::chown(&tmp, Some(metadata.uid()), Some(metadata.gid()))?;
            out.set_permissions(metadata.permissions())?;
            out.sync_all()?;
            fs::rename(&tmp, &path)?;
            fs::File::open(path.parent().unwrap())?.sync_all()
        };
        if write().is_err() {
            let _ = fs::remove_file(tmp);
            return Err(Error::Storage);
        }
        Ok(())
    }
    pub fn room_names(&self) -> Option<Value> {
        use std::{fs::File, io::Read};
        let path = self.path("oem/slam/room_cfg02.settings");
        let file = File::open(path).ok()?;
        if file.metadata().ok()?.len() > 100000 {
            return None;
        }
        serde_json::from_reader(file.take(100001)).ok()
    }
}
