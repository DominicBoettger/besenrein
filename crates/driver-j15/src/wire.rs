use super::invalid;
use bytes::BytesMut;
use mqttbytes::{Error, v4::*};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const MQTT_LIMIT: usize = 64 * 1024;

pub(crate) async fn read<R: AsyncRead + Unpin>(
    stream: &mut R,
    buffer: &mut BytesMut,
) -> io::Result<Packet> {
    loop {
        match mqttbytes::v4::read(buffer, MQTT_LIMIT) {
            Ok(packet) => return Ok(packet),
            Err(Error::InsufficientBytes(_)) => (),
            Err(_) => return Err(invalid("Invalid MQTT packet")),
        }
        let mut chunk = [0; 2048];
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        buffer.extend_from_slice(&chunk[..n]);
    }
}

pub(crate) async fn write<W: AsyncWrite + Unpin>(
    writer: &mut W,
    packet: &Packet,
) -> io::Result<()> {
    let start = std::time::Instant::now();
    let mut data = BytesMut::new();
    match packet {
        Packet::Connect(p) => p.write(&mut data),
        Packet::ConnAck(p) => p.write(&mut data),
        Packet::Publish(p) => p.write(&mut data),
        Packet::PubAck(p) => p.write(&mut data),
        Packet::Subscribe(p) => p.write(&mut data),
        Packet::SubAck(p) => p.write(&mut data),
        Packet::PingResp => PingResp.write(&mut data),
        _ => return Err(invalid("Unsupported MQTT packet")),
    }
    .map_err(|_| invalid("MQTT encoding failed"))?;
    writer.write_all(&data).await?;
    writer.flush().await?;
    if let Packet::Publish(p) = packet {
        crate::perf::stage(
            crate::perf::Stage::FirmwarePublish,
            start,
            0,
            p.payload.len(),
        );
    }
    Ok(())
}
