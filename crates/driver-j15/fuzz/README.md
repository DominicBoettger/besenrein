# Firmware parser fuzz gate

Run `crates/driver-j15/fuzz/run.sh` from the checkout. The default budget is 20,000 runs for each target with seed 529, a 4,096-byte mutation limit and AddressSanitizer. Override FUZZ_RUNS for longer campaigns. Generated feedback and failure artifacts go under CARGO_TARGET_DIR. The committed seeds derive from fixtures/source-derived and the pinned MSmart status poll.

The frame target exercises packet and J15 status decoding. The map target exercises header parsing, base64 and zlib decoding, bounds checks and segmented layer construction. Dedicated deterministic tests cover inputs above the mutation length limit, including the decompression and run-count budgets.
