//! Modified Rust adaptation of Valetudo protocol or compatibility behavior. See NOTICE.
//! Firmware-side model of BEightParser.js:317–483, 663–748 and J15 setters.
use crate::encode;
use std::io;

#[derive(Debug)]
pub(crate) struct Settings {
    pub status: [u8; 75],
    dnd: [u8; 5],
    carpet: [u8; 2],
    dock: [u8; 5],
    drying: u8,
    empty_until: Option<tokio::time::Instant>,
    cleaning: [u8; 9],
    maps: u16,
    pub active_segments: Vec<u8>,
    pub active_zones: Vec<[u8; 10]>,
}

impl Default for Settings {
    fn default() -> Self {
        let mut status = [0; 75];
        for (index, value) in [
            (8, 3),
            (10, 115),
            (11, 100),
            (18, 1),
            (28, 1),
            (36, 8),
            (55, 2),
            (56, 16),
            (57, 1),
            (59, 2),
            (65, 32),
            (68, 136),
            (70, 72),
        ] {
            status[index] = value;
        }
        Self {
            status,
            dnd: [1, 22, 0, 8, 0],
            carpet: [2, 4],
            dock: [0, 15, 3, 15, 3],
            drying: 5,
            empty_until: None,
            cleaning: [1, 2, 0, 0, 0, 0, 2, 0, 0],
            maps: 1,
            active_segments: Vec::new(),
            active_zones: Vec::new(),
        }
    }
}

fn set_bit(byte: &mut u8, mask: u8, on: u8) {
    if on == 0 {
        *byte &= !mask;
    } else {
        *byte |= mask;
    }
}

impl Settings {
    pub(crate) fn set_dock_status(&mut self, code: u8) {
        self.status[36] = code;
        self.empty_until = None;
    }

    pub(crate) fn report(&mut self) -> [u8; 75] {
        if self
            .empty_until
            .is_some_and(|end| tokio::time::Instant::now() >= end)
        {
            self.set_dock_status(1);
        }
        self.status
    }

    pub(crate) fn select_zones(&mut self, args: &[u8]) -> io::Result<()> {
        let Some((&count, data)) = args.split_first() else {
            return Err(crate::invalid("Missing zone count"));
        };
        if !(1..=5).contains(&count) || data.len() != usize::from(count) * 10 {
            return Err(crate::invalid("Invalid zone selection length"));
        }
        let mut zones = Vec::with_capacity(usize::from(count));
        for (index, slot) in data.as_chunks::<10>().0.iter().enumerate() {
            if usize::from(slot[0]) != index + 1
                || !(1..=3).contains(&slot[9])
                || slot[1..3] == slot[5..7]
                || slot[3..5] == slot[7..9]
            {
                return Err(crate::invalid("Invalid zone selection"));
            }
            let mut active = [0; 10];
            active[0] = index as u8;
            active[1] = slot[9];
            active[2..].copy_from_slice(&slot[1..9]);
            zones.push(active);
        }
        self.active_zones = zones;
        self.active_segments.clear();
        Ok(())
    }

    fn toggle(&mut self, selector: u8, value: u8) -> bool {
        let (offset, mask) = match selector {
            1 => (45, 1),
            8 => (53, 1),
            0x0b => (53, 8),
            0x0e => (50, 128),
            0x14 => (56, 16),
            0x1c => (63, 8),
            0x26 => (65, 32),
            0x2c => (68, 8),
            0x2e => (68, 16),
            0x2f => (68, 32),
            0x31 => (68, 128),
            0x33 => (70, 2),
            0x35 => (70, 8),
            0x3a => (70, 64),
            0x15 => {
                self.cleaning[6] = value;
                return true;
            }
            0x0f => return true,
            _ => return false,
        };
        set_bit(&mut self.status[offset], mask, value);
        true
    }

    pub(crate) fn write(&mut self, id: u8, args: &[u8]) -> bool {
        match (id, args) {
            (0x50, [v]) => self.status[8] = *v,
            (0x51, [v]) => self.status[10] = *v,
            (0x58, [v]) => self.status[34] = *v,
            (0x93, [v]) => self.status[11] = *v,
            (0xc5, [v]) => self.status[55] = *v,
            (0xc7, [v]) => self.status[59] = *v,
            (0x63, [v]) => set_bit(&mut self.status[73], 8, *v),
            (0x9c, [sel, v]) => return self.toggle(*sel, *v),
            (0x56, [1, v]) => self.status[28] = *v,
            (0x56, [2, v]) => self.status[57] = *v,
            (0x9b, [v]) => self.drying = *v,
            (0x59, bytes) if bytes.len() == 5 => self.dock.copy_from_slice(bytes),
            (0x5e, bytes) if bytes.len() == 2 => self.carpet.copy_from_slice(bytes),
            (0x92, bytes) if bytes.len() == 5 => self.dnd.copy_from_slice(bytes),
            (0xc9, [selector, value]) => {
                let index = match selector {
                    0 => 0,
                    1 => 1,
                    4 => 4,
                    6 => 7,
                    _ => return false,
                };
                self.cleaning[index] = *value;
            }
            // Acknowledge complete restriction lists. The simulator does not upload them back.
            (0x20, [count, slots @ ..])
                if *count <= 10 && slots.len() == usize::from(*count) * 9 => {}
            (0x21, [count, slots @ ..])
                if *count <= 20 && slots.len() == usize::from(*count) * 10 => {}
            (0x24, [2, id]) if (1..=16).contains(id) => self.maps &= !(1 << (id - 1)),
            (0x2d, [0]) => self.maps = 0,
            (0x5a, [2, 1]) => {
                self.set_dock_status(10);
                // C11's single emptying cycle lasted about 21 s. Scenario steps can override this.
                self.empty_until =
                    Some(tokio::time::Instant::now() + std::time::Duration::from_secs(21));
            }
            (0x5a, [1, 1]) => self.set_dock_status(3),
            (0x5c, [1]) => self.set_dock_status(4),
            (0x5a, [0, 0]) | (0x5c, [0]) => self.set_dock_status(1),
            _ => return false,
        }
        true
    }

    pub(crate) fn read(&self, id: u8) -> io::Result<Option<Vec<u8>>> {
        let mut payload = vec![0xaa, 1, id];
        match id {
            0x90 => payload.extend_from_slice(&self.dnd),
            0xab => payload.extend_from_slice(&self.carpet),
            0xaa => payload.extend_from_slice(&self.cleaning),
            0x93 => {
                payload[1] = 2;
                payload.extend_from_slice(&self.dock);
            }
            0x94 => payload.extend_from_slice(&[self.drying, 0, 0]),
            0x20 => {
                payload.extend_from_slice(&[
                    0,
                    if self.maps != 0 { 1 } else { 0 },
                    self.maps.count_ones() as u8,
                    0,
                ]);
                payload.extend_from_slice(&self.maps.to_le_bytes());
            }
            0x24 => payload.extend_from_slice(&[1, 1, 0, 1, 0, 0, 0]),
            0x22 => payload.push(0),
            0x27 => {
                payload.push(self.active_zones.len() as u8);
                for zone in &self.active_zones {
                    payload.extend_from_slice(zone);
                }
            }
            0x30 => {
                payload.push(self.active_segments.len() as u8);
                payload.extend_from_slice(&self.active_segments);
            }
            0x57 => (),
            _ => return Ok(None),
        }
        Ok(Some(encode(3, &payload)?))
    }
}
