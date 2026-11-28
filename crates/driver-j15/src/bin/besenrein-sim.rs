#![forbid(unsafe_code)]
use besenrein_driver_j15::{
    Config,
    simulator::{self, Scenario},
};
use std::{
    io::{self, Read},
    time::Duration,
};

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
    let cfg = Config::from_env()?;
    let scenario: Scenario = if let Some(path) = std::env::args_os().nth(1) {
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(2_097_153)
            .read_to_end(&mut bytes)?;
        if bytes.len() > 2_097_152 {
            return Err(io::Error::other("Scenario exceeds size limit"));
        }
        serde_json::from_slice(&bytes)?
    } else {
        serde_json::from_str(include_str!(
            "../../../../fixtures/source-derived/cleaning.json"
        ))?
    };
    scenario.validate()?;
    for attempt in 0..50 {
        match simulator::run(&cfg, scenario.clone()).await {
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) && attempt < 49 =>
            {
                tokio::time::sleep(Duration::from_millis(100)).await
            }
            result => return result,
        }
    }
    unreachable!()
}
