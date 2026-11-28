use super::{Config, DEMO, encode, simulator};
use bytes::BytesMut;
use mqttbytes::{
    QoS,
    v4::{Packet, Publish},
};
use serde_json::json;
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{
        ServerConfig,
        pki_types::{CertificateDer, PrivatePkcs8KeyDer},
    },
};

async fn next<S: AsyncRead + Unpin>(stream: &mut S, buf: &mut BytesMut) -> Packet {
    loop {
        match mqttbytes::v4::read(buf, 16 * 1024) {
            Ok(packet) => return packet,
            Err(mqttbytes::Error::InsufficientBytes(_)) => {
                assert!(stream.read_buf(buf).await.unwrap() > 0)
            }
            Err(e) => panic!("Invalid MQTT fixture: {e:?}"),
        }
    }
}

#[tokio::test]
async fn uploads_only_after_a_map_query_and_replies_to_each_command() {
    upload_exchange(false).await;
}

#[tokio::test]
async fn driving_status_poll_uploads_a_track_before_the_next_detail_query() {
    upload_exchange(true).await;
}

async fn upload_exchange(driving: bool) {
    let dir = tempfile::tempdir().unwrap();
    let mqtt = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let https = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let rcgen::CertifiedKey { cert, signing_key } =
        rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let config = Config {
        mqtt_bind: mqtt.local_addr().unwrap(),
        https_bind: https.local_addr().unwrap(),
        tls_dir: dir.path().to_owned(),
        demo: true,
    };
    let identity = json!({"names":["localhost"],"issuer_pem":"","cert":cert.pem(),"key":signing_key.serialize_pem(),"client_cert":"","client_key":""});
    std::fs::write(
        dir.path().join("identity.json"),
        serde_json::to_vec(&identity).unwrap(),
    )
    .unwrap();
    let server = ServerConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![CertificateDer::from(cert.der().to_vec())],
        PrivatePkcs8KeyDer::from(signing_key.serialize_der()).into(),
    )
    .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(server));
    let scenario = serde_json::from_str(if driving {
        include_str!("../../../../fixtures/scenarios/driving.json")
    } else {
        DEMO
    })
    .unwrap();
    let task = tokio::spawn(async move { simulator::run(&config, scenario).await });
    let exchange = async {
        let mut stream = acceptor
            .accept(mqtt.accept().await.unwrap().0)
            .await
            .unwrap();
        let mut buf = BytesMut::new();
        assert!(matches!(
            next(&mut stream, &mut buf).await,
            Packet::Connect(_)
        ));
        stream.write_all(&[0x20, 2, 0, 0]).await.unwrap();
        let _aux = if driving {
            let mut aux = acceptor
                .accept(mqtt.accept().await.unwrap().0)
                .await
                .unwrap();
            assert!(matches!(
                next(&mut aux, &mut BytesMut::new()).await,
                Packet::Connect(_)
            ));
            aux.write_all(&[0x20, 2, 0, 0]).await.unwrap();
            Some(aux)
        } else {
            None
        };
        assert!(matches!(
            next(&mut stream, &mut buf).await,
            Packet::Subscribe(_)
        ));
        let mut changed = false;
        for (kind, body) in [
            (3, vec![0xaa, 1, 1]),
            (2, vec![0xaa, 1, 0x50, 4]),
            (2, vec![0xaa, 1, 0x51, 101]),
            (2, vec![0xaa, 1, 0x58, 2]),
            (2, vec![0xaa, 1, 0xc5, 3]),
            (3, vec![0xaa, 1, 1]),
            (3, vec![0xaa, 1, 0x22]),
        ] {
            let msg = json!({"nonce":"fixture","timestamp":0,"productId":"fixture","version":1,"data":hex::encode(encode(kind,&body).unwrap())});
            let mut data = BytesMut::new();
            Publish::new(
                "device/simulator/down",
                QoS::AtMostOnce,
                serde_json::to_vec(&msg).unwrap(),
            )
            .write(&mut data)
            .unwrap();
            stream.write_all(&data).await.unwrap();
            let response = tokio::select! {
                packet=next(&mut stream,&mut buf)=>packet,
                _=https.accept(),if !driving && body[2]!=0x22=>panic!("Simulator uploaded a map after an unrelated command")
            };
            let Packet::Publish(response) = response else {
                panic!("Expected correlated response")
            };
            let json: serde_json::Value = serde_json::from_slice(&response.payload).unwrap();
            assert_eq!(json["nonce"], "fixture");
            let wire = hex::decode(json["data"].as_str().unwrap()).unwrap();
            let frame = super::decode(&wire).unwrap();
            assert_eq!(&frame.payload[..3], &body[..3]);
            if driving {
                // A status poll must publish motion even when no map query follows.
                // Read the HTTP request line over TLS to distinguish map parts.
                let mut upload = acceptor
                    .accept(https.accept().await.unwrap().0)
                    .await
                    .unwrap();
                let mut line = String::new();
                use tokio::io::AsyncBufReadExt;
                tokio::io::BufReader::new(&mut upload)
                    .read_line(&mut line)
                    .await
                    .unwrap();
                assert_eq!(line, "POST /v1/dev2pro/m7/map/list/track HTTP/1.1\r\n");
                return;
            }
            if kind == 2 {
                assert_eq!(frame.payload[3], 0);
                changed = true;
            }
            if body[2] == 1 && changed {
                assert_eq!(
                    (
                        frame.payload[8],
                        frame.payload[10],
                        frame.payload[34],
                        frame.payload[55]
                    ),
                    (4, 101, 2, 3)
                );
            }
        }
        let (upload, _) = https.accept().await.unwrap();
        drop(upload);
    };
    tokio::time::timeout(Duration::from_secs(5), exchange)
        .await
        .unwrap();
    assert!(task.await.unwrap().is_err());
}

#[tokio::test]
async fn room_edits_refresh_the_next_uploaded_grid_and_materials() {
    use super::{Command, oneshot};
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = Config {
        mqtt_bind: "127.0.0.1:0".parse().unwrap(),
        https_bind: "127.0.0.1:0".parse().unwrap(),
        tls_dir: dir.path().into(),
        demo: true,
    };
    let mut link = besenrein_driver_j15::start(cfg.clone()).await.unwrap();
    cfg.mqtt_bind = link.mqtt_addr;
    cfg.https_bind = link.https_addr;
    let sim =
        tokio::spawn(
            async move { simulator::run(&cfg, serde_json::from_str(DEMO).unwrap()).await },
        );
    let commands = link.commands;
    let command = |kind: u8, op: u8, args: Vec<u8>| {
        let channel = commands.clone();
        async move {
            let mut body = vec![0xaa, 1, op];
            body.extend(args);
            let (reply, ack) = oneshot::channel();
            channel
                .send(Command {
                    packet: encode(kind, &body).unwrap(),
                    reply,
                })
                .await
                .unwrap();
            let response = ack.await.unwrap().unwrap();
            super::decode(&response).unwrap().payload.to_vec()
        }
    };
    let run = async {
        link.map.wait_for(Option::is_some).await.unwrap();
        // Merge the two fixture rooms, split the result at x=2 and assign both floor materials.
        for (op, args, status) in [
            (0x26, vec![2, 1, 9], 1),
            (0x26, vec![2, 1, 2], 0),
            (0x27, vec![0, 0, 0, 0, 0, 0, 3, 0, 1], 1),
            (0x27, vec![2, 0, 0, 0, 2, 0, 3, 0, 1], 0),
            (0x31, vec![2, 1, 9, 2, 3], 1),
            (0x31, vec![2, 1, 2, 2, 3], 0),
        ] {
            assert_eq!(command(2, op, args).await, [0xaa, 1, op, status]);
        }
        command(3, 0x22, vec![]).await;
        let edited = link
            .map
            .wait_for(|map| {
                map.as_ref()
                    .is_some_and(|m| m.json["layers"][1]["metaData"]["material"] == "wood")
            })
            .await
            .unwrap()
            .clone()
            .unwrap();
        let layers = &edited.json["layers"];
        assert_eq!(layers[1]["compressedPixels"], json!([2, 1, 1, 2, 2, 1]));
        assert_eq!(layers[2]["compressedPixels"], json!([1, 1, 1, 1, 2, 1]));
        assert_eq!(layers[2]["metaData"]["material"], "tile");
    };
    tokio::time::timeout(Duration::from_secs(8), run)
        .await
        .unwrap();
    sim.abort();
}
