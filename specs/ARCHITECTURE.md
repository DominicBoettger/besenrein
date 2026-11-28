# Build and verification boundaries

Ship two static executables, supervisor and service. The supervisor owns child lifecycle and on-disk release selection. Use the service executable for heavier one-shot control operations when that keeps the resident monitor small. The host-only besenrein-sim provides deterministic firmware events. Share the frame codec and state types, then independently compare encodings with pinned JavaScript. Keep UI assets on disk and stream them.

The service uses one Tokio runtime thread. Separate the firmware connection, capability dispatch and HA/REST adapters at the state boundary. The build-time selection in `besenrein-firmware` supplies a `RobotDriver` to the service. The J15 driver owns local cloud sessions, state decoding and capability handlers. A dependency-free platform profile supplies the supervisor’s firmware paths. Both adapters consult firmware freshness. On memory pressure discard images and optional map work first. A controlled restart is the last recovery step.

Run fmt, clippy, unit/property tests, protocol differential fixtures, contract checks against a real test broker and camera decoder, virtual-time failure scenarios, target builds, coverage, dependency checks and the parity gate. Record target file sizes and sample native RSS during workload, including a sustained map stream and error flood. QEMU startup and simulated connect times have separate labels. Hardware validation is owner-run.

## Decisions pending device evidence

See docs/PROTOCOL.md for firmware questions. Read-only home configuration already establishes subnet access restrictions and optional basic auth. Test rustls with a local CA chain and queue the J15 CA bundle and real endpoint for owner acceptance. Vendor firmware update persistence and firmware reconnect after service restart require owner observations. Preserve original files and make installation repeatable. Refuse a favorite start while another job is active.
