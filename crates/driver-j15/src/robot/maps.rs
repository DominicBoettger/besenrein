//! Modified Rust adaptation of Valetudo protocol or compatibility behavior. See NOTICE.
use crate::MapSnapshot;
use crate::robot::{App, Error, Result};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(crate) fn layers(map: &MapSnapshot) -> Result<impl Iterator<Item = &Value>> {
    Ok(map.json["layers"]
        .as_array()
        .ok_or(Error::Protocol)?
        .iter()
        .filter(|v| v["type"] == "segment"))
}

pub(crate) fn fingerprint(map: &MapSnapshot) -> Result<String> {
    let mut hash = Sha256::new();
    for n in [map.left, map.bottom, map.width, map.height] {
        hash.update(n.to_le_bytes());
    }
    for layer in layers(map)? {
        for geometry in [
            &layer["metaData"]["segmentId"],
            &layer["compressedPixels"],
            &layer["pixels"],
        ] {
            serde_json::to_writer(&mut hash, geometry).map_err(|_| Error::Protocol)?;
        }
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub(crate) fn segments(map: &MapSnapshot) -> Result<Vec<Value>> {
    layers(map)?.map(|l|{
        let meta=&l["metaData"];
        let mut v=json!({"__class":"ValetudoMapSegment","metaData":{},"id":segment_id(&meta["segmentId"])?.to_string()});
        for key in ["name","material"]{if let Some(value)=meta.get(key){v[key]=value.clone();}}
        Ok(v)
    }).collect()
}

pub(crate) fn segment_id(value: &Value) -> Result<u8> {
    let id = value
        .as_str()
        .and_then(|s| s.parse().ok())
        .or_else(|| value.as_u64().and_then(|v| u8::try_from(v).ok()))
        .ok_or(Error::Invalid)?;
    if id == 0 {
        return Err(Error::Invalid);
    }
    Ok(id)
}

pub(crate) fn passes(raw: Option<&Value>) -> Result<u8> {
    match raw {
        None => Ok(1),
        Some(v) => v
            .as_u64()
            .filter(|v| (1..=3).contains(v))
            .map(|v| v as u8)
            .ok_or(Error::Invalid),
    }
}

fn point(map: &MapSnapshot, x: &Value, y: &Value) -> Result<[u8; 4]> {
    let pixel = |n: &Value, limit: u16| -> Result<u16> {
        let cm = n.as_f64().ok_or(Error::Invalid)?;
        let cell = (cm / 5.).round();
        if cm < 0. || cell >= f64::from(limit) {
            return Err(Error::Invalid);
        }
        Ok(cell as u16)
    };
    let x = map
        .left
        .checked_add(pixel(x, map.width)?)
        .ok_or(Error::Invalid)?;
    let y = map
        .bottom
        .checked_add((map.height - 1) - pixel(y, map.height)?)
        .ok_or(Error::Invalid)?;
    let [xl, xh] = x.to_le_bytes();
    let [yl, yh] = y.to_le_bytes();
    Ok([xl, xh, yl, yh])
}

pub(crate) fn zone_bytes(map: &MapSnapshot, zones: &[(Value, u8)]) -> Result<Vec<u8>> {
    if zones.is_empty() || zones.len() > 5 {
        return Err(Error::Invalid);
    }
    let mut out = vec![zones.len() as u8];
    for (i, (points, n)) in zones.iter().enumerate() {
        let [a, b, c, d] = ["pA", "pB", "pC", "pD"].map(|key| &points[key]);
        if a["y"] != b["y"] || c["y"] != d["y"] || a["x"] != d["x"] || c["x"] != b["x"] {
            return Err(Error::Invalid);
        }
        let start = point(map, &a["x"], &a["y"])?;
        let end = point(map, &c["x"], &c["y"])?;
        if start[..2] == end[..2] || start[2..] == end[2..] {
            return Err(Error::Invalid);
        }
        out.push(i as u8 + 1);
        out.extend(start);
        out.extend(end);
        out.push(*n);
    }
    Ok(out)
}

pub(crate) fn room_bytes(map: &MapSnapshot, raw: &[u8], rooms: &[(u8, u8)]) -> Result<Vec<u8>> {
    if rooms.is_empty() || rooms.len() > 10 {
        return Err(Error::Invalid);
    }
    let known = segments(map)?;
    let mut bytes = vec![0; 101];
    bytes[0] = rooms.len() as u8;
    for (i, (id, n)) in rooms.iter().enumerate() {
        if rooms[..i].iter().any(|p| p.0 == *id)
            || !known.iter().any(|v| segment_id(&v["id"]) == Ok(*id))
        {
            return Err(Error::Invalid);
        }
        let start = 1 + i * 10;
        bytes[start] = *id;
        bytes[start + 1] = *n;
        bytes[start + 2] = *raw.get(34).ok_or(Error::Protocol)?;
        bytes[start + 4] = *raw.get(8).ok_or(Error::Protocol)?;
        bytes[start + 5] = *raw.get(10).ok_or(Error::Protocol)?;
    }
    Ok(bytes)
}

pub(crate) fn clean_command(app: &App, cap: &str, body: &Value) -> Result<Option<(u8, Vec<u8>)>> {
    Ok(Some(match cap {
        "MapSegmentationCapability" if body["action"] == "start_segment_action" => {
            let n = passes(body.get("iterations"))?;
            let rooms = body["segment_ids"]
                .as_array()
                .ok_or(Error::Invalid)?
                .iter()
                .map(|v| Ok((segment_id(v)?, n)))
                .collect::<Result<Vec<_>>>()?;
            (3, room_bytes(&app.map()?, &app.snapshot()?.raw, &rooms)?)
        }
        "ZoneCleaningCapability" if body["action"] == "clean" => {
            let n = passes(body.get("iterations"))?;
            let zones = body["zones"]
                .as_array()
                .ok_or(Error::Invalid)?
                .iter()
                .map(|v| (v["points"].clone(), n))
                .collect::<Vec<_>>();
            (5, zone_bytes(&app.map()?, &zones)?)
        }
        _ => return Ok(None),
    }))
}

pub(crate) async fn map_write(app: &App, cap: &str, body: &Value) -> Result<bool> {
    if let Some((op, bytes)) = clean_command(app, cap, body)? {
        app.set(op, &bytes).await?;
        return Ok(true);
    }
    if cap == "MappingPassCapability" || cap == "MapResetCapability" {
        let is_reset = cap == "MapResetCapability";
        if body["action"] != if is_reset { "reset" } else { "start_mapping" } {
            return Err(Error::Invalid);
        }
        let reply = app.query(0x20).await?;
        let mask = u16::from_le_bytes(reply.get(7..9).ok_or(Error::Protocol)?.try_into().unwrap());
        if is_reset {
            let mut ids: Vec<u8> = (1..=16).filter(|i| mask & (1 << (i - 1)) != 0).collect();
            let active = reply[4];
            if !ids.contains(&active) {
                ids.push(active)
            }
            for id in ids {
                app.set(0x24, &[2, id]).await?;
            }
            app.set(0x2d, &[0]).await?;
            app.invalidate_map()?;
        } else if mask != 0 {
            return Err(Error::Conflict);
        } else {
            app.set(1, &[10]).await?;
        }
        return Ok(true);
    }
    if cap == "CombinedVirtualRestrictionsCapability" {
        set_restrictions(app, body).await?;
        return Ok(true);
    }
    if cap == "MapSegmentRenameCapability" && body["action"] == "rename_segment" {
        let list = app.query(0x20).await?;
        let map_id = *list.get(4).ok_or(Error::Protocol)?;
        app.embedded.rename(
            segment_id(&body["segment_id"])?,
            body["name"].as_str().ok_or(Error::Invalid)?,
        )?;
        app.set(0x24, &[1, map_id]).await?;
        return Ok(true);
    }
    let (op, bytes) = match cap {
        "MapSegmentEditCapability" => match body["action"].as_str() {
            Some("join_segments") => (
                0x26,
                vec![
                    2,
                    segment_id(&body["segment_a_id"])?,
                    segment_id(&body["segment_b_id"])?,
                ],
            ),
            Some("split_segment") => {
                let map = app.map()?;
                let mut bytes = Vec::new();
                for k in ["pA", "pB"] {
                    bytes.extend(point(&map, &body[k]["x"], &body[k]["y"])?);
                }
                bytes.push(segment_id(&body["segment_id"])?);
                (0x27, bytes)
            }
            _ => return Err(Error::Invalid),
        },
        "MapSegmentMaterialControlCapability" if body["action"] == "set_material" => {
            let target = segment_id(&body["segment_id"])?;
            let mut found = false;
            let segments = segments(&app.map()?)?;
            let mut bytes = vec![segments.len().try_into().map_err(|_| Error::Invalid)?];
            for s in segments {
                let id = segment_id(&s["id"])?;
                let material = if id == target {
                    found = true;
                    body["material"].as_str()
                } else {
                    s["material"].as_str()
                };
                bytes.extend([
                    id,
                    match material {
                        Some("generic") => 0,
                        Some("wood") => 2,
                        Some("tile") => 3,
                        _ => return Err(Error::Invalid),
                    },
                ]);
            }
            if !found {
                return Err(Error::Invalid);
            }
            (0x31, bytes)
        }
        _ => return Ok(false),
    };
    app.set(op, &bytes).await?;
    Ok(true)
}

pub(crate) fn restrictions(map: &MapSnapshot) -> Result<Value> {
    let mut walls = Vec::new();
    let mut zones = Vec::new();
    for entity in map.json["entities"].as_array().ok_or(Error::Protocol)? {
        let kind = entity["type"].as_str().unwrap_or_default();
        let count = match kind {
            "virtual_wall" => 2,
            "no_go_area" | "no_mop_area" => 4,
            _ => continue,
        };
        let coords = entity["points"]
            .as_array()
            .filter(|v| v.len() == count * 2)
            .ok_or(Error::Protocol)?;
        let mut points = json!({});
        for (key, pair) in ["pA", "pB", "pC", "pD"]
            .iter()
            .zip(coords.as_chunks::<2>().0)
        {
            points[*key] = json!({"x":pair[0],"y":pair[1]});
        }
        if count == 2 {
            walls.push(json!({"__class":"ValetudoVirtualWall","metaData":{},"points":points}));
        } else {
            zones.push(json!({"__class":"ValetudoRestrictedZone","metaData":{},"type":if kind=="no_go_area"{"regular"}else{"mop"},"points":points}));
        }
    }
    Ok(
        json!({"__class":"ValetudoVirtualRestrictions","metaData":{},"virtualWalls":walls,"restrictedZones":zones}),
    )
}
async fn set_restrictions(app: &App, body: &Value) -> Result<()> {
    let map = app.map()?;
    let walls = body["virtualWalls"]
        .as_array()
        .filter(|v| v.len() <= 10)
        .ok_or(Error::Invalid)?;
    let zones = body["restrictedZones"]
        .as_array()
        .filter(|v| v.len() <= 20)
        .ok_or(Error::Invalid)?;
    let mut wall_bytes = vec![walls.len() as u8];
    let mut zone_bytes = vec![zones.len() as u8];
    let mut counts = [0; 2];
    for (index, w) in walls.iter().enumerate() {
        wall_bytes.push(index as u8 + 1);
        for key in ["pA", "pB"] {
            let p = &w["points"][key];
            wall_bytes.extend(point(&map, &p["x"], &p["y"])?);
        }
    }
    for (index, z) in zones.iter().enumerate() {
        let kind = match z["type"].as_str() {
            Some("regular") => 0,
            Some("mop") => 1,
            _ => return Err(Error::Invalid),
        };
        counts[kind] += 1;
        if counts[kind] > 10 {
            return Err(Error::Invalid);
        }
        zone_bytes.extend([kind as u8, index as u8 + 1]);
        for key in ["pA", "pC"] {
            let p = &z["points"][key];
            zone_bytes.extend(point(&map, &p["x"], &p["y"])?);
        }
    }
    app.set(0x20, &wall_bytes).await?;
    app.set(0x21, &zone_bytes).await
}

#[cfg(test)]
mod c9;
