//! Persist the day volume before issuing any night-time firmware command.
use crate::robot::{App, Error, Result};
use crate::{Command, Snapshot, encode};
use axum::{Json, extract::State};
use jiff::Zoned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot, watch};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Schedule {
    pub enabled: bool,
    pub quiet_volume: u8,
    quiet_start: String,
    quiet_end: String,
}
impl Default for Schedule {
    fn default() -> Self {
        Self {
            enabled: true,
            quiet_volume: 0,
            quiet_start: "20:00".into(),
            quiet_end: "08:00".into(),
        }
    }
}
fn minute(s: &str) -> Option<u16> {
    let b = s.as_bytes();
    if b.len() != 5 || b[2] != b':' || !b[..2].iter().chain(&b[3..]).all(u8::is_ascii_digit) {
        return None;
    }
    let h: u16 = s[..2].parse().ok()?;
    let m: u16 = s[3..].parse().ok()?;
    (h < 24 && m < 60).then_some(h * 60 + m)
}
impl Schedule {
    fn valid(&self) -> bool {
        self.quiet_volume <= 100
            && minute(&self.quiet_start).is_some()
            && minute(&self.quiet_end).is_some()
            && self.quiet_start != self.quiet_end
    }
    fn window(&self, now: &Zoned) -> Option<i32> {
        if !self.enabled {
            return None;
        }
        let (start, end) = (minute(&self.quiet_start)?, minute(&self.quiet_end)?);
        let t = now.hour() as u16 * 60 + now.minute() as u16;
        let date = if start > end && t < end {
            now.date().yesterday().ok()?
        } else if t >= start && (start > end || t < end) {
            now.date()
        } else {
            return None;
        };
        Some(i32::from(date.year()) * 10000 + i32::from(date.month()) * 100 + i32::from(date.day()))
    }
}
#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
struct Journal {
    schedule: Schedule,
    restore: Option<u8>,
    window: Option<i32>,
    manual: Option<u8>,
    manual_at: Option<i64>,
}
struct Engine {
    path: PathBuf,
    saved: Journal,
    last_write: Option<Instant>,
}
impl Engine {
    fn save(&mut self, next: Journal) -> io::Result<()> {
        if self.saved == next {
            return Ok(());
        }
        let path = self.path.with_extension("new");
        let mut f = File::create(&path)?;
        serde_json::to_writer(&mut f, &next)?;
        f.flush()?;
        f.sync_all()?;
        fs::rename(path, &self.path)?;
        File::open(self.path.parent().unwrap())?.sync_all()?;
        self.saved = next;
        Ok(())
    }
}
#[derive(Clone)]
pub struct Quiet {
    engine: Arc<Mutex<Engine>>,
    state: watch::Receiver<Option<Snapshot>>,
    commands: mpsc::Sender<Command>,
}
impl Quiet {
    pub fn open(
        dir: &Path,
        state: watch::Receiver<Option<Snapshot>>,
        commands: mpsc::Sender<Command>,
    ) -> io::Result<Self> {
        let path = dir.join("quiet-volume.json");
        let saved: Journal = match File::open(&path) {
            Ok(f) if f.metadata()?.len() <= 2048 => serde_json::from_reader(f.take(2049))?,
            Ok(_) => return Err(io::Error::other("Quiet settings exceed limit")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Journal::default(),
            Err(e) => return Err(e),
        };
        if !saved.schedule.valid()
            || saved.restore.is_some_and(|v| v > 100)
            || saved.manual.is_some_and(|v| v > 100)
        {
            return Err(io::Error::other("Invalid quiet settings"));
        }
        Ok(Self {
            engine: Arc::new(Mutex::new(Engine {
                path,
                saved,
                last_write: None,
            })),
            state,
            commands,
        })
    }
    fn volume(&self) -> Option<u8> {
        self.state
            .borrow()
            .as_ref()?
            .raw
            .get(11)
            .copied()
            .filter(|v| *v <= 100)
    }
    pub(super) fn send(&self, value: u8) -> Result<()> {
        let packet = encode(2, &[0xaa, 1, 0x93, value]).map_err(|_| Error::Invalid)?;
        let (reply, _) = oneshot::channel();
        self.commands
            .try_send(Command { packet, reply })
            .map_err(|_| Error::Busy)
    }
    fn manual(&self, value: u8, now: &Zoned) -> Result<()> {
        let mut e = self.engine.lock().map_err(|_| Error::Storage)?;
        if let Some(window) = e.saved.schedule.window(now) {
            let mut j = e.saved.clone();
            if j.restore.is_none() {
                j.restore = Some(self.volume().ok_or(Error::Offline)?.max(60))
            }
            j.window = Some(window);
            j.manual = Some(value);
            j.manual_at = Some(now.timestamp().as_second());
            let previous = e.saved.clone();
            e.save(j).map_err(|_| Error::Storage)?;
            if let Err(err) = self.send(value) {
                e.save(previous).map_err(|_| Error::Storage)?;
                return Err(err);
            }

            return Ok(());
        }
        self.send(value)?;
        if e.saved.restore.is_some() {
            let mut next = e.saved.clone();
            next.restore = None;
            next.window = None;
            next.manual = None;
            next.manual_at = None;
            e.save(next).map_err(|_| Error::Storage)?;
        }
        Ok(())
    }
    pub(super) fn manual_now(&self, value: u8) -> Result<()> {
        self.manual(value, &Zoned::now())
    }
    pub fn schedule(&self) -> Schedule {
        self.engine.lock().unwrap().saved.schedule.clone()
    }
    /// Exclusive Unix-second deadline, or zero while quiet-time safety is unknown.
    pub fn permit_until(&self, now: &Zoned, dnd_known: bool) -> i64 {
        if self.reconcile(now, dnd_known).unwrap_or(false) {
            now.timestamp().as_second() + 60 - i64::from(now.second())
        } else {
            0
        }
    }
    #[cfg(test)]
    fn tick(&self, now: &Zoned) -> bool {
        self.permit_until(now, true) != 0
    }
    fn reconcile(&self, now: &Zoned, dnd_known: bool) -> Result<bool> {
        let mut e = self.engine.lock().map_err(|_| Error::Storage)?;
        let window = e.saved.schedule.window(now);
        let volume = self.volume();
        if window.is_none() && e.saved.restore.is_none() {
            return Ok(true);
        }
        let Some(current) = volume else {
            return Ok(window.is_none());
        };
        if window.is_some()
            && window == e.saved.window
            && e.saved.restore.is_some()
            && current == e.saved.schedule.quiet_volume
            && e.saved.manual.is_none()
        {
            return Ok(dnd_known);
        }
        let mut j = e.saved.clone();
        if window != j.window {
            j.manual = None;
            j.window = window;
            j.manual_at = None;
        }
        let target = if window.is_some() {
            j.restore.get_or_insert(current.max(60));
            if let Some(manual) = j.manual {
                if manual == current
                    || j.manual_at.is_some_and(|t| {
                        (0..120).contains(&(now.timestamp().as_second().saturating_sub(t)))
                    })
                {
                    let safe = current == j.schedule.quiet_volume && manual == current;
                    e.save(j).map_err(|_| Error::Storage)?;
                    return Ok(safe && dnd_known);
                }
                j.manual = None;
                j.manual_at = None;
            }
            j.schedule.quiet_volume
        } else {
            j.restore.unwrap_or(current)
        };
        if window.is_none() && current == target {
            j.restore = None
        }
        e.save(j).map_err(|_| Error::Storage)?;
        if current != target
            && e.last_write
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(30))
        {
            e.last_write = Some(Instant::now());
            self.send(target)?;
        }
        Ok(window.is_none() || (current == target && dnd_known))
    }
}
pub(super) async fn get(State(app): State<App>) -> Json<Schedule> {
    Json(app.quiet.schedule())
}
pub(super) async fn put(
    State(app): State<App>,
    Json(patch): Json<Value>,
) -> Result<Json<Schedule>> {
    let mut e = app.quiet.engine.lock().map_err(|_| Error::Storage)?;
    let mut j = e.saved.clone();
    let mut value = serde_json::to_value(&j.schedule).map_err(|_| Error::Storage)?;
    for (k, v) in patch.as_object().ok_or(Error::Invalid)? {
        if value.get(k).is_none() {
            return Err(Error::Invalid);
        }
        value[k] = v.clone();
    }
    j.schedule = serde_json::from_value(value).map_err(|_| Error::Invalid)?;
    if !j.schedule.valid() {
        return Err(Error::Invalid);
    }
    if j.schedule != e.saved.schedule {
        j.manual = None;
    }
    e.save(j).map_err(|_| Error::Storage)?;
    Ok(Json(e.saved.schedule.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulator::{Machine, Scenario};
    fn at(s: &str) -> Zoned {
        s.parse().unwrap()
    }
    #[test]
    fn civil_windows_cross_midnight_and_dst() {
        let mut schedule = Schedule::default();
        let window = |s| schedule.window(&at(s));
        assert_eq!(
            window("2026-10-24T20:00+02:00[Europe/Berlin]"),
            window("2026-10-25T02:30+01:00[Europe/Berlin]")
        );
        assert_eq!(
            window("2026-10-25T02:30+02:00[Europe/Berlin]"),
            window("2026-10-25T02:30+01:00[Europe/Berlin]")
        );
        assert!(window("2026-03-29T03:00+02:00[Europe/Berlin]").is_some());
        assert!(window("2026-03-29T08:00+02:00[Europe/Berlin]").is_none());
        schedule.quiet_start = "12:00".into();
        schedule.quiet_end = "14:00".into();
        assert!(schedule.window(&at("2026-11-23T13:59Z[UTC]")).is_some());
        assert!(schedule.window(&at("2026-11-23T14:00Z[UTC]")).is_none());
        for bad in ["25:00", "9:00", "12:60", "12:0x", "14:00"] {
            schedule.quiet_start = bad.into();
            assert!(!schedule.valid())
        }
    }
    #[test]
    fn rejects_invalid_or_oversized_persisted_volume_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("quiet-volume.json");
        let (_, state) = watch::channel(None);
        let (tx, _) = mpsc::channel(1);
        let open = || Quiet::open(dir.path(), state.clone(), tx.clone());
        for invalid in [
            Journal {
                restore: Some(101),
                ..Default::default()
            },
            Journal {
                manual: Some(101),
                ..Default::default()
            },
            Journal {
                schedule: Schedule {
                    quiet_volume: 101,
                    ..Default::default()
                },
                ..Default::default()
            },
        ] {
            fs::write(&path, serde_json::to_vec(&invalid).unwrap()).unwrap();
            assert!(open().is_err());
        }
        fs::write(&path, [0; 2049]).unwrap();
        assert!(open().is_err());
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("quiet-volume.json", &path).unwrap();
        assert!(open().is_err());
    }

    #[test]
    fn manual_volume_respects_readback_grace_and_rolls_back_a_busy_queue() {
        let dir = tempfile::tempdir().unwrap();
        let mut raw = vec![0; 74];
        raw[11] = 80;
        let (state, rx) = watch::channel(Some(Snapshot {
            raw: raw.into(),
            status: "docked".into(),
            battery: 100,
        }));
        let (tx, mut commands) = mpsc::channel(1);
        let quiet = Quiet::open(dir.path(), rx, tx).unwrap();
        let day = at("2026-11-23T12:00Z[UTC]");
        let night = at("2026-11-23T20:00Z[UTC]");
        assert!(quiet.tick(&day));
        quiet.manual(80, &day).unwrap();
        assert!(matches!(quiet.manual(0, &night), Err(Error::Busy)));
        assert!(quiet.engine.lock().unwrap().saved.restore.is_none());
        commands.try_recv().unwrap();
        quiet.manual(0, &night).unwrap();
        commands.try_recv().unwrap();
        assert!(!quiet.tick(&at("2026-11-23T20:01Z[UTC]")));
        assert!(commands.try_recv().is_err());
        state.send_modify(|s| Arc::make_mut(&mut s.as_mut().unwrap().raw)[11] = 0);
        assert!(quiet.tick(&night));
        assert_eq!(quiet.permit_until(&night, false), 0);
        quiet.manual(75, &day).unwrap();
        assert!(quiet.engine.lock().unwrap().saved.restore.is_none());
        let disabled = Schedule {
            enabled: false,
            ..Default::default()
        };
        assert!(disabled.window(&night).is_none());
    }

    #[test]
    fn firmware_readback_reconnect_override_and_restore_survive_restart() {
        let dir = tempfile::tempdir().unwrap();
        let scenario: Scenario =
            serde_json::from_str(include_str!("../../../../fixtures/scenarios/docked.json"))
                .unwrap();
        let mut robot = Machine::new(scenario).unwrap();
        let (state, rx) = watch::channel(None);
        let (tx, mut commands) = mpsc::channel(4);
        let open = || Quiet::open(dir.path(), rx.clone(), tx.clone()).unwrap();
        let poll = |r: &mut Machine| {
            let wire = r
                .respond(&encode(3, &[0xaa, 1, 1]).unwrap())
                .unwrap()
                .unwrap();
            state.send_replace(Some(Snapshot::parse(&wire).unwrap()));
        };
        let set = |r: &mut Machine, v| {
            r.respond(&encode(2, &[0xaa, 1, 0x93, v]).unwrap()).unwrap();
        };
        let start = at("2026-11-23T20:00Z[UTC]");

        for (day, expected) in [(83, 83), (15, 60)] {
            let q = open();
            set(&mut robot, day);
            poll(&mut robot);
            assert!(!q.tick(&start));
            robot.respond(&commands.try_recv().unwrap().packet).unwrap();
            assert!(!q.tick(&start));
            assert!(commands.try_recv().is_err());
            poll(&mut robot);
            assert!(q.tick(&start));
            assert_eq!(q.permit_until(&start, false), 0);
            q.manual(28, &start).unwrap();
            robot.respond(&commands.try_recv().unwrap().packet).unwrap();
            poll(&mut robot);
            drop(q);
            let q = open();
            assert!(!q.tick(&start));
            assert!(commands.try_recv().is_err());
            state.send_replace(None);
            assert!(!q.tick(&start));
            let later = at("2026-11-23T20:03Z[UTC]");
            set(&mut robot, 85);
            poll(&mut robot);
            assert!(!q.tick(&later));
            robot.respond(&commands.try_recv().unwrap().packet).unwrap();
            poll(&mut robot);
            assert!(q.tick(&start));
            drop(q);
            let q = open();
            let end = if day == 83 {
                at("2026-11-24T09:01Z[UTC]")
            } else {
                at("2026-11-23T19:55Z[UTC]")
            };
            assert!(q.tick(&end));
            robot.respond(&commands.try_recv().unwrap().packet).unwrap();
            poll(&mut robot);
            assert_eq!(q.volume(), Some(expected));
            assert!(q.tick(&end));
            assert!(q.engine.lock().unwrap().saved.restore.is_none());
        }
    }
}
