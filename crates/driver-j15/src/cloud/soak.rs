//! Long-running firmware-side state and map replay on Tokio's deterministic clock.
use super::*;
use crate::simulator::{Machine, Scenario};
use tokio::time::advance;

const SOURCE: &str = include_str!("../../../../fixtures/source-derived/cleaning.json");
const HOUR: u64 = 3600;

fn rss_bytes() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|line| {
            line.strip_prefix("VmRSS:")?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()
        })
        .expect("Missing resident memory measurement")
        * 1024
}

#[tokio::test(start_paused = true)]
#[ignore = "Run separately in a static musl release process to measure resident memory"]
async fn multi_day_replay() {
    replay(21, (420, 28, 28, 27), (1_814_750, 164_948)).await;
}

#[tokio::test(start_paused = true)]
#[ignore = "Instrumented one-day scenario runs separately from the native release RSS gate"]
async fn daily_replay() {
    replay(1, (20, 1, 1, 1), (86_419, 7_855)).await;
}

async fn replay(days: u64, counts: (u64, u64, u64, u64), expected_work: (u64, u64)) {
    let scenario: Scenario = serde_json::from_str(SOURCE).unwrap();
    let mut machine = Machine::new(scenario.clone()).unwrap();
    let (events, rx) = mpsc::channel(16);
    let (commands, cmd) = mpsc::channel(8);
    let (state, mut observed) = watch::channel(None);
    let (maps, map_rx) = watch::channel(None);
    let (output, mut packets) = mpsc::channel(2);
    let task = tokio::spawn(actor(rx, cmd, state, maps.clone()));
    let started = Instant::now();
    let mut device_id = 1;
    let connect = |id| Event::Device(id, "device/soak/down".into(), output.clone());
    events.send(connect(device_id)).await.unwrap();
    let mut next_hour = 1;
    let drive_scenario: Scenario =
        serde_json::from_str(include_str!("../../../../fixtures/scenarios/driving.json")).unwrap();
    let record = drive_scenario.map_record.as_deref().unwrap();
    let mut drive =
        crate::sim_drive::Drive::new(drive_scenario.drive.as_ref().unwrap(), record).unwrap();
    let mut samples = Vec::with_capacity((days * 24) as usize);
    let (
        mut status_polls,
        mut map_uploads,
        mut commands_ok,
        mut silences,
        mut corrupt,
        mut reconnects,
    ) = (0, 0, 0, 0, 0, 0);
    let mut outstanding: Option<oneshot::Receiver<io::Result<Vec<u8>>>> = None;
    let mut inject = 0;
    while next_hour <= days * 24 {
        let Packet::Publish(p) = packets.recv().await.unwrap() else {
            panic!("Expected firmware command")
        };
        let envelope: Envelope = serde_json::from_slice(&p.payload).unwrap();
        let packet = hex::decode(envelope.data).unwrap();
        let frame = decode(&packet).unwrap();
        let opcode = frame.payload[2];
        let mut reply = machine
            .respond(&packet)
            .unwrap()
            .expect("Simulator must understand every replay command");
        if frame.kind == 3 && opcode == 1 {
            status_polls += 1;
            if inject != 0 {
                match inject {
                    1 => {
                        // Leave this poll unanswered past the five-second freshness budget.
                        advance(DEADLINE + Duration::from_millis(250)).await;
                        observed.wait_for(Option::is_none).await.unwrap();
                        assert!(map_rx.borrow().is_none());
                        silences += 1;
                        inject = 0;
                        continue;
                    }
                    2 => {
                        *reply.last_mut().unwrap() ^= 1;
                        corrupt += 1;
                    }
                    3 => {
                        events.send(Event::Lost(device_id)).await.unwrap();
                        observed.wait_for(Option::is_none).await.unwrap();
                        assert!(map_rx.borrow().is_none());
                        device_id += 1;
                        reconnects += 1;
                        events.send(connect(device_id)).await.unwrap();
                        inject = 0;
                        continue;
                    }
                    _ => unreachable!(),
                }
            }
        }
        let response = Event::Response(
            device_id,
            Response {
                nonce: Some(envelope.nonce),
                data: hex::encode(reply),
            },
        );
        events.send(response).await.unwrap();
        if inject == 2 && frame.kind == 3 && opcode == 1 {
            observed.wait_for(Option::is_none).await.unwrap();
            inject = 0;
        }
        if frame.kind == 3 && opcode == 0x22 {
            let mut map = crate::parse_map(scenario.map_record.as_deref().unwrap()).unwrap();
            let docked = observed
                .borrow()
                .as_ref()
                .is_some_and(|s| s.status == "docked");
            map.update_part("track", scenario.track_record.as_deref().unwrap(), docked)
                .unwrap();
            map.update_part(
                "semantic_data",
                scenario.semantic_record.as_deref().unwrap(),
                docked,
            )
            .unwrap();
            maps.send_replace(Some(map));
            map_uploads += 1;
        }
        // Yield to the production actor before examining the command acknowledgement.
        tokio::task::yield_now().await;
        if let Some(rx) = outstanding.as_mut() {
            match rx.try_recv() {
                Ok(result) => {
                    result.unwrap();
                    commands_ok += 1;
                    outstanding = None;
                }
                Err(oneshot::error::TryRecvError::Empty) => (),
                Err(oneshot::error::TryRecvError::Closed) => panic!("Command reply lost"),
            }
        }
        if started.elapsed().as_secs() >= next_hour * HOUR {
            assert!(observed.borrow().is_some(), "Unrecovered firmware state");
            assert!(
                outstanding.is_none(),
                "Command did not complete within the hour"
            );
            // Exercise discovery, bounded coverage paths and dock cycles in each hourly sample.
            drive.start(&[((next_hour % 3 + 1) as u8, 2)], &[], true);
            let (mut work, mut battery, mut dock) = (18, 83, 1);
            let mut moved = false;
            for _ in 0..3600 {
                drive.advance(&mut work, &mut battery, &mut dock);
                moved |= work == 5;
                if moved && work == 18 && drive.finishing == 0 {
                    break;
                }
            }
            assert!(moved && work == 18 && drive.finishing == 0);
            let mut survey = crate::parse_map(&drive.grid(record).unwrap()).unwrap();
            survey.track(&drive.track().unwrap(), true).unwrap();
            samples.push(rss_bytes());
            // Keep the last hour free of outstanding work.
            if next_hour < days * 24 {
                if next_hour % 6 == 0 {
                    inject = match next_hour % 18 {
                        0 => 3,
                        6 => 1,
                        _ => 2,
                    };
                } else {
                    let (reply, ack) = oneshot::channel();
                    let action = if next_hour % 2 == 0 { "start" } else { "pause" };
                    commands
                        .send(Command {
                            packet: crate::work_command(action).unwrap(),
                            reply,
                        })
                        .await
                        .unwrap();
                    outstanding = Some(ack);
                }
            }
            next_hour += 1;
        }
    }
    drop(commands);
    task.await.unwrap();
    assert!(observed.borrow().is_none());
    let steady = &samples[6..]; // Allow six virtual hours for lazy allocator and codec initialization.
    let min = *steady.iter().min().unwrap();
    let max = *steady.iter().max().unwrap();
    let peak = *samples.iter().max().unwrap();
    let result = serde_json::json!({"virtual_days":days,"samples":samples.len(),"status_polls":status_polls,
        "map_uploads":map_uploads,"completed_commands":commands_ok,"silences":silences,
        "corrupt_responses":corrupt,"reconnects":reconnects,"peak_rss_bytes":peak,
        "steady_min_bytes":min,"steady_max_bytes":max,"steady_range_bytes":max-min,
        "steady_first_bytes":steady[0],"steady_last_bytes":steady.last()});
    println!("{result}");
    assert_eq!(samples.len(), (days * 24) as usize);
    assert_eq!((status_polls, map_uploads), expected_work);
    assert_eq!((commands_ok, silences, corrupt, reconnects), counts);
    assert!(
        peak <= 25_000_000,
        "Firmware soak exceeded the process RSS budget"
    );
    assert!(
        max - min <= 1_000_000,
        "Steady RSS varied by more than 1 MB"
    );
}
