# Source-derived firmware fixtures

These fixtures are synthetic evidence tied to Valetudo revision 78267517d3036258322b6760ba8a9979d197e249. Hardware observations belong in fixtures/captures.

- status.hex is the test input from backend/test/lib/msmart/BEightParser_test.js:88. The packet includes the header, payload and checksum.
- cleaning.json is a deterministic simulator scenario. The synthetic 4 by 4 segmented grid follows backend/lib/robots/midea/MideaMapParser.js:190–263 and 895–915. Poll steps use work_status and battery_percent from backend/lib/msmart/BEightParser.js:317–333. Work states follow backend/lib/robots/midea/MideaValetudoRobot.js:1191–1266. Poll numbers start at one. A step changes subsequent state. Optional drop_reply and corrupt_checksum affect the single named poll.

The track contains two cleaning points, encoded as big-endian x, y, type triples, following MideaMapParser.js:346–463. The semantic example represents a synthetic shoe and a non-existent image path using assets/protobuf/midea.proto:24–61 and MideaMapParser.js:620–681. The simulator sends these as separate compressed HTTPS uploads after a map poll.

The synthetic discovery catalog uses the installed 2026.02.0 vacuum command fields, supported-feature order and mop-attachment label. Its placeholders stand in for the configured topic prefix, identifier, friendly name and running service version. The C4/C7 replay test compares all HA discovery fields and the observed docked-state publications to the sanitized broker capture.

To regenerate discovery, install the upstream dependencies in an isolated checkout of commit `e4c924f1cf68da2753133677cbef42efb6ff0c3f` using `npm ci --ignore-scripts`. From this repository run `node scripts/reference-discovery.cjs /path/to/valetudo-2026.02 > fixtures/source-derived/discovery.json`.
