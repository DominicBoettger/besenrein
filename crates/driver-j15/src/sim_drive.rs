//! Deterministic synthetic coverage in firmware grid coordinates.
use crate::{invalid, map::inflate};
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, write::ZlibEncoder};
use serde::Deserialize;
use std::{
    collections::VecDeque,
    io::{self, Write},
};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriveConfig {
    pub seed: u32,
    pub seconds_per_poll: u16,
    #[serde(default)]
    pub restart_at_clean_end: bool,
}

#[derive(Debug)]
pub(crate) struct Drive {
    cells: Vec<u8>,
    width: usize,
    surveyed: Vec<bool>,
    seed: u32,
    seconds: u16,
    charge_seconds: u16,
    ignore_first_home: bool,
    target: VecDeque<usize>,
    steps: VecDeque<usize>,
    trail: VecDeque<usize>,
    position: usize,
    dock: usize,
    prewash: u16,
    pub finishing: u16,
    elapsed: u32,
}

impl Drive {
    pub fn new(config: &DriveConfig, record: &str) -> io::Result<Self> {
        let map = crate::parse_map(record)?;
        let width = usize::from(map.width);
        let size = width * usize::from(map.height);
        if size > 4096
            || (map.left, map.bottom) != (0, 0)
            || width < 3
            || map.height < 3
            || !(1..=60).contains(&config.seconds_per_poll)
        {
            return Err(invalid("Invalid driving grid or tick"));
        }
        let cells = inflate(record.split(' ').next_back().unwrap_or(""), size)?;
        let dock = width + 1;
        if !(1..=98).contains(&cells[dock]) {
            return Err(invalid("Dock is outside a room"));
        }
        // The initial survey has mapped the perimeter and the central hallway.
        let height = size / width;
        let surveyed = (0..size)
            .map(|i| {
                let (x, y) = (i % width, i / width);
                x < 4
                    || x + 4 >= width
                    || y < 2
                    || y + 4 >= height
                    || y.abs_diff(height / 2) < 4
                    || cells[i] == 99
            })
            .collect();
        Ok(Self {
            surveyed,
            cells,
            width,
            seed: config.seed,
            seconds: config.seconds_per_poll,
            charge_seconds: 0,
            ignore_first_home: false,
            target: Default::default(),
            steps: Default::default(),
            trail: VecDeque::from([dock]),
            position: dock,
            dock,
            prewash: 0,
            finishing: 0,
            elapsed: 0,
        })
    }
    pub fn start(&mut self, rooms: &[(u8, u8)], zones: &[[u8; 10]], wash: bool) {
        self.steps.clear();
        self.target.clear();
        self.trail.clear();
        self.trail.push_back(self.position);
        self.prewash = if wash { 166 } else { 0 };
        self.ignore_first_home = wash;
        self.charge_seconds = 0;
        self.finishing = 0;
        self.elapsed = 0;
        for pass in 0..3 {
            for y in 1..self.cells.len() / self.width - 1 {
                let lane = (y - 1).is_multiple_of(3);
                if zones.is_empty() && !lane {
                    continue;
                }
                for offset in 1..self.width - 1 {
                    let x = if (y as u32 + self.seed % 2).is_multiple_of(2) {
                        offset
                    } else {
                        self.width - 1 - offset
                    };
                    let i = y * self.width + x;
                    let room = self.cells[i];
                    if !(1..=98).contains(&room) {
                        continue;
                    }
                    let inside = zones.iter().any(|z| {
                        let c = |k: usize| usize::from(u16::from_le_bytes([z[k], z[k + 1]]));
                        pass < z[1]
                            && (lane || y == c(4).min(c(8)))
                            && (c(2).min(c(6))..=c(2).max(c(6))).contains(&x)
                            && (c(4).min(c(8))..=c(4).max(c(8))).contains(&y)
                    });
                    if inside
                        || rooms.iter().any(|&(id, n)| id == room && pass < n)
                        || (rooms.is_empty() && zones.is_empty() && pass == 0)
                    {
                        self.target.push_back(i);
                    }
                }
            }
        }
    }
    pub fn refresh_grid(&mut self, record: &str) -> io::Result<()> {
        self.cells = inflate(
            record.split(' ').next_back().unwrap_or(""),
            self.cells.len(),
        )?;
        Ok(())
    }
    pub fn grid(&self, record: &str) -> io::Result<String> {
        let (header, _) = record
            .rsplit_once(' ')
            .ok_or(invalid("Invalid driving grid header"))?;
        let pixels: Vec<u8> = self
            .cells
            .iter()
            .zip(&self.surveyed)
            .map(|(&cell, &seen)| if seen { cell } else { 0 })
            .collect();
        let mut out = ZlibEncoder::new(Vec::new(), Compression::fast());
        out.write_all(&pixels)?;
        Ok(format!("{header} {}", STANDARD.encode(out.finish()?)))
    }
    pub fn ignore_home(&mut self) -> bool {
        self.prewash > 0 && std::mem::take(&mut self.ignore_first_home)
    }
    pub fn stop(&mut self) {
        self.prewash = 0;
        self.finishing = 0;
        self.target.clear();
        self.steps.clear();
    }
    pub fn home(&mut self) {
        self.target.clear();
        self.steps.clear();
        self.target.push_back(self.dock);
        self.prewash = 0;
    }
    fn route(&mut self, goal: usize) {
        if self.position == goal {
            return;
        }
        let distance = (goal / self.width).abs_diff(self.position / self.width)
            + (goal % self.width).abs_diff(self.position % self.width);
        if distance == 1 {
            self.steps.push_back(goal);
            return;
        }
        let mut previous = vec![usize::MAX; self.cells.len()];
        let mut queue = VecDeque::from([self.position]);
        previous[self.position] = self.position;
        while let Some(i) = queue.pop_front() {
            if i == goal {
                let mut at = i;
                while at != self.position {
                    self.steps.push_front(at);
                    at = previous[at];
                }
                return;
            }
            for next in [
                i.checked_sub(self.width),
                i.checked_add(self.width),
                i.checked_sub(1).filter(|_| !i.is_multiple_of(self.width)),
                (i % self.width + 1 < self.width).then_some(i + 1),
            ]
            .into_iter()
            .flatten()
            {
                if self.cells.get(next).is_some_and(|v| (1..=98).contains(v))
                    && previous[next] == usize::MAX
                {
                    previous[next] = i;
                    queue.push_back(next);
                }
            }
        }
    }
    pub fn advance(&mut self, state: &mut u8, battery: &mut u8, dock: &mut u8) -> bool {
        if *state == 6 {
            return false;
        }
        if matches!(*state, 2 | 18) {
            self.charge_seconds += self.seconds;
            if self.charge_seconds >= 90 {
                self.charge_seconds -= 90;
                *battery = battery.saturating_add(1).min(100);
            }
        }
        if self.prewash > 0 {
            self.prewash = self.prewash.saturating_sub(self.seconds);
            *dock = 3;
            *state = 18;
            if self.prewash == 0 {
                *dock = 1;
                *state = 5;
            }
            return false;
        }
        if self.finishing > 0 {
            self.finishing = self.finishing.saturating_sub(self.seconds);
            *dock = match self.finishing {
                51.. => 3,
                41..=50 => 10,
                1..=40 => 4,
                _ => 1,
            };
            return false;
        }
        if !matches!(*state, 1 | 5) {
            return false;
        }
        for _ in 0..self.seconds {
            while self.steps.is_empty() {
                if let Some(goal) = self.target.pop_front() {
                    self.route(goal);
                } else if *state == 5 {
                    *state = 1;
                    self.home();
                } else {
                    *state = 18;
                    self.finishing = 80;
                    return true;
                }
            }
            self.position = self.steps.pop_front().unwrap();
            let (x, y) = (self.position % self.width, self.position / self.width);
            for row in y.saturating_sub(3)..=(y + 3).min(self.cells.len() / self.width - 1) {
                self.surveyed[row * self.width + x.saturating_sub(3)
                    ..=row * self.width + (x + 3).min(self.width - 1)]
                    .fill(true);
            }
            if self.trail.len() >= 2048 {
                self.trail.pop_front();
            }
            self.trail.push_back(self.position);
            self.elapsed += 1;
            if self.elapsed.is_multiple_of(45) {
                *battery = battery.saturating_sub(1).max(1);
            }
        }
        false
    }
    pub fn track(&self) -> io::Result<String> {
        let mut out = ZlibEncoder::new(Vec::new(), Compression::fast());
        for &i in &self.trail {
            for n in [(i % self.width) as u16, (i / self.width) as u16, 100] {
                out.write_all(&n.to_be_bytes())?;
            }
        }
        Ok(STANDARD.encode(out.finish()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulator::Scenario;

    #[test]
    fn selected_rooms_and_zones_control_coverage_and_complete_dock_cycles() {
        let scenario: Scenario =
            serde_json::from_str(include_str!("../../../fixtures/scenarios/driving.json")).unwrap();
        let record = scenario.map_record.unwrap();
        let mut cfg = scenario.drive.unwrap();
        cfg.seconds_per_poll = 1;
        let mut drive = Drive::new(&cfg, &record).unwrap();
        let initial = drive.grid(&record).unwrap();
        drive.start(&[(2, 2)], &[], true);
        assert!(drive.target.iter().all(|&i| drive.cells[i] == 2));
        let mut second = Drive::new(&cfg, &record).unwrap();
        second.start(&[(2, 1)], &[], true);
        assert_eq!(drive.target.len(), second.target.len() * 2);
        let (mut state, mut battery, mut station) = (18, 83, 1);
        for _ in 0..165 {
            drive.advance(&mut state, &mut battery, &mut station);
            assert_eq!((state, station), (18, 3));
        }
        drive.advance(&mut state, &mut battery, &mut station);
        assert_eq!(state, 5);
        let mut docks = Vec::new();
        for _ in 0..16000 {
            let previous = drive.position;
            drive.advance(&mut state, &mut battery, &mut station);
            let next = drive.position;
            assert!(
                (previous % drive.width).abs_diff(next % drive.width)
                    + (previous / drive.width).abs_diff(next / drive.width)
                    <= 1
            );
            assert!((1..=98).contains(&drive.cells[next]));
            if docks.last() != Some(&station) {
                docks.push(station);
            }
            if state == 18 && drive.finishing == 0 {
                break;
            }
        }
        assert_eq!(docks, [1, 3, 10, 4, 1]);
        assert_eq!(drive.position, drive.dock);
        assert_ne!(drive.grid(&record).unwrap(), initial);
        assert!(battery < 83);
        drive.start(&[], &[[0, 1, 3, 0, 3, 0, 15, 0, 15, 0]], false);
        assert!(!drive.target.is_empty());
        assert!(drive.target.iter().all(
            |&i| (3..=15).contains(&(i % drive.width)) && (3..=15).contains(&(i / drive.width))
        ));
        assert!(drive.trail.len() <= 2048);
        let mut map = crate::parse_map(&record).unwrap();
        map.track(&drive.track().unwrap(), false).unwrap();
        assert!(
            map.json["entities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["type"] == "robot_position")
        );
    }
}
