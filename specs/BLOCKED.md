# Evidence and owner queues

C1 identifies the installed Valetudo release as 2026.02.0 and the firmware as V6.65.529. The [compatibility note](../docs/J15-COMPATIBILITY.md) records the differences from the October research pin, the capture-backed behavior and the limits of the observations.

| Dependency | What remains | What the development environment verifies |
| --- | --- | --- |
| C4–C10 coverage gaps | Availability and reconnect on the home broker, physical map calibration and per-message timing (C5 delivered both MQTT shapes), first successful poll, historical disconnect, aligned command and state timelines, dashboard MQTT payloads, physical room order, multi-pass completion | Isolated Mosquitto reconnect, synthetic map rendering, both upstream references and direct replay of the delivered records |
| C11–C13 | Natural wash/dry completion and a natural firmware timeout or reconnect. All 34 exercised C12 settings changed and restored. C13 identifies the C11 clean-water-tank fault and the owner-reported recovery. Each change-designated entry needs individual owner approval. | Deterministic scenarios, command and state contracts, source-derived fixtures and stale-state guards |
| Hardware acceptance | Actual firmware TLS and reconnects, startup time, RSS, Wi-Fi tools, installation and rollback, storage and boot hook behavior after a vendor update | Static native and emulated ARM binaries, resource gates, disposable-key rollback and fake-root installation |
| Production signing and publication | Owner public trust anchor, offline signing and publication to the owner's HTTPS feed | Unsigned package, four member digests, installer, signing script and update verification |

The room-split simulator partitions cells using the requested line. Only device acceptance can establish the resulting navigation map, segment identity and camera calibration. The original UI's configuration reset is unsupported. Recovery and release rollback are described in the [installation guide](../docs/INSTALLATION.md).

### Vendor emulation and prototype verification

The private-root builder and synthetic ARM fixture are available. The private host probe isolates the guest from the service state, observes four loopback ports and restarts the cloud while keeping the client alive. C14 identifies the executable and its dependencies. The private root was built successfully and the port directions are confirmed. A working isolated execution environment and normal-operation framing evidence remain outstanding. The real client's clean-end behavior and cause of the observed abort remain unknown. [Runbook and results](../docs/VENDOR-EMULATION.md)
