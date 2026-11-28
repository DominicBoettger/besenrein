# Adding a robot

Start with one observable operation, such as a docked status report. Record the model, firmware version, units and expected state transition. Keep a distinction between an observation on your own device and a value inferred from upstream code.

## Driver contract

Implement `RobotDriver` from `crates/driver` in a model crate. The current implementation is `crates/driver-j15`. The service and API use the build-time selection in `crates/firmware`. There is no model probing at startup.

- Start the local transport in `connect`. Keep cloud endpoint names, frame validation, bounded decoding, command encoding and acknowledgement checks inside the driver. Resolve platform paths and the provisioning peer in the driver.
- Publish state and map changes through watch receivers. Publish absence when firmware disconnects or a poll becomes stale. Expose the normalized state name, Valetudo attributes and shared map JSON through the trait. Clone the existing map reference for a subscriber.
- Register supported capability routes and their read, write and error responses. Provide the discovery catalog, optional capabilities, model identifiers and additional status topics. MQTT and the UI use these public contracts.
- Supply the quiet-volume control and its recovery deadline. The supervisor consumes the selected platform profile for vendor process detection, log handling and the boot hook. Treat signed manifest fields, on-device paths, MQTT identities and ledger formats as compatibility contracts for each installed model.

## Simulator and golden files

Build a host simulator for the new model. Give it an invented map, deterministic state transitions and a loopback-only peer. Exercise a command through the public API, check its encoded bytes, return the firmware acknowledgement and compare the resulting API and MQTT state. Include truncated input, an offline robot and reconnect. Use hand-reviewed expected values. Record the provenance of each golden file.

For the J15, prepare the reference checkouts from [UPSTREAM.md](UPSTREAM.md), then run:

```sh
export J15_DIFFERENTIAL_REFERENCE=/path/to/valetudo-2026.10.0
cargo test --locked -p besenrein-driver-j15 --test contracts
cargo test --locked -p besenrein-api --test contracts
scripts/installed-reference.sh
just ci
```

Use `just demo` for the end-to-end UI against the simulated device. The J15 reference cases are in `fixtures/source-derived`, `fixtures/captures` and `fixtures/scenarios`. Keep the existing J15 golden files when adding a model. Measure the combined service and supervisor RSS with the supervised replay under the 8,500,000-byte supervised-replay limit (the 8 MB target itself is judged on the device).

## Evidence for review

Submit only sanitized observations from a device you own, or synthetic fixtures clearly labeled as such. Remove addresses, serial numbers, MQTT identifiers, credentials, room names, household geometry, timestamps linked to occupants and image metadata. Reduce a trace to the fields needed for the test and inspect the final diff. Cite the revision and license of any public upstream source. Never contribute vendor executables, shared libraries, firmware, private keys, credentials or raw device captures.
