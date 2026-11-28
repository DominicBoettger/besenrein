use super::*;
use std::collections::BTreeMap;

#[tokio::test(start_paused = true)]
async fn correlates_session_nonce_and_checked_status_before_publishing() {
    let (events, rx) = mpsc::channel(8);
    let (commands, cmd) = mpsc::channel(8);
    let (states, observed) = watch::channel(None);
    let (maps, _) = watch::channel(None);
    let (out, mut packets) = mpsc::channel(4);
    let actor = tokio::spawn(actor(rx, cmd, states, maps));
    events
        .send(Event::Device(4, "device/soak/down".into(), out))
        .await
        .unwrap();
    let Packet::Publish(poll) = packets.recv().await.unwrap() else {
        panic!("Expected a status request")
    };
    let envelope: Envelope = serde_json::from_slice(&poll.payload).unwrap();
    let good = include_str!("../../../../fixtures/source-derived/status.hex").trim();
    for (device, nonce, fresh) in [
        (3, envelope.nonce.as_str(), false),
        (4, "unrelated", false),
        (4, &envelope.nonce, true),
    ] {
        events
            .send(Event::Response(
                device,
                Response {
                    data: good.into(),
                    nonce: Some(nonce.into()),
                },
            ))
            .await
            .unwrap();
        tokio::task::yield_now().await;
        assert_eq!(observed.borrow().is_some(), fresh);
    }
    events.send(Event::Lost(2)).await.unwrap();
    tokio::task::yield_now().await;
    assert!(observed.borrow().is_some());
    events.send(Event::Lost(4)).await.unwrap();
    tokio::task::yield_now().await;
    assert!(observed.borrow().is_none());
    let (reply, answer) = oneshot::channel();
    commands
        .send(Command {
            packet: crate::work_command("pause").unwrap(),
            reply,
        })
        .await
        .unwrap();
    assert_eq!(
        answer.await.unwrap().unwrap_err().kind(),
        io::ErrorKind::NotConnected
    );
    drop(events);
    actor.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn reports_update_confirmed_state_without_refreshing_poll_health() {
    let (events, rx) = mpsc::channel(16);
    let (_commands, cmd) = mpsc::channel(4);
    let (states, mut observed) = watch::channel(None);
    let (maps, _) = watch::channel(None);
    let (out, mut packets) = mpsc::channel(4);
    let actor = tokio::spawn(actor(rx, cmd, states, maps));
    // C6 saw the first firmware listener client only after 25.5 seconds.
    tokio::time::advance(Duration::from_millis(25_500)).await;
    assert!(observed.borrow().is_none());
    events
        .send(Event::Device(5, "device/demo/down".into(), out))
        .await
        .unwrap();
    let Packet::Publish(poll) = packets.recv().await.unwrap() else {
        panic!("Missing poll")
    };
    let poll: Envelope = serde_json::from_slice(&poll.payload).unwrap();
    let mut body = [0; 75];
    body[..4].copy_from_slice(&[0xaa, 1, 1, 18]);
    body[13] = 100;
    let response = |device, kind, battery, nonce: &str| {
        let mut body = body;
        body[13] = battery;
        Response {
            nonce: Some(nonce.to_owned()),
            data: hex::encode(encode(kind, &body).unwrap()),
        }
        .event(device)
        .unwrap()
    };
    events.send(response(5, 4, 97, &poll.nonce)).await.unwrap();
    tokio::task::yield_now().await;
    assert!(observed.borrow().is_none());
    events.send(response(5, 3, 100, &poll.nonce)).await.unwrap();
    observed.wait_for(Option::is_some).await.unwrap();
    events
        .send(response(3, 4, 97, "unsolicited"))
        .await
        .unwrap();
    tokio::task::yield_now().await;
    assert_eq!(observed.borrow().as_ref().unwrap().battery, 100);
    tokio::time::advance(Duration::from_secs(3)).await;
    events
        .send(response(5, 4, 99, "unsolicited"))
        .await
        .unwrap();
    observed
        .wait_for(|s| s.as_ref().is_some_and(|s| s.battery == 99))
        .await
        .unwrap();
    tokio::time::advance(Duration::from_secs(3)).await;
    observed.wait_for(Option::is_none).await.unwrap();
    events
        .send(response(5, 4, 98, "unsolicited"))
        .await
        .unwrap();
    tokio::task::yield_now().await;
    assert!(observed.borrow().is_none());
    drop(events);
    actor.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn captured_start_ack_completes_the_request_without_confirming_cleaning() {
    let trace: BTreeMap<String, String> =
        include_str!("../../../../fixtures/captures/C8/pause.jsonl")
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .filter(|row| row["direction"] == "from-firmware")
            .map(|row| {
                (
                    row["nonce"].as_str().unwrap().to_owned(),
                    row["frame_hex"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
    let (events, rx) = mpsc::channel(8);
    let (commands, cmd) = mpsc::channel(4);
    let (state, mut observed) = watch::channel(None);
    let (maps, _) = watch::channel(None);
    let (out, mut packets) = mpsc::channel(4);
    let task = tokio::spawn(actor(rx, cmd, state, maps));
    events
        .send(Event::Device(4, "device/capture/down".into(), out))
        .await
        .unwrap();
    let next = |p| match p {
        Packet::Publish(p) => serde_json::from_slice::<Envelope>(&p.payload).unwrap(),
        _ => panic!("Missing firmware request"),
    };
    let deliver = |key: &str, nonce: String| {
        let event = Response {
            data: trace[key].clone(),
            nonce: Some(nonce),
        }
        .event(4);
        let tx = events.clone();
        async move {
            if let Some(event) = event {
                tx.send(event).await.unwrap();
            }
            tokio::task::yield_now().await;
        }
    };
    let poll = next(packets.recv().await.unwrap());
    deliver("n43", poll.nonce).await;
    observed.wait_for(Option::is_some).await.unwrap();
    let (reply, mut ack) = oneshot::channel();
    let command = crate::work_command("start").unwrap();
    commands
        .send(Command {
            packet: command.clone(),
            reply,
        })
        .await
        .unwrap();
    let start = next(packets.recv().await.unwrap());
    assert_eq!(start.data, hex::encode(command));
    // Two independent reports arrived between the setting and its matching ACK.
    tokio::time::advance(Duration::from_millis(58)).await;
    deliver("n45", "other-1".into()).await;
    tokio::time::advance(Duration::from_millis(20)).await;
    deliver("n46", "other-2".into()).await;
    assert!(matches!(
        ack.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    ));
    assert_eq!(observed.borrow().as_ref().unwrap().status, "docked");
    tokio::time::advance(Duration::from_millis(21)).await;
    deliver("n44", start.nonce).await;
    assert_eq!(hex::encode(ack.await.unwrap().unwrap()), trace["n44"]);
    assert_eq!(observed.borrow().as_ref().unwrap().status, "docked");
    let poll = next(packets.recv().await.unwrap());
    assert_eq!(poll.data, hex::encode(encode(3, &[0xaa, 1, 1]).unwrap()));
    deliver("n47", poll.nonce).await;
    let latest = observed.borrow().clone().unwrap();
    assert_eq!(
        (
            latest.status.as_str(),
            latest.battery,
            latest.raw[36],
            latest.raw[37]
        ),
        ("docked", 100, 2, 1)
    );
    drop(events);
    task.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn captured_active_zone_event_updates_only_the_confirmed_primary_map() {
    let capture = include_str!("../../../../fixtures/captures/C10/single-run/zone_single.jsonl");
    let records: Vec<_> = capture
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .collect();
    let find = |kind, op, len| {
        records
            .iter()
            .map(|r| r["frame_hex"].as_str().unwrap())
            .find(|s| {
                let bytes = hex::decode(s).unwrap();
                bytes[9] == kind && bytes[12] == op && bytes.len() == len
            })
            .unwrap()
            .to_owned()
    };
    let status = find(3, 1, 86);
    let zones = find(4, 0x22, 25);
    let (events, rx) = mpsc::channel(8);
    let (commands, cmd) = mpsc::channel(4);
    let (state, mut observed) = watch::channel(None);
    let (map, view) = watch::channel(None);
    let (out, mut packets) = mpsc::channel(4);
    let task = tokio::spawn(actor(rx, cmd, state, map.clone()));
    events
        .send(Event::Device(4, "device/capture/down".into(), out))
        .await
        .unwrap();
    let next = |p| match p {
        Packet::Publish(p) => serde_json::from_slice::<Envelope>(&p.payload).unwrap(),
        _ => panic!("Missing request"),
    };
    let poll = next(packets.recv().await.unwrap());
    let deliver = |id, data: &str, nonce: &str| {
        let event = Response {
            data: data.into(),
            nonce: Some(nonce.into()),
        }
        .event(id)
        .unwrap();
        let tx = events.clone();
        async move {
            tx.send(event).await.unwrap();
            tokio::task::yield_now().await;
        }
    };
    deliver(4, &zones, &poll.nonce).await;
    assert!(view.borrow().is_none() && observed.borrow().is_none());
    deliver(4, &status, &poll.nonce).await;
    observed.wait_for(Option::is_some).await.unwrap();
    let empty = MapSnapshot {
        json: Arc::new(serde_json::json!({"entities":[]})),
        left: 10,
        bottom: 50,
        width: 40,
        height: 30,
    };
    map.send_replace(Some(empty.clone()));
    let (reply, mut answer) = oneshot::channel();
    commands
        .send(Command {
            packet: encode(3, &[0xaa, 1, 0x57]).unwrap(),
            reply,
        })
        .await
        .unwrap();
    let pending = next(packets.recv().await.unwrap());
    deliver(7, &zones, &pending.nonce).await;
    assert_eq!(
        view.borrow().as_ref().unwrap().json["entities"],
        serde_json::json!([])
    );
    deliver(4, &zones, &pending.nonce).await;
    assert_eq!(observed.borrow().as_ref().unwrap().status, "docked");
    assert_eq!(
        view.borrow().as_ref().unwrap().json["entities"],
        serde_json::json!([
            {"__class":"PolygonMapEntity","type":"active_zone","points":[5,5,15,5,15,20,5,20],"metaData":{}}
        ])
    );
    assert!(matches!(
        answer.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    ));
    let clear = hex::encode(encode(4, &[0xaa, 1, 0x22, 0]).unwrap());
    deliver(4, &clear, "untied").await;
    assert_eq!(
        view.borrow().as_ref().unwrap().json["entities"],
        serde_json::json!([])
    );
    tokio::time::advance(DEADLINE + Duration::from_secs(1)).await;
    observed.wait_for(Option::is_none).await.unwrap();
    assert!(view.borrow().is_none());
    deliver(4, &zones, "late").await;
    assert!(view.borrow().is_none() && observed.borrow().is_none());
    drop(events);
    task.await.unwrap();
}
