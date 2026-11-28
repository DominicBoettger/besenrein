#![no_main]
#![forbid(unsafe_code)]
use libfuzzer_sys::fuzz_target;
use besenrein_driver_j15::{Snapshot, decode};

fuzz_target!(|bytes: &[u8]| {
    let _ = decode(bytes);
    let _ = Snapshot::parse(bytes);
});
