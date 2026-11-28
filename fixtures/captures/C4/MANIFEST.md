# C4 manifest
- Valetudo 2026.02.0 (e4c924f), MideaJ15MaxUltraValetudoRobot, firmware V6.65.529. Source: sanitized live, read-only subscriber for 60 s on topics homeassistant/# and valetudo/SyntheticCaptureRobot/#. Messages of other devices were filtered out on the HA host before leaving it.
- messages.jsonl: 40 messages (36 retained broker replays, 4 live Wi-Fi signal updates), relative ms, topic, QoS, retain, payload (JSON parsed where possible). 23 discovery configs counted from the JSONL: 1 vacuum, 9 sensors, 4 selects, 4 switches, 2 buttons, 1 number, 1 camera and 1 binary_sensor. The original manifest estimated 25.
- Redactions: room names replaced by "Room N", robot name by "Robot", IPv4 by 192.0.2.10, MACs zeroed. The fixture uses the synthetic Valetudo node id SyntheticCaptureRobot across topics, discovery and local configuration URLs.
- Missing: no map image publication was observed within the 60 s window (only the retained segments map); retained MapData payloads for the camera were not seen.

Fixture intake also replaced the residual Wi-Fi SSID and local IPv6 addresses with synthetic examples. The types, list length and observed signal levels are preserved.
