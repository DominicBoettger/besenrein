//! Segment edits in the simulator's bottom-left-origin firmware grid.
use crate::{invalid, map::inflate, parse_map};
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, write::ZlibEncoder};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read, Write},
    path::Path,
};

#[derive(Default, Debug)]
pub(crate) struct Rooms {
    materials: BTreeMap<u8, u8>,
}

impl Rooms {
    pub(crate) fn edit(
        &mut self,
        record: Option<&mut String>,
        op: u8,
        args: &[u8],
    ) -> io::Result<()> {
        let record = record.ok_or(invalid("No simulated map"))?;
        let map = parse_map(record)?;
        let (header, payload) = record
            .rsplit_once(' ')
            .ok_or(invalid("Invalid simulated map"))?;
        let mut cells = inflate(payload, usize::from(map.height) * usize::from(map.width))?;
        let ids: BTreeSet<u8> = cells
            .iter()
            .copied()
            .filter(|id| (1..=98).contains(id))
            .collect();
        match (op, args) {
            (0x26, [2, a, b]) if a != b && ids.contains(a) && ids.contains(b) => {
                for cell in &mut cells {
                    if cell == b {
                        *cell = *a;
                    }
                }
                self.materials.remove(b);
            }
            (0x27, [ax, bx, ay, by, cx, dx, cy, dy, id]) if ids.contains(id) => {
                let le = |lo, hi| i64::from(u16::from_le_bytes([lo, hi]));
                let (x1, y1, x2, y2) = (le(*ax, *bx), le(*ay, *by), le(*cx, *dx), le(*cy, *dy));
                let new = (1..=98)
                    .find(|v| !ids.contains(v))
                    .ok_or(invalid("No unused segment ID"))?;
                let mut divided = false;
                let mut kept = false;
                for (index, cell) in cells.iter_mut().enumerate().filter(|(_, c)| **c == *id) {
                    let x = (index % usize::from(map.width)) as i64 + i64::from(map.left);
                    let y = (index / usize::from(map.width)) as i64 + i64::from(map.bottom);
                    if (x2 - x1) * (y - y1) - (y2 - y1) * (x - x1) > 0 {
                        *cell = new;
                        divided = true;
                    } else {
                        kept = true;
                    }
                }
                if !divided || !kept {
                    return Err(invalid("Split line must divide the segment"));
                }
                if let Some(material) = self.materials.get(id).copied() {
                    self.materials.insert(new, material);
                }
            }
            (0x31, [count, data @ ..])
                if usize::from(*count) == ids.len() && data.len() == ids.len() * 2 =>
            {
                let mut next = BTreeMap::new();
                for &[id, material] in data.as_chunks::<2>().0 {
                    if !ids.contains(&id)
                        || !matches!(material, 0 | 2 | 3)
                        || next.insert(id, material).is_some()
                    {
                        return Err(invalid("Invalid room material list"));
                    }
                }
                self.materials = next;
                return Ok(());
            }
            _ => return Err(invalid("Invalid simulated map edit")),
        }
        let mut encoded = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoded.write_all(&cells)?;
        *record = format!("{header} {}", STANDARD.encode(encoded.finish()?));
        Ok(())
    }

    pub(crate) fn persist_materials(&self, path: &Path) -> io::Result<()> {
        if self.materials.is_empty() {
            return Ok(());
        }
        let mut document: Value = match fs::File::open(path) {
            Ok(f) => serde_json::from_reader(f.take(128 * 1024 + 1))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => json!({"rooms":[]}),
            Err(e) => return Err(e),
        };
        let rooms = document["rooms"]
            .as_array_mut()
            .ok_or(invalid("Invalid simulated room configuration"))?;
        for (id, material) in &self.materials {
            if let Some(room) = rooms
                .iter_mut()
                .find(|room| room["id"].as_u64() == Some(u64::from(*id)))
            {
                room["groundMaterialType"] = json!(material);
            } else {
                rooms.push(json!({"id":id,"groundMaterialType":material}));
            }
        }
        let parent = path
            .parent()
            .ok_or(invalid("Missing simulated metadata directory"))?;
        fs::create_dir_all(parent)?;
        let temp = parent.join(format!(".rooms-{}", uuid::Uuid::new_v4()));
        let result =
            fs::write(&temp, serde_json::to_vec(&document)?).and_then(|()| fs::rename(&temp, path));
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulator::Scenario;

    #[test]
    fn splitting_respects_capacity_and_preserves_material_across_join_and_split() {
        let mut rooms = Rooms::default();
        let mut full = ZlibEncoder::new(Vec::new(), Compression::fast());
        full.write_all(&[170]).unwrap();
        full.write_all(&(1..=98).collect::<Vec<u8>>()).unwrap();
        let mut record = format!(
            "info_map 1 0 0 98 0 {}",
            STANDARD.encode(full.finish().unwrap())
        );
        assert!(
            rooms
                .edit(Some(&mut record), 0x27, &[1, 0, 0, 0, 1, 0, 1, 0, 1])
                .is_err()
        );
        let mut grid = serde_json::from_str::<Scenario>(include_str!(
            "../../../fixtures/source-derived/cleaning.json"
        ))
        .unwrap()
        .map_record
        .unwrap();
        rooms.edit(Some(&mut grid), 0x31, &[2, 1, 2, 2, 3]).unwrap();
        rooms.edit(Some(&mut grid), 0x26, &[2, 1, 2]).unwrap();
        assert_eq!(rooms.materials, BTreeMap::from([(1, 2)]));
        rooms
            .edit(Some(&mut grid), 0x27, &[2, 0, 0, 0, 2, 0, 3, 0, 1])
            .unwrap();
        assert_eq!(rooms.materials, BTreeMap::from([(1, 2), (2, 2)]));
        let temp = tempfile::tempdir().unwrap();
        let settings = temp.path().join("rooms.json");
        fs::write(&settings, b"{}").unwrap();
        assert!(rooms.persist_materials(&settings).is_err());
        rooms
            .persist_materials(&temp.path().join("nested/settings.json"))
            .unwrap();
        assert!(
            rooms
                .persist_materials(&settings.join("bad-parent"))
                .is_err()
        );
    }

    #[test]
    fn edits_reject_invalid_rooms_and_keep_prior_state_intact() {
        let mut grid = serde_json::from_str::<Scenario>(include_str!(
            "../../../fixtures/source-derived/cleaning.json"
        ))
        .unwrap()
        .map_record
        .unwrap();
        let mut rooms = Rooms::default();
        assert!(rooms.edit(None, 0x26, &[2, 1, 2]).is_err());
        for (op, args) in [
            (0x31, &[2, 1, 2, 1, 3][..]),
            (0x31, &[2, 0, 2, 1, 3]),
            (0x31, &[2, 2, 9, 1, 3]),
            (0x26, &[2, 1, 1]),
            (0x26, &[2, 1, 9]),
            (0x27, &[0, 0, 0, 0, 0, 0, 0, 0, 1]),
        ] {
            let before = grid.clone();
            assert!(rooms.edit(Some(&mut grid), op, args).is_err());
            assert_eq!(grid, before);
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("room-settings.json");
        rooms.persist_materials(&path).unwrap();
        assert!(!path.exists());
        rooms.edit(Some(&mut grid), 0x31, &[2, 1, 3, 2, 2]).unwrap();
        fs::write(&path, br#"{"rooms":[{"id":1,"name":"Study"}]}"#).unwrap();
        rooms.persist_materials(&path).unwrap();
        let check: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            check["rooms"][0],
            json!({"id":1,"name":"Study","groundMaterialType":3})
        );
        assert_eq!(check["rooms"][1], json!({"id":2,"groundMaterialType":2}));
        fs::write(&path, b"bad").unwrap();
        assert!(rooms.persist_materials(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"bad");
    }
}
