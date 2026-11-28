# Contributing

Use synthetic input and a loopback broker. Test changes with `just ci`. The gates require Rust stable and nightly, both musl targets, cargo-zigbuild, cargo-llvm-cov, cargo-mutants, cargo-audit, cargo-deny, cargo-fuzz, Node 22, npm, Mosquitto, BusyBox, ShellCheck, ImageMagick, QEMU user emulation, Git and Python. Browser tools and fonts are pinned in the npm lock. Prepare the reference checkouts and caches described in [release verification](docs/RELEASING.md).

Keep firmware behavior attributable to the pinned upstream source or a sanitized capture. Mark assumptions in simulator scenarios. Never submit raw device files, credentials, household maps or private identifiers. Agent-assisted development was used to implement the protocol translation, simulator, UI and test harness. Independent checks include differential tests against two upstream versions, packet replay, real MQTT clients, browser workflows, coverage, fuzzing and mutation tests. Physical acceptance belongs to the device owner.

## Supporting another robot

Implement the driver contract in a model crate and exercise it through the simulator, API and MQTT. Include golden inputs and expected outputs with their provenance. Device evidence must come from your own robot and be sanitized before submission. Vendor binaries, firmware and credentials must never be contributed. [Driver interface, examples and test commands](docs/ADDING-A-ROBOT.md)
