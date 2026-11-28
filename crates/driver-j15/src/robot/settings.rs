//! Modified Rust adaptation of Valetudo protocol or compatibility behavior. See NOTICE.
use crate::robot::{App, Error, Result};
use serde_json::{Value, json};

// Field positions are relative to the complete AA 01 payload, as in BEightParser.
struct Setting {
    key: &'static str,
    query: u8,
    index: usize,
    mask: u8,
    values: &'static [(&'static str, u8)],
    write: Write,
}

enum Write {
    Bytes(u8, &'static [u8]),
    CarpetMode,
    CarpetBit(u8),
    DockField(usize),
    EmptyInterval,
}

use Write::*;
const BOOL: &[(&str, u8)] = &[("off", 0), ("on", 1)];
const FAN: &[(&str, u8)] = &[("min", 4), ("low", 1), ("medium", 2), ("high", 3)];
const WATER: &[(&str, u8)] = &[
    ("min", 101),
    ("low", 108),
    ("medium", 115),
    ("high", 120),
    ("max", 130),
];
const MODE: &[(&str, u8)] = &[
    ("vacuum_and_mop", 0),
    ("vacuum", 1),
    ("mop", 2),
    ("vacuum_then_mop", 3),
];

fn toggle(index: usize, mask: u8, selector: &'static [u8]) -> Setting {
    Setting {
        key: "enabled",
        query: 1,
        index,
        mask,
        values: BOOL,
        write: Bytes(0x9c, selector),
    }
}

fn setting(cap: &str) -> Option<Setting> {
    let (key, query, index, values, write): (_, _, _, &'static [(&str, u8)], _) = match cap {
        "FanSpeedControlCapability" => ("name", 1, 8, FAN, Bytes(0x50, &[])),
        "OperationModeControlCapability" => ("name", 1, 34, MODE, Bytes(0x58, &[])),
        "WaterUsageControlCapability" => ("name", 1, 10, WATER, Bytes(0x51, &[])),
        "MopDockMopDryingTimeControlCapability" => (
            "duration",
            0x94,
            3,
            &[("2h", 5), ("3h", 6), ("cold", 7)],
            Bytes(0x9b, &[]),
        ),
        "MopDockMopWashTemperatureControlCapability" => (
            "temperature",
            1,
            55,
            &[("cold", 0), ("warm", 2), ("hot", 1)],
            Bytes(0xc5, &[]),
        ),
        "CleanRouteControlCapability" => (
            "route",
            0xaa,
            3,
            &[("quick", 0), ("normal", 1), ("deep", 2)],
            Bytes(0xc9, &[0]),
        ),
        "CarpetSensorModeControlCapability" => (
            "mode",
            0xab,
            3,
            &[("avoid", 3), ("off", 1), ("lift", 2)],
            CarpetMode,
        ),
        "AutoEmptyDockAutoEmptyDurationControlCapability" => (
            "duration",
            1,
            59,
            &[("short", 1), ("medium", 2), ("long", 3)],
            Bytes(0xc7, &[]),
        ),
        "AutoEmptyDockAutoEmptyIntervalControlCapability" => (
            "interval",
            1,
            28,
            &[
                ("off", 0),
                ("normal", 1),
                ("frequent", 2),
                ("infrequent", 3),
            ],
            EmptyInterval,
        ),
        "CarpetModeControlCapability" => {
            return Some(Setting {
                key: "enabled",
                query: 0xab,
                index: 4,
                mask: 4,
                values: BOOL,
                write: CarpetBit(4),
            });
        }
        "KeyLockCapability" => return Some(toggle(45, 1, &[1])),
        "MopDockMopAutoDryingControlCapability" => return Some(toggle(56, 16, &[0x14])),
        "MopExtensionControlCapability" => return Some(toggle(65, 32, &[0x26])),
        "MopExtensionFurnitureLegHandlingControlCapability" => {
            return Some(toggle(68, 32, &[0x2f]));
        }
        "MopTwistControlCapability" => return Some(toggle(68, 16, &[0x2e])),
        "CameraLightControlCapability" => return Some(toggle(53, 8, &[0xb])),
        "ObstacleAvoidanceControlCapability" => return Some(toggle(68, 8, &[0x2c])),
        "PetObstacleAvoidanceControlCapability" => return Some(toggle(50, 128, &[0xe])),
        "ObstacleImagesCapability" => return Some(toggle(70, 8, &[0x35])),
        "CollisionAvoidantNavigationControlCapability" => return Some(toggle(68, 128, &[0x31])),
        _ => return None,
    };
    Some(Setting {
        key,
        query,
        index,
        mask: 0,
        values,
        write,
    })
}

fn quirk(index: usize) -> Setting {
    let (query, offset, mask, values, write): (_, _, _, &[(&str, u8)], _) = match index {
        0 => (
            0xaa,
            4,
            0,
            &[("off", 0), ("normal", 1), ("strong", 2)],
            Bytes(0xc9, &[1]),
        ),
        1 => (0xaa, 10, 0, BOOL, Bytes(0xc9, &[6])),
        2 => (
            0xaa,
            9,
            0,
            &[("off", 0), ("high", 1), ("normal", 2)],
            Bytes(0x9c, &[0x15]),
        ),
        3 => (
            0xaa,
            7,
            0,
            &[("normal", 0), ("quiet", 1)],
            Bytes(0xc9, &[4]),
        ),
        4 => (1, 73, 8, &[("on", 0), ("off", 1)], Bytes(0x63, &[])),
        5 => (0xab, 4, 1, BOOL, CarpetBit(1)),
        6 => (0xab, 4, 2, BOOL, CarpetBit(2)),
        7 => (0xab, 4, 8, BOOL, CarpetBit(8)),
        8 => (1, 53, 1, BOOL, Bytes(0x9c, &[8])),
        9 => (
            0x93,
            4,
            0,
            &[
                ("every_5_m2", 5),
                ("every_10_m2", 10),
                ("every_15_m2", 15),
                ("every_20_m2", 20),
                ("every_25_m2", 25),
            ],
            DockField(1),
        ),
        10 => (
            0x93,
            5,
            0,
            &[("low", 2), ("medium", 3), ("high", 4)],
            DockField(2),
        ),
        11 => (
            1,
            57,
            0,
            &[
                ("every_cleanup", 1),
                ("every_3_cleanups", 3),
                ("every_5_cleanups", 5),
                ("off", 0),
            ],
            Bytes(0x56, &[2]),
        ),
        12 => (1, 70, 64, BOOL, Bytes(0x9c, &[0x3a])),
        13 => (1, 63, 8, BOOL, Bytes(0x9c, &[0x1c])),
        _ => unreachable!("fixed quirk inventory"),
    };
    Setting {
        key: "value",
        query,
        index: offset,
        mask,
        values,
        write,
    }
}

impl Setting {
    fn read(&self, payload: &[u8]) -> Result<Value> {
        let mut raw = *payload.get(self.index).ok_or(Error::Protocol)?;
        if self.mask != 0 {
            raw = u8::from(raw & self.mask != 0);
        }
        match self.write {
            EmptyInterval if raw != 0 => {
                raw = if payload.get(70).ok_or(Error::Protocol)? & 2 != 0 {
                    2
                } else if raw > 1 {
                    3
                } else {
                    1
                }
            }
            CarpetMode if raw == 0 => raw = 3,
            DockField(1) if raw == 12 => raw = 15,
            _ => (),
        }
        let value = self
            .values
            .iter()
            .find(|v| v.1 == raw)
            .ok_or(Error::Protocol)?
            .0;
        Ok(if self.key == "enabled" {
            json!(raw != 0)
        } else {
            json!(value)
        })
    }

    async fn set(&self, app: &App, input: &str) -> Result<()> {
        let raw = self
            .values
            .iter()
            .find(|v| v.0 == input)
            .ok_or(Error::Invalid)?
            .1;
        let (op, bytes) = match self.write {
            Bytes(op, prefix) => {
                let mut bytes = prefix.to_vec();
                bytes.push(raw);
                (op, bytes)
            }
            CarpetMode | CarpetBit(_) => {
                let payload = app.query(0xab).await?;
                let mut bytes = payload.get(3..5).ok_or(Error::Protocol)?.to_vec();
                match self.write {
                    CarpetBit(bit) => {
                        if raw == 1 {
                            bytes[1] |= bit
                        } else {
                            bytes[1] &= !bit
                        }
                    }
                    _ => bytes[0] = raw,
                }
                (0x5e, bytes)
            }
            DockField(index) => {
                let payload = app.query(0x93).await?;
                let mut bytes = payload.get(3..8).ok_or(Error::Protocol)?.to_vec();
                bytes[index] = raw;
                (0x59, bytes)
            }
            EmptyInterval => {
                app.set(0x9c, &[0x33, u8::from(raw == 2)]).await?;
                (0x56, vec![1, if raw == 2 { 1 } else { raw }])
            }
        };
        app.set(op, &bytes).await
    }
}

pub fn presets(cap: &str) -> Result<Value> {
    let s = setting(cap)
        .filter(|s| s.key == "name")
        .ok_or(Error::Missing)?;
    Ok(json!(s.values.iter().map(|x| x.0).collect::<Vec<_>>()))
}

pub fn properties(cap: &str) -> Value {
    if let Some(s) = setting(cap) {
        let key = match s.key {
            "duration" => "supportedDurations",
            "temperature" => "supportedTemperatures",
            "interval" => "supportedIntervals",
            "route" => "supportedRoutes",
            "mode" => "supportedModes",
            _ => "",
        };
        if !key.is_empty() {
            let mut obj = json!({key:s.values.iter().map(|v|v.0).collect::<Vec<_>>()});
            if s.key == "route" {
                obj["mopOnly"] = json!([]);
                obj["oneTime"] = json!(["quick"]);
            }
            return obj;
        }
    }
    match cap {
        "MapSegmentMaterialControlCapability" => {
            json!({"supportedMaterials":["generic","wood","tile"]})
        }
        "MapSegmentationCapability" => {
            json!({"iterationCount":{"min":1,"max":3},"customOrderSupport":false})
        }
        "ZoneCleaningCapability" => {
            json!({"zoneCount":{"min":1,"max":5},"iterationCount":{"min":1,"max":3}})
        }
        "CurrentStatisticsCapability" => json!({"availableStatistics":["time","area"]}),
        "CombinedVirtualRestrictionsCapability" => {
            json!({"supportedRestrictedZoneTypes":["regular","mop"]})
        }
        "ObstacleImagesCapability" => {
            json!({"fileFormat":"jpg","dimensions":{"width":800,"height":600}})
        }
        _ => json!({}),
    }
}

pub async fn read(app: &App, cap: &str) -> Result<Option<Value>> {
    if cap == "QuirksCapability" {
        let mut items = quirks();
        let mut cache = std::collections::BTreeMap::new();
        for (i, item) in items.iter_mut().enumerate() {
            let s = quirk(i);
            if let std::collections::btree_map::Entry::Vacant(entry) = cache.entry(s.query) {
                entry.insert(app.query(s.query).await?);
            }
            item["value"] = s.read(&cache[&s.query])?;
        }
        return Ok(Some(json!(items)));
    }
    if let Some(s) = setting(cap) {
        if s.key == "name" {
            return Err(Error::Missing);
        }
        if s.key == "enabled" && s.query == 1 {
            // Share the actor's startup/reconnect query. Firmware commands
            // cannot run until this first poll establishes health.
            let mut state = app.link.state.clone();
            let frame = tokio::time::timeout(
                std::time::Duration::from_secs(2),
                state.wait_for(Option::is_some),
            )
            .await
            .map_err(|_| Error::Offline)?
            .map_err(|_| Error::Offline)?;
            return Ok(Some(
                json!({s.key:s.read(&frame.as_ref().ok_or(Error::Offline)?.raw)?}),
            ));
        }
        return Ok(Some(json!({s.key:s.read(&app.query(s.query).await?)?})));
    }
    Ok(None)
}

pub async fn write(app: &App, cap: &str, body: &Value, preset: bool) -> Result<bool> {
    if cap == "QuirksCapability" {
        let id = body["id"].as_str().ok_or(Error::Invalid)?;
        let index = quirks()
            .iter()
            .position(|q| q["id"] == id)
            .ok_or(Error::Invalid)?;
        quirk(index)
            .set(app, body["value"].as_str().ok_or(Error::Invalid)?)
            .await?;
        return Ok(true);
    }
    if let Some(s) = setting(cap) {
        if preset != (s.key == "name") {
            return Err(Error::Missing);
        }
        let input = if s.key == "enabled" {
            match body["action"].as_str() {
                Some("enable") => "on",
                Some("disable") => "off",
                _ => return Err(Error::InvalidToggleAction),
            }
        } else {
            body[s.key].as_str().ok_or(Error::Invalid)?
        };
        if cap == "ObstacleAvoidanceControlCapability"
            && input == "on"
            && app.query(1).await?.get(53).ok_or(Error::Protocol)? & 32 == 0
        {
            app.set(0x9c, &[0xf, 1]).await?;
        }
        s.set(app, input).await?;
        return Ok(true);
    }
    Ok(false)
}

fn quirks() -> Vec<Value> {
    serde_json::from_str(include_str!("quirks.json")).expect("static quirk inventory")
}

pub fn preset_value(cap: &str, raw: &[u8]) -> Option<Value> {
    setting(cap)?.read(raw).ok()
}

pub(crate) fn job_value(cap: &str, name: &str) -> Result<u8> {
    setting(cap)
        .and_then(|s| s.values.iter().find(|v| v.0 == name))
        .map(|v| v.1)
        .ok_or(Error::Invalid)
}
pub(crate) async fn job_set(app: &App, cap: &str, value: &str) -> Result<()> {
    setting(cap).ok_or(Error::Invalid)?.set(app, value).await
}
