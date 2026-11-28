//! Modified Rust adaptation of Valetudo protocol or compatibility behavior. See NOTICE.
use flate2::{Compression, write::ZlibEncoder};
use serde_json::Value;
use std::io;
const PNG: &[u8] = include_bytes!("map-wrapper.png");
#[cfg(test)]
pub fn payloads(map: &Value, include_png: bool) -> io::Result<(Vec<u8>, Vec<u8>)> {
    Publisher::default().payloads(map, include_png, false)
}

#[derive(Default)]
pub(crate) struct Publisher {
    encoder: Option<ZlibEncoder<Vec<u8>>>,
}

impl Publisher {
    pub(crate) fn payloads(
        &mut self,
        map: &Value,
        include_png: bool,
        retain_encoder: bool,
    ) -> io::Result<(Vec<u8>, Vec<u8>)> {
        let mut encoder = self
            .encoder
            .take()
            .unwrap_or_else(|| ZlibEncoder::new(Vec::new(), Compression::default()));
        {
            let mut buffered = io::BufWriter::with_capacity(4096, &mut encoder);
            serde_json::to_writer(&mut buffered, map)?;
            buffered.into_inner().map_err(|e| e.into_error())?;
        }
        let raw = if retain_encoder {
            let raw = encoder.reset(Vec::new())?;
            self.encoder = Some(encoder);
            raw
        } else {
            encoder.finish()?
        };
        if raw.len() > 1024 * 1024 {
            return Err(crate::config::invalid("Map exceeds publication limit"));
        }
        if !include_png {
            return Ok((raw, Vec::new()));
        }
        let mut png = Vec::with_capacity(PNG.len() + raw.len() + 32);
        png.extend_from_slice(&PNG[..PNG.len() - 12]);
        let label = b"ValetudoMap\0\0";
        png.extend_from_slice(&((raw.len() + label.len()) as u32).to_be_bytes());
        let start = png.len();
        png.extend_from_slice(b"zTXt");
        png.extend_from_slice(label);
        png.extend_from_slice(&raw);
        png.extend_from_slice(&crc32fast::hash(&png[start..]).to_be_bytes());
        png.extend_from_slice(&PNG[PNG.len() - 12..]);
        Ok((raw, png))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    #[test]
    fn camera_payload_embeds_identical_zlib_stream() {
        let map = serde_json::json!({"metaData":{"version":2},"layers":[],"entities":[]});
        let (raw, png) = payloads(&map, true).unwrap();
        assert_eq!(payloads(&map, false).unwrap(), (raw.clone(), Vec::new()));
        let mut json = Vec::new();
        flate2::read::ZlibDecoder::new(&*raw)
            .read_to_end(&mut json)
            .unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&json).unwrap(), map);
        assert!(png.windows(raw.len()).any(|part| part == raw));
        assert_eq!(&png[png.len() - 12..], &PNG[PNG.len() - 12..]);
    }
}
