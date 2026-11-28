//! Modified Rust adaptation of Valetudo protocol or compatibility behavior. See NOTICE.
//! Segmented "info_map" upload format from MideaMapParser.js:190-340.
use crate::invalid;
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::bufread::ZlibDecoder;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{self, Read},
    sync::Arc,
};

#[derive(Clone, Debug)]
pub struct MapSnapshot {
    pub json: Arc<Value>,
    pub left: u16,
    pub bottom: u16,
    pub width: u16,
    pub height: u16,
}

const CELLS: usize = 1_440_000;
const MAX_RUNS: usize = 24_000;

#[derive(Default)]
struct Layer {
    runs: Vec<[u32; 3]>,
    min_x: u32,
    max_x: u32,
    min_y: u32,
    max_y: u32,
    sum_x: u64,
    sum_y: u64,
    count: u32,
}
impl Layer {
    fn add(&mut self, x: u32, y: u32, n: u32) {
        if self.count == 0 {
            self.min_x = x;
            self.min_y = y;
        }
        self.min_x = self.min_x.min(x);
        self.max_x = self.max_x.max(x + n - 1);
        self.min_y = self.min_y.min(y);
        self.max_y = self.max_y.max(y);
        self.sum_x += u64::from(n) * u64::from(2 * x + n - 1) / 2;
        self.sum_y += u64::from(n) * u64::from(y);
        self.count += n;
        self.runs.push([x, y, n]);
    }
    fn object(mut self, id: u8) -> Value {
        self.runs.reverse();
        let dimension = |min: u32, max: u32, sum: u64| json!({"min":min,"max":max,"mid":(min+max).div_ceil(2),"avg":(sum+u64::from(self.count/2))/u64::from(self.count)});
        let mut meta = json!({"area":self.count*25});
        let kind = match id {
            0 => "floor",
            1 => "wall",
            _ => {
                meta["segmentId"] = json!((id - 1).to_string());
                meta["active"] = json!(false);
                meta["material"] = json!("generic");
                "segment"
            }
        };
        json!({"__class":"MapLayer","type":kind,"pixels":[],"compressedPixels":self.runs.into_flattened(),"dimensions":{
            "x":dimension(self.min_x,self.max_x,self.sum_x),"y":dimension(self.min_y,self.max_y,self.sum_y),"pixelCount":self.count
        },"metaData":meta})
    }
}

fn material(byte: u8) -> Option<u8> {
    match byte {
        100 => Some(0),
        99 | 251 | 255 => Some(1),
        1..=98 => Some(byte + 1),
        _ => None,
    }
}

pub fn parse_map(record: &str) -> io::Result<MapSnapshot> {
    parse_grid(record).map(|(_, map)| map)
}

pub(crate) fn parse_grid(record: &str) -> io::Result<(u64, MapSnapshot)> {
    parse_grid_with(record, &mut GridScratch::default())
}

#[derive(Default)]
pub(crate) struct GridScratch {
    decoder: Option<ZlibDecoder<io::Cursor<Vec<u8>>>>,
    row: Vec<u8>,
}

impl GridScratch {
    pub(crate) fn trim(&mut self) {
        if let Some(decoder) = &mut self.decoder
            && decoder.get_ref().get_ref().capacity() > 64 * 1024
        {
            decoder.reset(io::Cursor::default());
        }
    }
}

fn read_layers(
    reader: &mut impl Read,
    row: &mut [u8],
    height: u16,
) -> io::Result<BTreeMap<u8, Layer>> {
    let mut layers = BTreeMap::<u8, Layer>::new();
    let mut runs = 0;
    for y in (0..height).rev() {
        reader.read_exact(row)?;
        if y == height - 1 && row[0] != 0xaa {
            return Err(invalid("Invalid segmented map data"));
        }
        // The wire starts at the top. Collect right to left so reversing the
        // completed runs produces the established bottom-up, left-to-right order.
        let mut end = row.len();
        while end > 0 {
            let id = material(row[end - 1]);
            let mut start = end - 1;
            while start > 0 && material(row[start - 1]) == id {
                start -= 1;
            }
            if let Some(id) = id {
                runs += 1;
                if runs > MAX_RUNS {
                    return Err(invalid("Map exceeds run budget"));
                }
                layers
                    .entry(id)
                    .or_default()
                    .add(start as u32, u32::from(y), (end - start) as u32);
            }
            end = start;
        }
    }
    if reader.read(&mut [0])? != 0 {
        return Err(invalid("Invalid segmented map data"));
    }
    Ok(layers)
}

pub(crate) fn parse_grid_with(
    record: &str,
    scratch: &mut GridScratch,
) -> io::Result<(u64, MapSnapshot)> {
    if record.len() > 2 * 1024 * 1024 {
        return Err(invalid("Map record too large"));
    }
    let mut words = record.split(' ');
    if words.next() != Some("info_map") {
        return Err(invalid("Invalid map record type"));
    }
    let number = |s: Option<&str>| {
        s.and_then(|v| v.parse::<u16>().ok())
            .ok_or(invalid("Invalid map bound"))
    };
    let id = words
        .next()
        .and_then(|v| v.parse::<u64>().ok())
        .ok_or(invalid("Invalid map ID"))?;
    let left = number(words.next())?;
    let bottom = number(words.next())?;
    let width = number(words.next())?
        .checked_sub(left)
        .and_then(|v| v.checked_add(1))
        .ok_or(invalid("Invalid map width"))?;
    let height = number(words.next())?
        .checked_sub(bottom)
        .and_then(|v| v.checked_add(1))
        .ok_or(invalid("Invalid map height"))?;
    let cells = usize::from(width) * usize::from(height);
    if cells > CELLS {
        return Err(invalid("Map exceeds cell budget"));
    }
    let encoded = words.next().ok_or(invalid("Missing map pixels"))?;
    if words.next().is_some() {
        return Err(invalid("Unexpected map suffix"));
    }
    let decoding = std::time::Instant::now();
    let decoder = scratch
        .decoder
        .get_or_insert_with(|| ZlibDecoder::new(io::Cursor::new(Vec::new())));
    let input = decoder.get_mut();
    input.set_position(0);
    input.get_mut().clear();
    STANDARD
        .decode_vec(encoded, input.get_mut())
        .map_err(|_| invalid("Invalid map base64"))?;
    scratch.row.resize(usize::from(width), 0);
    let layers = read_layers(decoder, &mut scratch.row, height);
    let input = decoder.reset(io::Cursor::default());
    *decoder.get_mut() = input;
    let layers = layers?;
    crate::perf::stage(
        crate::perf::Stage::GridInflate,
        decoding,
        encoded.len(),
        cells,
    );
    let total = layers.values().map(|layer| layer.count * 25).sum::<u32>();
    let values: Vec<_> = layers
        .into_iter()
        .map(|(id, layer)| layer.object(id))
        .collect();
    let mut data = json!({"__class":"ValetudoMap","metaData":{"version":2,"nonce":uuid::Uuid::new_v4().to_string(),"totalLayerArea":total},"size":{"x":u32::from(width)*5,"y":u32::from(height)*5},"pixelSize":5,"layers":[],"entities":[]});
    data["layers"] = Value::Array(values);
    Ok((
        id,
        MapSnapshot {
            json: Arc::new(data),
            left,
            bottom,
            width,
            height,
        },
    ))
}

impl MapSnapshot {
    pub(crate) fn coordinates(&self, x: i32, y: i32) -> [i32; 2] {
        [
            (x - i32::from(self.left)) * 5,
            (i32::from(self.height) - 1 - y + i32::from(self.bottom)) * 5,
        ]
    }

    fn replace_entities(&mut self, types: &[&str], mut next: Vec<Value>) {
        if self.json["entities"].as_array().is_some_and(|entities| {
            entities
                .iter()
                .filter(|e| e["type"].as_str().is_some_and(|t| types.contains(&t)))
                .eq(next.iter())
        }) {
            return;
        }
        let data = Arc::make_mut(&mut self.json);
        if let Some(entities) = data["entities"].as_array_mut() {
            entities.retain(|e| !e["type"].as_str().is_some_and(|t| types.contains(&t)));
            entities.append(&mut next);
        }
        data["metaData"]["nonce"] = json!(uuid::Uuid::new_v4().to_string());
    }

    pub(crate) fn track(&mut self, text: &str, docked: bool) -> io::Result<()> {
        let bytes = inflate(text, 24_576)?;
        if bytes.len() % 6 != 0 {
            return Err(invalid("Invalid path data length"));
        }
        let mut entities = Vec::new();
        let mut groups = bytes.as_chunks::<6>().0.iter().peekable();
        let mut last_robot = None;
        while let Some(first) = groups.next() {
            let kind = u16::from_be_bytes([first[4], first[5]]);
            let mut points = Vec::new();
            let mut append = |p: &[u8]| {
                points.extend(self.coordinates(
                    i32::from(u16::from_be_bytes([p[0], p[1]])),
                    i32::from(u16::from_be_bytes([p[2], p[3]])),
                ))
            };
            append(first);
            while groups.peek().is_some_and(|p| p[4..] == first[4..]) {
                append(groups.next().unwrap());
            }
            if kind == 2400 {
                continue;
            }
            let pos = &points[points.len() - 2..];
            let angle = if points.len() >= 4 {
                let prev = &points[points.len() - 4..];
                (((f64::from(pos[1] - prev[1]))
                    .atan2(f64::from(pos[0] - prev[0]))
                    .to_degrees()
                    + 0.5)
                    .floor() as i32
                    + 90)
                    % 360
            } else {
                0
            };
            last_robot = Some(
                json!({"__class":"PointMapEntity","type":"robot_position","metaData":{"angle":angle},"points":pos}),
            );
            if !matches!(kind, 10 | 20 | 40 | 120 | 160 | 170 | 180 | 190) {
                entities.push(json!({"__class":"PathMapEntity","type":"path","metaData":{"vendorPathType":kind},"points":points}));
            }
        }
        if docked
            && let Some(dock) = self.json["entities"]
                .as_array()
                .and_then(|a| a.iter().find(|e| e["type"] == "charger_location"))
        {
            let mut robot = dock.clone();
            robot["type"] = json!("robot_position");
            last_robot = Some(robot);
        }
        entities.extend(last_robot);
        self.replace_entities(&["robot_position", "path", "predicted_path"], entities);
        Ok(())
    }

    pub(crate) fn active_zones(&mut self, body: &[u8]) -> io::Result<()> {
        let Some((&count, zones)) = body.split_first() else {
            return Err(invalid("Missing active zone count"));
        };
        if count > 5 || zones.len() != usize::from(count) * 10 {
            return Err(invalid("Invalid active zone records"));
        }
        let coord = |a: &[u8]| i32::from(u16::from_le_bytes([a[0], a[1]]));
        let entities=zones.as_chunks::<10>().0.iter().map(|z|{
            let [x1,y1]=self.coordinates(coord(&z[2..]),coord(&z[4..]));
            let [x2,y2]=self.coordinates(coord(&z[6..]),coord(&z[8..]));
            let (a,b,c,d)=(x1.min(x2),y1.min(y2),x1.max(x2),y1.max(y2));
            json!({"__class":"PolygonMapEntity","type":"active_zone","points":[a,b,c,b,c,d,a,d],"metaData":{}})
        }).collect();
        self.replace_entities(&["active_zone"], entities);
        Ok(())
    }

    pub(crate) fn map_reply(&mut self, id: u8, packet: &[u8], docked: bool) -> io::Result<()> {
        let f = crate::decode(packet)?;
        if f.kind != 3 || !f.payload.starts_with(&[0xaa, 1, id]) {
            return Err(invalid("Invalid map reply header"));
        }
        let body = &f.payload[3..];
        let le = |a: &[u8]| i32::from(u16::from_le_bytes([a[0], a[1]]));
        match id {
            0x24 if body.len() >= 7 => {
                let x = le(&body[1..]);
                let y = le(&body[3..]);
                let angle = (360 - le(&body[5..])).rem_euclid(360);
                let mut entities = Vec::new();
                if (x, y) != (0, 0) {
                    let mut point = json!({"__class":"PointMapEntity","points":self.coordinates(x,y),"metaData":{"angle":angle},"type":"charger_location"});
                    entities.push(point.clone());
                    if docked {
                        point["type"] = json!("robot_position");
                        entities.push(point);
                    }
                }
                self.replace_entities(
                    if docked {
                        &["charger_location", "robot_position"]
                    } else {
                        &["charger_location"]
                    },
                    entities,
                );
            }
            0x27 => self.active_zones(body)?,
            0x30 if !body.is_empty() && body.len() == 1 + usize::from(body[0]) => {
                let active = |layer: &Value| {
                    layer["metaData"]["segmentId"]
                        .as_str()
                        .and_then(|s| s.parse::<u8>().ok())
                        .is_some_and(|id| body[1..].contains(&id))
                };
                if self.json["layers"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|l| l["type"] == "segment")
                    .all(|layer| layer["metaData"]["active"].as_bool() == Some(active(layer)))
                {
                    return Ok(());
                }
                let data = Arc::make_mut(&mut self.json);
                if let Some(layers) = data["layers"].as_array_mut() {
                    for layer in layers.iter_mut().filter(|l| l["type"] == "segment") {
                        layer["metaData"]["active"] = json!(active(layer));
                    }
                }
            }
            _ => return Err(invalid("Invalid map detail payload")),
        }
        Ok(())
    }

    pub(crate) fn room_metadata(&mut self, path: &std::path::Path) -> io::Result<()> {
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(128 * 1024 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > 128 * 1024 {
            return Err(invalid("Room metadata too large"));
        }
        let rooms: Value = serde_json::from_slice(&bytes)?;
        let data = Arc::make_mut(&mut self.json);
        let Some(rooms) = rooms["rooms"].as_array() else {
            return Ok(());
        };
        for l in data["layers"]
            .as_array_mut()
            .into_iter()
            .flatten()
            .filter(|l| l["type"] == "segment")
        {
            let m = &mut l["metaData"];
            let id = m["segmentId"].as_str().and_then(|s| s.parse::<u64>().ok());
            if let Some(room) = rooms.iter().find(|r| {
                id.is_some()
                    && (r["id"]
                        .as_u64()
                        .or_else(|| r["id"].as_str().and_then(|s| s.parse().ok())))
                        == id
            }) {
                m["material"] = json!(match room["groundMaterialType"].as_u64() {
                    Some(3) => "tile",
                    Some(2) => "wood",
                    _ => "generic",
                });
                if let Some(name) = room["name"]
                    .as_str()
                    .filter(|n| !n.is_empty() && n.len() <= 256 && *n != "\u{672a}\u{547d}\u{540d}")
                {
                    m["name"] = json!(name);
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn inflate(text: &str, max: usize) -> io::Result<Vec<u8>> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    if text.len() > 2 * 1024 * 1024 {
        return Err(invalid("Map part exceeds input budget"));
    }
    let bytes = STANDARD
        .decode(text)
        .map_err(|_| invalid("Invalid map part base64"))?;
    let mut decoded = Vec::new();
    ZlibDecoder::new(&bytes[..])
        .take(max as u64 + 1)
        .read_to_end(&mut decoded)?;
    if decoded.len() > max {
        return Err(invalid("Map part exceeds output budget"));
    }
    Ok(decoded)
}

impl MapSnapshot {
    pub(crate) fn update_part(&mut self, part: &str, text: &str, docked: bool) -> io::Result<bool> {
        match part {
            "track" => self.track(text, docked)?,
            "semantic_data" => {
                let entities = crate::obstacles::entities(self, text)?;
                self.replace_entities(&["obstacle"], entities);
            }
            "user_defined_carpet" => {
                let mut carpets = BTreeMap::new();
                if !text.is_empty() {
                    // The optional bitmap follows the descriptors; the installed renderer uses the boxes.
                    let bytes = inflate(text, CELLS + 2 + 255 * 14 + 8)?;
                    let [2, count, data @ ..] = bytes.as_slice() else {
                        return Err(invalid("Invalid carpet format"));
                    };
                    let entries = data
                        .get(..usize::from(*count) * 14)
                        .ok_or(invalid("Truncated carpet list"))?;
                    for entry in entries.as_chunks::<14>().0 {
                        let coord =
                            |i: usize| i32::from(u16::from_be_bytes([entry[i], entry[i + 1]]));
                        let [left, top] = self.coordinates(coord(6), coord(8) + 1);
                        let [right, bottom] = self.coordinates(coord(10) + 1, coord(12));
                        carpets.insert(entry[0],json!({"__class":"PolygonMapEntity","type":"carpet",
                            "points":[left,top,right,top,right,bottom,left,bottom],"metaData":{"id":entry[0]}}));
                    }
                }
                self.replace_entities(&["carpet"], carpets.into_values().collect());
            }
            "virtual" | "forbidden" | "mop_forbidden" => {
                let (prefix, kind, class) = match part {
                    "virtual" => ("line", "virtual_wall", "LineMapEntity"),
                    "forbidden" => ("forbid_zone", "no_go_area", "PolygonMapEntity"),
                    _ => ("forbid_zone", "no_mop_area", "PolygonMapEntity"),
                };
                if text.len() > 8192 {
                    return Err(invalid("Restriction record too large"));
                }
                let mut entities = Vec::new();
                if !text.is_empty() {
                    let mut words = text.split_whitespace();
                    if words.next() != Some(prefix) {
                        return Err(invalid("Unknown restriction type"));
                    }
                    let mut coords = words
                        .map(|v| {
                            v.parse::<u16>()
                                .map_err(|_| invalid("Invalid restriction coordinate"))
                        })
                        .collect::<io::Result<Vec<_>>>()?;
                    coords.pop().ok_or(invalid("Missing restriction suffix"))?;
                    if coords.len() % 4 != 0 {
                        return Err(invalid("Incomplete restriction coordinates"));
                    }
                    for p in coords.as_chunks::<4>().0 {
                        let [x1, y1] = self.coordinates(p[0].into(), p[1].into());
                        let [x2, y2] = self.coordinates(p[2].into(), p[3].into());
                        let points = if part == "virtual" {
                            vec![x1, y1, x2, y2]
                        } else {
                            let (a, b, c, d) = (x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2));
                            vec![a, b, c, b, c, d, a, d]
                        };
                        entities.push(
                            json!({"__class":class,"type":kind,"points":points,"metaData":{}}),
                        );
                    }
                }
                self.replace_entities(&[kind], entities);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulator::Scenario;
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write;

    fn packed(bytes: &[u8]) -> String {
        let mut zip = ZlibEncoder::new(Vec::new(), Compression::fast());
        zip.write_all(bytes).unwrap();
        STANDARD.encode(zip.finish().unwrap())
    }
    fn base() -> MapSnapshot {
        let scenario: Scenario = serde_json::from_str(include_str!(
            "../../../fixtures/source-derived/cleaning.json"
        ))
        .unwrap();
        parse_map(scenario.map_record.as_deref().unwrap()).unwrap()
    }
    #[test]
    fn restriction_and_path_layers_replace_only_affected_entities() {
        let mut map = base();
        map.update_part("forbidden", "forbid_zone 0 0 2 2 1", false)
            .unwrap();
        map.update_part("mop_forbidden", "forbid_zone 1 1 2 2 1", false)
            .unwrap();
        map.update_part("virtual", "line 0 0 3 3 1", false).unwrap();
        map.update_part(
            "track",
            &packed(&[0, 0, 0, 0, 9, 96, 0, 1, 0, 2, 0, 100, 0, 2, 0, 2, 0, 100]),
            false,
        )
        .unwrap();
        assert_eq!(
            map.json["entities"][0]["points"],
            json!([0, 5, 10, 5, 10, 15, 0, 15])
        );
        assert_eq!(map.json["entities"][3]["points"], json!([5, 5, 10, 5]));
        assert_eq!(map.json["entities"][4]["metaData"]["angle"], 90);
        map.update_part("forbidden", "", false).unwrap();
        assert_eq!(map.json["entities"].as_array().unwrap().len(), 4);
        map.update_part("semantic_data", "", false).unwrap();
        for text in ["junk", "line", "line bad 1", "line 1 0", "line 1 1 0"] {
            assert!(map.update_part("virtual", text, false).is_err());
        }
        assert!(!map.update_part("unknown", "", false).unwrap());
        assert!(map.track(&packed(&[0]), false).is_err());
        assert!(inflate("????", 10).is_err());
        assert!(inflate(&packed(&[0; 11]), 10).is_err());
    }

    #[test]
    fn dock_and_active_map_details_and_room_names() {
        let mut map = base();
        let frame = |id, args: &[u8]| {
            let mut p = vec![0xaa, 1, id];
            p.extend_from_slice(args);
            crate::encode(3, &p).unwrap()
        };
        let dock = frame(0x24, &[1, 1, 0, 2, 0, 90, 0]);
        map.map_reply(0x24, &dock, true).unwrap();
        assert_eq!(map.json["entities"][0]["type"], "charger_location");
        assert_eq!(map.json["entities"][0]["points"], json!([5, 5]));
        assert_eq!(map.json["entities"][1]["metaData"]["angle"], 270);
        map.track("", true).unwrap();
        assert_eq!(map.json["entities"][1]["points"], json!([5, 5]));
        map.map_reply(0x30, &frame(0x30, &[1, 1]), true).unwrap();
        assert_eq!(map.json["layers"][1]["metaData"]["active"], true);
        map.map_reply(
            0x27,
            &frame(0x27, &[1, 1, 2, 1, 0, 2, 0, 2, 0, 1, 0]),
            false,
        )
        .unwrap();
        assert_eq!(map.json["entities"][2]["type"], "active_zone");
        assert!(map.map_reply(0x27, &dock, false).is_err());
        assert!(map.map_reply(0x27, &frame(0x27, &[2]), false).is_err());
        map.map_reply(0x24, &frame(0x24, &[0; 7]), false).unwrap();
        assert!(
            map.json["entities"]
                .as_array()
                .unwrap()
                .iter()
                .all(|x| x["type"] != "charger_location")
        );
        let tmp = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(tmp.path(),br#"{"rooms":[{"id":"1","name":"Study","groundMaterialType":3},{"id":2,"groundMaterialType":2}]}"#).unwrap();
        map.room_metadata(tmp.path()).unwrap();
        assert_eq!(map.json["layers"][1]["metaData"]["name"], "Study");
        assert_eq!(map.json["layers"][2]["metaData"]["material"], "wood");
    }

    #[test]
    fn map_limits_and_rle() {
        let map = parse_map(&format!("info_map 1 0 0 2 0 {}", packed(&[170, 100, 100]))).unwrap();
        assert_eq!(map.json["layers"][0]["type"], "floor");
        assert_eq!(map.json["layers"][0]["compressedPixels"], json!([1, 0, 2]));
        for text in [
            "other",
            "info_map bad",
            "info_map 1 x",
            "info_map 1 2 2 1 2 A",
            "info_map 1 2 2 2 1 A",
            "info_map 1 0 0 0 0",
            "info_map 1 0 0 0 0 AA== b",
            "info_map 1 0 0 0 0 AA==",
            "info_map 1 0 0 2000 2000 AA==",
        ] {
            assert!(parse_map(text).is_err());
        }
        assert!(parse_map(&format!("info_map 1 0 0 0 0 {}", packed(&[0]))).is_err());
        assert!(parse_map(&format!("info_map 1 0 0 0 0 {}", packed(&[0xaa, 0]))).is_err());
    }
}

#[cfg(test)]
mod limits {
    use super::*;
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write;
    fn zip(bytes: &[u8]) -> String {
        let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
        z.write_all(bytes).unwrap();
        STANDARD.encode(z.finish().unwrap())
    }
    #[test]
    fn map_field_caps_reject_excess_input_and_excess_expansion() {
        let long = "A".repeat(2 * 1024 * 1024 + 1);
        assert!(parse_map(&long).is_err());
        assert!(inflate(&long, 1).is_err());
        let mut pixels: Vec<_> = (0..30_000).map(|i| (i % 2 + 1) as u8).collect();
        pixels[0] = 170;
        assert!(parse_map(&format!("info_map 1 0 0 299 99 {}", zip(&pixels))).is_err());
        let mut map = parse_map(&format!("info_map 1 0 0 2 0 {}", zip(&[170, 1, 2]))).unwrap();
        assert!(map.update_part("virtual", &long, false).is_err());
        map.track(&zip(&[0, 1, 0, 1, 0, 170]), true).unwrap();
        assert_eq!(map.json["entities"].as_array().unwrap().len(), 1);
        assert_eq!(map.json["entities"][0]["type"], "robot_position");
        map.map_reply(
            0x24,
            &crate::encode(3, &[0xaa, 1, 0x24, 1, 1, 0, 1, 0, 0, 0]).unwrap(),
            false,
        )
        .unwrap();
        for (kind, payload) in [
            (2, &[0xaa, 1, 0x24][..]),
            (3, &[0xaa, 1, 0x24]),
            (3, &[0xaa, 1, 0x27]),
            (3, &[0xaa, 1, 0x30]),
            (3, &[0xaa, 1, 0x30, 2, 1]),
        ] {
            assert!(
                map.map_reply(payload[2], &crate::encode(kind, payload).unwrap(), false)
                    .is_err()
            );
        }
        let file = tempfile::NamedTempFile::new().unwrap();
        for content in [
            "{}",
            r#"{"rooms":[]}"#,
            r#"{"rooms":[{"id":"1","name":""},{"id":2,"name":"\u672a\u547d\u540d"}]}"#,
        ] {
            std::fs::write(file.path(), content).unwrap();
            map.room_metadata(file.path()).unwrap();
            assert!(map.json["layers"][0]["metaData"].get("name").is_none());
        }
        let very_long = serde_json::json!({"rooms":[{"id":1,"name":"A".repeat(257)}]});
        std::fs::write(file.path(), serde_json::to_vec(&very_long).unwrap()).unwrap();
        map.room_metadata(file.path()).unwrap();
        assert!(map.json["layers"][0]["metaData"].get("name").is_none());
        file.as_file().set_len(128 * 1024 + 1).unwrap();
        assert!(map.room_metadata(file.path()).is_err());
    }
}
