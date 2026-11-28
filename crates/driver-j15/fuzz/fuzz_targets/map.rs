#![no_main]
#![forbid(unsafe_code)]
use libfuzzer_sys::fuzz_target;
use besenrein_driver_j15::parse_map;

fuzz_target!(|bytes: &[u8]| {
    if let Ok(text) = std::str::from_utf8(bytes) {
        let _ = parse_map(text);
    }
});
