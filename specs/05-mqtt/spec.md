# Phase 5 — mqtt

Preserve the observed discovery, state, command and map contracts.

## Acceptance

Replay consumer fixtures through Mosquitto, recover from broker restart, and verify cleanup of retained favorite records.

## Installed broker observations

Valetudo 2026.02.0 at `e4c924f1cf68da2753133677cbef42efb6ff0c3f` supplied the installed discovery contract. Capture C4 contains 40 deliveries during 60 seconds. The 36 retained replays contain 23 discovery configurations and 13 state records. The four subsequent deliveries carry two Wi-Fi signal changes, each on the raw and HA state topics. Each captured delivery was QoS 0. Subscriber-side observations establish neither the maximum publisher QoS nor the retained store's age.

All 23 discovery topics and entity identifiers agree with the October reference. The February vacuum discovery lists fan speed before locate and omits the October HA clean-segments fields. The dashboard's independent room-clean command topic remains available. February names the binary sensor “Mop attachment”. The service reports its installed software version in discovery. The update entity and optional favorite buttons extend the baseline.

The ordinary service test `captured_discovery_and_docked_state_match_the_publishers` checks all 40 payloads through the MQTT publishing code. It uses the independently collected C7 docked status frame, a synthetic nine-room map matching the redacted segment labels, and Wi-Fi inputs from the sanitized C4 records. C4 and C7 were collected at different times. The capture includes no map-image bytes, availability transition, command, or reconnect. A configured optional-capability list is authoritative for publication and commands. Retained records cannot establish which optional capabilities are currently active.

The February source also supports a Home Assistant enable flag, a map-publication flag and optional Homie metadata. The installed profile has HA enabled, map data enabled and Homie disabled. The service honors the first two flags and emits the installed profile's native command and state topics. Full Homie metadata for other installations falls outside this profile. [Installed MQTT source](https://github.com/Hypfer/Valetudo/tree/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/mqtt)

In C5 the raw map and the 720 × 480 PNG arrived at QoS 0 with retain clear. The segment ID-to-name dictionary replayed on subscription. The live broker gate checks zlib framing, UTF-8 JSON, layer keys, PNG dimensions and its embedded map on a synthetic plan. A second subscriber checks replay after the first sees both map formats and segments. The isolated restart scenario seeds legacy retained images before the service starts. Physical calibration and exact refresh timing remain hardware evidence limits. [C5 MQTT shapes](../../fixtures/captures/C5/map-mqtt-shape.json) · [Broker contract test](../../scripts/broker-smoke.py)

The cutover gate uses one isolated loopback Mosquitto with the February MQTT controller and its discovery handlers, synthetic J15 capabilities, and C6 state inputs. It compares all 23 retained discovery payloads to C4 before cutover, during Rust operation, and after restoring February. Only the running implementation's software version changes. Killing each publisher exercises its retained last will. During Rust operation the test creates an HA-enabled room favorite. The BusyBox restore hook removes its discovery and the Rust update entity before restarting the reference publisher. The reference test controls MQTT and fixture inputs only. Physical firmware connectivity and HA's own entity registry remain owner checks. [Cutover gate](../../scripts/broker-cutover.sh)
