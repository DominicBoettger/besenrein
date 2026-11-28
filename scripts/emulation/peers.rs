// Synthetic fixture protocol only. Each connection carries one bounded line.
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::Duration;

fn line(stream: &TcpStream) -> io::Result<String> {
    let mut text = String::new();
    BufReader::new(stream.take(64)).read_line(&mut text)?;
    Ok(text)
}

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let port: u16 = args[2].parse().expect("port");
    let addr = (Ipv4Addr::LOCALHOST, port);
    let profile = std::env::args()
        .nth(3)
        .unwrap_or_else(|| "idle-docked,clean-start,clean-end,silence".into());
    let states = profile.split(',');
    match args[1].as_str() {
        "guest-listener" => {
            let listener = TcpListener::bind(addr)?;
            let (mut stream, _) = listener.accept()?;
            stream.write_all(b"synthetic greeting")?;
        }
        "peer" => {
            let server = TcpListener::bind(addr)?;
            println!("ready");
            for state in states {
                let (mut stream, _) = server.accept()?;
                stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                assert_eq!(line(&stream)?, "synthetic-status\n");
                if state == "restart" {
                    drop(server);
                    writeln!(stream, "restart")?;
                    break;
                } else if state != "silence" {
                    writeln!(stream, "{state}")?;
                } else {
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
        }
        "stub" => {
            assert!(std::fs::read_to_string("/etc/hosts")?.contains("127.0.13.37"));
            assert_eq!(
                std::fs::read_to_string("/usr/navi/device-id")?,
                "synthetic-j15\n"
            );
            for state in states {
                let deadline = std::time::Instant::now() + Duration::from_secs(2);
                let mut stream = loop {
                    match TcpStream::connect_timeout(&addr.into(), Duration::from_secs(1)) {
                        Ok(stream) => break stream,
                        Err(err)
                            if err.kind() == io::ErrorKind::ConnectionRefused
                                && std::time::Instant::now() < deadline =>
                        {
                            std::thread::sleep(Duration::from_millis(20))
                        }
                        Err(err) => return Err(err),
                    }
                };
                let timeout = if state == "silence" {
                    Duration::from_millis(250)
                } else {
                    Duration::from_secs(2)
                };
                stream.set_read_timeout(Some(timeout))?;
                stream.write_all(b"synthetic-status\n")?;
                let reply = line(&stream);
                if state == "silence" {
                    assert!(matches!(
                        reply.unwrap_err().kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ));
                } else {
                    assert_eq!(reply?, format!("{state}\n"));
                }
            }
        }
        _ => panic!("expected peer or stub"),
    }
    Ok(())
}
