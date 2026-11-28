//! Modified Rust adaptation of Valetudo protocol or compatibility behavior. See NOTICE.
//! LinuxTools / Tools system id and zoo-ids 2.0.7 default generator. See NOTICE.
use std::{fs, io, path::Path};

pub const UNAVAILABLE: &str = "MQTT identity unavailable. Set mqtt.identity.identifier or restore network interface addresses.";
const SCALE: f64 = 4294967296.0;

pub fn default_id() -> String {
    let net = std::env::var_os("J15_SYS_CLASS_NET").unwrap_or_else(|| "/sys/class/net".into());
    derive(Path::new(&net)).unwrap_or_default()
}

fn derive(net: &Path) -> io::Result<String> {
    let mut interfaces = fs::read_dir(net)?.collect::<io::Result<Vec<_>>>()?;
    interfaces.sort_by_key(|entry| entry.file_name());
    let mut macs = Vec::new();
    for interface in interfaces {
        if interface.file_name() == "bonding_masters" {
            continue;
        }
        let address = fs::read_to_string(interface.path().join("address"))?;
        let mac = address.trim();
        if mac.starts_with("00:00") {
            continue;
        }
        let octets: Vec<&str> = mac.split(':').collect();
        if octets.len() != 6
            || !octets
                .iter()
                .all(|v| v.len() == 2 && v.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(io::Error::new(io::ErrorKind::InvalidData, UNAVAILABLE));
        }
        let first = i32::from_str_radix(octets[0], 16).unwrap() - 2;
        let base = format!("{first:x}:{}", octets[1..].join(":"));
        if !macs.contains(&base) && !macs.iter().any(|v| v == mac) {
            macs.push(mac.to_owned());
        }
    }
    if macs.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, UNAVAILABLE));
    }
    let namespace = uuid::uuid!("be5f1ffc-c150-4785-9ebb-08fcfe90c933");
    let mut sha = ring::digest::Context::new(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY);
    sha.update(namespace.as_bytes());
    sha.update(macs.concat().as_bytes());
    let digest = sha.finish();
    let mut bytes: [u8; 16] = digest.as_ref()[..16].try_into().unwrap();
    bytes[6] = (bytes[6] & 15) | 0x50;
    bytes[8] = (bytes[8] & 63) | 0x80;
    Ok(zoo_id(&uuid::Uuid::from_bytes(bytes).to_string()))
}

fn zoo_id(seed: &str) -> String {
    // Mash and Alea use IEEE doubles with explicit unsigned 32-bit truncations.
    let mut n = f64::from(0xefc8249du32);
    let mut mash = |text: &str| {
        for b in text.bytes() {
            n += f64::from(b);
            let h = 0.02519603282416938 * n;
            n = h.trunc() % SCALE;
            let h = (h - n) * n;
            n = h.trunc() % SCALE;
            n += (h - n) * SCALE;
        }
        (n.trunc() % SCALE) / SCALE
    };
    let mut state = [mash(" "), mash(" "), mash(" ")];
    for value in &mut state {
        *value = (*value - mash(seed)).rem_euclid(1.0);
    }
    let mut carry = 1.0;
    let adjectives = include_str!("adjectives.txt");
    let mut result = String::new();
    for list in [adjectives, adjectives, include_str!("animals.txt")] {
        let t = 2091639.0 * state[0] + carry / SCALE;
        carry = t.trunc();
        state.rotate_left(1);
        state[2] = t - carry;
        let index = (state[2] * list.lines().count() as f64) as usize;
        for word in list.lines().nth(index).unwrap().split('-') {
            result.push(word.as_bytes()[0].to_ascii_uppercase() as char);
            result.push_str(&word[1..]);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_february_tools_and_zoo_ids() {
        let vectors: Vec<serde_json::Value> = serde_json::from_str(include_str!(
            "../../../fixtures/source-derived/identity-vectors.json"
        ))
        .unwrap();
        for vector in vectors {
            let net = tempfile::tempdir().unwrap();
            fs::create_dir(net.path().join("bonding_masters")).unwrap();
            assert!(derive(net.path()).is_err());
            for (name, mac) in vector["interfaces"].as_object().unwrap() {
                let dir = net.path().join(name);
                fs::create_dir(&dir).unwrap();
                fs::write(dir.join("address"), mac.as_str().unwrap()).unwrap();
            }
            assert_eq!(derive(net.path()).unwrap(), vector["identifier"]);
        }
    }
}
