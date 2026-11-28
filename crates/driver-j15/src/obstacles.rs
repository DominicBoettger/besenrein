//! Modified Rust adaptation of Valetudo protocol or compatibility behavior. See NOTICE.
//! The subset of assets/protobuf/midea.proto used for map obstacle metadata.
use crate::{MapSnapshot, invalid, map::inflate};
use prost::Message;
use serde_json::{Value, json};
use std::io;
use uuid::Uuid;

#[derive(Clone, PartialEq, Message)]
struct SemanticMap {
    #[prost(message, repeated, tag = "1")]
    objects: Vec<Object>,
}
#[derive(Clone, PartialEq, Message)]
struct Object {
    #[prost(int32, tag = "1")]
    kind: i32,
    #[prost(message, optional, tag = "3")]
    center: Option<Point>,
    #[prost(bytes = "vec", repeated, tag = "4")]
    hashes: Vec<Vec<u8>>,
    #[prost(int64, optional, tag = "7")]
    timestamp: Option<i64>,
    #[prost(message, optional, tag = "9")]
    image: Option<Image>,
}
#[derive(Clone, PartialEq, Message)]
struct Point {
    #[prost(int32, tag = "1")]
    x: i32,
    #[prost(int32, tag = "2")]
    y: i32,
}
#[derive(Clone, PartialEq, Message)]
struct Image {
    #[prost(int32, tag = "1")]
    confidence: i32,
    #[prost(string, optional, tag = "2")]
    path: Option<String>,
}

fn label(kind: i32) -> String {
    match kind {
        1 => "Shoes",
        2 => "Trash can",
        3 => "Pet bowl",
        4 => "Weighing scale",
        5 => "Textiles",
        6 => "Entrapping furniture",
        7 => "Electric wire",
        8 => "Charging base",
        9 => "Feces",
        11 => "Liquid Stain",
        12 => "Solid Stain",
        13 | 4004 => "Mixed Solid and Liquid Stain",
        16 | 17 => "Pet",
        18 => "Pedestal",
        19 => "Fall Hazard",
        20 => "Floor mirror",
        22 => "Stuck Hazard / Base",
        24 => "Power strip",
        25 | 30 | 31 | 33 => "Obstacle",
        32 => "Pet supplies",
        99 => "Unknown Obstacle",
        4001 => "Grain Stain",
        4002 => "Dust Stain",
        4003 => "Liquid Stain",
        65534 => "Socks",
        _ => return format!("Unknown ID {kind}"),
    }
    .into()
}

pub(crate) fn entities(map: &MapSnapshot, text: &str) -> io::Result<Vec<Value>> {
    let data = SemanticMap::decode(inflate(text, 32 * 1024)?.as_slice())
        .map_err(|_| invalid("Invalid semantic map"))?;
    if data.objects.len() > 256 {
        return Err(invalid("Too many semantic objects"));
    }
    let mut entities = Vec::new();
    for object in data.objects {
        let Some(p) = object.center else { continue };
        if matches!(object.kind, 10 | 21) {
            continue;
        }
        // Grid coordinates on the J15 are unsigned 16-bit. Reject out-of-domain values before arithmetic.
        if u16::try_from(p.x).is_err() || u16::try_from(p.y).is_err() {
            return Err(invalid("Invalid obstacle coordinates"));
        }
        let image = object.image.unwrap_or_default();
        let label = format!(
            "{} ({})",
            label(object.kind),
            if image.confidence != 0 {
                format!("{}%", image.confidence)
            } else {
                "N/A".into()
            }
        );
        let hash = object
            .hashes
            .get(1)
            .map(|v| String::from_utf8_lossy(v).into_owned())
            .unwrap_or_else(|| {
                format!(
                    "{}_{}_{}",
                    object
                        .timestamp
                        .map(|v| v.to_string())
                        .unwrap_or("undefined".into()),
                    p.x,
                    p.y
                )
            });
        let id = Uuid::new_v5(
            &Uuid::from_u128(0x533c87f6_c6a7_4428_9df9_347f33994348),
            hash.as_bytes(),
        );
        let mut meta = json!({"id":id.to_string(),"label":label});
        if let Some(path) = image.path {
            meta["image"] = json!(path);
        }
        entities.push(json!({"__class":"PointMapEntity","type":"obstacle","points":map.coordinates(p.x,p.y),"metaData":meta}));
    }
    Ok(entities)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write;
    fn packed(objects: Vec<Object>) -> String {
        let mut zip = ZlibEncoder::new(Vec::new(), Compression::fast());
        zip.write_all(&SemanticMap { objects }.encode_to_vec())
            .unwrap();
        STANDARD.encode(zip.finish().unwrap())
    }
    #[test]
    fn labels_coordinates_images_and_stable_ids_follow_semantic_map() {
        let scenario: crate::simulator::Scenario = serde_json::from_str(include_str!(
            "../../../fixtures/source-derived/cleaning.json"
        ))
        .unwrap();
        let mut map = crate::parse_map(scenario.map_record.as_deref().unwrap()).unwrap();
        let object = Object {
            kind: 1,
            center: Some(Point { x: 1, y: 2 }),
            image: Some(Image {
                confidence: 93,
                path: Some("/userdata/aiimgs/example.jpg".into()),
            }),
            hashes: vec![vec![0], b"fixture-object".to_vec()],
            ..Default::default()
        };
        let mut unknown = object.clone();
        unknown.kind = 35;
        unknown.image = None;
        unknown.hashes.clear();
        unknown.timestamp = Some(1);
        let mut skipped = object.clone();
        skipped.kind = 21;
        let text = packed(vec![object.clone(), unknown, skipped, Object::default()]);
        map.update_part("semantic_data", &text, false).unwrap();
        let items = map.json["entities"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["type"], "obstacle");
        assert_eq!(items[0]["metaData"]["label"], "Shoes (93%)");
        assert_eq!(items[0]["points"], json!([5, 5]));
        assert_eq!(items[1]["metaData"]["label"], "Unknown ID 35 (N/A)");
        let id = items[0]["metaData"]["id"].clone();
        map.update_part("semantic_data", &text, false).unwrap();
        assert_eq!(map.json["entities"][0]["metaData"]["id"], id);
        let mut invalid_object = object.clone();
        invalid_object.center = Some(Point { x: -1, y: 2 });
        assert!(entities(&map, &packed(vec![invalid_object])).is_err());
        assert!(entities(&map, &packed(vec![object; 257])).is_err());
        let kinds = [
            1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 12, 13, 16, 17, 18, 19, 20, 22, 24, 25, 30, 31, 32, 33,
            99, 4001, 4002, 4003, 4004, 65534,
        ];
        assert!(kinds.iter().all(|k| !label(*k).starts_with("Unknown ID")));
    }
}
