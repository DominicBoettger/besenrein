//! Installed firmware paths and clean-record naming for the J15 supervisor.
#![forbid(unsafe_code)]
use std::ffi::OsStr;

pub const CLIENT: &str = "usr/navi/iot_node";
pub const LOGS: &str = "userdata/logs";
pub const RECORDS: &str = "iot";
pub const QUARANTINE: &str = "iot-quarantine";
pub const CRASH_LOG: &str = "userdata/logs/crash/crash_iot_node.txt";
pub const POSTBOOT: &str = "../../oem/_root_postboot.sh";

pub fn is_record(name: &OsStr) -> bool {
    name.as_encoded_bytes()
        .strip_prefix(b"proto_record_")
        .and_then(|s| s.strip_suffix(b".bak"))
        .is_some_and(|s| s.len() == 14 && s.iter().all(u8::is_ascii_digit))
}
