//! Modified Rust adaptation of Valetudo protocol or compatibility behavior. See NOTICE.
//! MSmartPacket.js and BEightParser.js at the revision in docs/UPSTREAM.md.
use std::io;
use std::sync::Arc;

use super::invalid;

#[derive(Debug, PartialEq, Eq)]
pub struct Frame<'a> {
    pub kind: u8,
    pub device: u8,
    pub message_id: u8,
    pub protocol: u8,
    pub device_protocol: u8,
    pub payload: &'a [u8],
}

fn checksum(bytes: &[u8]) -> u8 {
    bytes
        .iter()
        .copied()
        .fold(0u8, u8::wrapping_add)
        .wrapping_neg()
}

pub fn encode(kind: u8, payload: &[u8]) -> io::Result<Vec<u8>> {
    if payload.len() > 245 {
        return Err(invalid("MSmart payload exceeds 245 bytes"));
    }
    let mut frame = Vec::with_capacity(11 + payload.len());
    frame.extend_from_slice(&[
        0xaa,
        (10 + payload.len()) as u8,
        0xb8,
        0,
        0,
        0,
        0,
        0,
        0,
        kind,
    ]);
    frame.extend_from_slice(payload);
    frame.push(checksum(&frame[1..]));
    Ok(frame)
}

pub fn decode(bytes: &[u8]) -> io::Result<Frame<'_>> {
    if bytes.len() < 11 || bytes[0] != 0xaa || bytes.len() != bytes[1] as usize + 1 {
        return Err(invalid("Invalid MSmart header or length"));
    }
    let last = bytes.len() - 1;
    if checksum(&bytes[1..last]) != bytes[last] {
        return Err(invalid("Invalid MSmart checksum"));
    }
    Ok(Frame {
        device: bytes[2],
        message_id: bytes[6],
        protocol: bytes[7],
        device_protocol: bytes[8],
        kind: bytes[9],
        payload: &bytes[10..last],
    })
}

pub fn work_command(action: &str) -> io::Result<Vec<u8>> {
    let value = match action {
        "home" => 1,
        "start" => 4,
        "pause" => 5,
        "resume" => 6,
        "stop" => 7,
        _ => return Err(invalid("Unknown work action")),
    };
    encode(2, &[0xaa, 1, 1, value])
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub battery: u8,
    pub status: String,
    pub raw: Arc<[u8]>,
}

impl Snapshot {
    pub fn parse(packet: &[u8]) -> io::Result<Self> {
        let frame = decode(packet)?;
        let data = frame.payload;
        if frame.device != 0xb8
            || !matches!(frame.kind, 3 | 4)
            || !data.starts_with(&[0xaa, 1, 1])
            || data.len() < 37
            || data[13] > 100
        {
            return Err(invalid("Invalid J15 status"));
        }
        let state = match data[3] {
            1 | 14 => "returning",
            2..=4 | 8 | 13 | 16 | 18 => "docked",
            5 => "cleaning",
            6 | 15 | 20 | 21 => "paused",
            7 | 10 | 23 => "idle",
            9 => "error",
            11 | 12 | 19 | 22 => "moving",
            17 => "manual_control",
            _ => return Err(invalid("Unknown J15 work status")),
        };
        let status = if data[35] > 0 { "error" } else { state };
        Ok(Self {
            battery: data[13],
            status: status.to_owned(),
            raw: Arc::from(data),
        })
    }
}
