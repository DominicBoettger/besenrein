# Maintainer research note on the J15 client

The self-built fixture exercised reconnect, timeout and local TLS trust checks under QEMU. It uses synthetic messages. A separate private startup observation reached navigation IPC. Firmware polling, client TLS policy and clean-record acknowledgement remain unverified.

## Public fixture

Run `scripts/vendor-emulation.sh --stub` with Rust's aarch64-unknown-linux-musl target, rust-lld, Clang/LLD, Linux coreutils, Python 3, OpenSSL, readelf and static QEMU installed. Set EMU_TEST_TMP to a writable executable filesystem outside the checkout. The output includes same-guest restart results for the three listener ports plus an ARM listener/manager-client topology check. The test also rejects an escaping library link and separately checks a missing shared library and a missing ELF interpreter.

The fixture protocol sends a single bounded line on a loopback TCP connection. Its invented state labels and framing apply only to the self-built guest. The peer and guest take a port and an optional comma-separated state sequence. EMU_TEST_PORTS overrides the ports for the local stub test. QEMU `-L` translates guest paths and leaves the host network and host filesystem accessible. Only the known fixture is run this way.
