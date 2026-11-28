//! Build-time driver selection for the distributed service.
#![forbid(unsafe_code)]
pub use besenrein_j15_platform as platform;

#[cfg(feature = "runtime")]
mod runtime {
    pub use besenrein_driver::{BrokerCommand, RobotDriver, SERVICE_VERSION, identity, metrics};
    pub use besenrein_driver_j15::J15 as Driver;
    pub type Link = <Driver as RobotDriver>::Link;
    pub type Snapshot = <Driver as RobotDriver>::Snapshot;
    pub type MapSnapshot = <Driver as RobotDriver>::Map;
    pub mod quiet {
        pub type Quiet = <super::Driver as super::RobotDriver>::Quiet;
    }
}
#[cfg(feature = "runtime")]
pub use runtime::*;
