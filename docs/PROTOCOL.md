# Midea J15 protocol evidence

All Valetudo file references below are relative to `reference/valetudo/backend/lib/` at commit `78267517d3036258322b6760ba8a9979d197e249`. This is the source-derived contract. Firmware V6.65.529 and the installed Valetudo build are separate version identifiers. C1 identifies the installed upstream build as 2026.02.0 at `e4c924f1cf68da2753133677cbef42efb6ff0c3f`. The installed-tag differences and capture-backed contracts take precedence for this robot. [February–October comparison](J15-COMPATIBILITY.md)

## Model and firmware connection

The October J15 Max Ultra model inherits the modern Midea implementation and supplies its own water grades, capabilities and fourteen quirk registrations. It also registers a video streaming capability outside the owner's observed inventory. Use the observed inventory in the public contract. Sources: `robots/midea/MideaJ15MaxUltraValetudoRobot.js:16-102`, `robots/midea/MideaModernValetudoRobot.js:46-73` and the sanitized C2 inventory.

The dummy cloud binds to 127.0.13.37, MQTT/TLS on 8883 and HTTPS on 443. Both servers select a TLS context by SNI hostname. HTTPS registration returns the request UUID as device and client ID, MQTT connection information and host URLs. The health ping returns JSON. Store generated credentials locally and exclude provisioning bodies from captures and logs. Sources: `robots/midea/MideaValetudoRobot.js:24-24,60-71`, `msmart/MSmartDummycloud.js:63-83,127-170,777-778`.

Learn the command topics from firmware subscriptions ending in `/down` with prefixes `device/` or `ai/`. The pin also handles a `map/` subscription for older models. Client publications carry JSON. Send a serialized command with fields `data`, `nonce` (UUID), `version` (1), `timestamp` (rounded Unix seconds) and `productId` (valetudo). Device is the default target. The publisher uses QoS 0, retain false. A mutex serializes commands. Match replies by nonce, remove the pending request on completion or timeout, and dispatch unmatched valid packets as events. The default timeout is 5000 ms. Sources: `msmart/MSmartDummycloud.js:30-35,85-123,571-612,651-664,677-747`.

A connected MQTT client triggers an upstream callback on connection. A successful state poll independently requires a valid response packet and an MSmartStatusDTO. The replacement should measure those events separately, use monotonic time for health, and withhold live state until the latter succeeds. Sources: `msmart/MSmartDummycloud.js:79-83`, `robots/midea/MideaModernValetudoRobot.js:84-98`.

## Packet and command codec

| Offset | Content |
|---|---|
| 0 | Magic 0xaa |
| 1 | Length of the entire packet minus one, including checksum |
| 2 | Device type 0xb8 for a vacuum |
| 3–5 | Reserved, zero on serialization |
| 6–9 | Message ID, protocol version, device protocol version, message type |
| 10 through penultimate | Payload |
| Last | Two's complement of the sum of all bytes from offset 1 through the end of the payload, modulo 256 |

The constructor defaults both protocol versions and message ID to zero. The one-byte length and 11-byte minimum bound the payload at 245 bytes. Decode requires the magic, exact length and checksum to match. Modern commands carry the prefix `aa 01 <command>`. Types are setting 02, action 03, event 04 and dock 06, in hex. Source: `msmart/MSmartPacket.js:11-17,24-45,59-85,92-112,134-143`.

The modern status poll uses action 01, producing source-derived hex `aa0db800000000000003aa01018c`. BEightParser distinguishes status replies, zones, dock position, active segments and settings from spontaneous events. The basic-control setting writes work-status arguments 4 for start, 6 for resume from pause, 7 for stop, 5 for pause and 1 for dock, then polls state. Sources: `robots/midea/MideaModernValetudoRobot.js:84-98`, `msmart/BEightParser.js:104-154,164-195`, `robots/midea/capabilities/MideaBasicControlCapabilityV2.js:21-84` and packet encoding above.

## REST option discovery

Read `GET /api/v2/robot/capabilities/<type>/properties` for capability properties. A capability-specific router reads the current value with GET on the capability root and accepts changes with PUT. The general preset-selection router separately implements GET `/presets` and PUT `/preset` with a `name`. Sources: `webserver/capabilityRouters/CapabilityRouter.js:20-22`, `webserver/capabilityRouters/PresetSelectionCapabilityRouter.js:5-24`. In the following table router filenames are relative to `webserver/capabilityRouters/`, and model filenames to `robots/midea/capabilities/`.

| Capability | Root GET/PUT field | Properties or values in pin order | Router and model evidence |
|---|---|---|---|
| CarpetSensorModeControlCapability | mode | supportedModes = avoid, off, lift | CarpetSensorModeControlCapabilityRouter.js:5-24; MideaCarpetSensorModeControlCapabilityV2.js:79-88 |
| MopDockMopWashTemperatureControlCapability | temperature | supportedTemperatures = cold, warm, hot | MopDockMopWashTemperatureControlCapabilityRouter.js:5-24; MideaMopDockMopWashTemperatureControlCapability.js:75-84 |
| MopDockMopDryingTimeControlCapability | duration | supportedDurations = 2h, 3h, cold | MopDockMopDryingTimeControlCapabilityRouter.js:5-24; MideaMopDockMopDryingTimeControlCapability.js:66-74; core/capabilities/MopDockMopDryingTimeControlCapability.js:56-62 |
| AutoEmptyDockAutoEmptyIntervalControlCapability | interval | supportedIntervals = off, normal, frequent, infrequent | AutoEmptyDockAutoEmptyIntervalControlCapabilityRouter.js:5-24; MideaAutoEmptyDockAutoEmptyIntervalControlCapabilityV3.js:84-94 |
| AutoEmptyDockAutoEmptyDurationControlCapability | duration | supportedDurations = short, medium, long | AutoEmptyDockAutoEmptyDurationControlCapabilityRouter.js:5-24; MideaAutoEmptyDockAutoEmptyDurationControlCapabilityV2.js:62-71 |
| CleanRouteControlCapability | route | supportedRoutes = quick, normal, deep. mopOnly is empty and oneTime contains quick | CleanRouteControlCapabilityRouter.js:5-24; MideaCleanRouteControlCapability.js:65-78 |
| MopExtensionFurnitureLegHandlingControlCapability | GET enabled (boolean), PUT action enable or disable | A simple toggle | SimpleToggleCapabilityRouter.js:5-33; core/capabilities/MopExtensionFurnitureLegHandlingControlCapability.js:5-10; MideaMopExtensionFurnitureLegHandlingControlCapability.js:13-56 |
| MapSegmentMaterialControlCapability | PUT action set_material, segment_id and material | supportedMaterials = generic, wood, tile | MapSegmentMaterialControlCapabilityRouter.js:6-24; MideaMapSegmentMaterialControlCapability.js:74-84; entities/map/MapLayer.js:207-211 |

## Zone, segment and favorite behavior

The zone router translates PUT `{"action":"clean","zones":[...],"iterations":1}`. Each item contains four corner objects pA through pD with numeric x and y. The global iteration count defaults to one. J15 V2 publishes properties of 1–5 zones and 1–3 iterations. Its payload starts with the zone count, followed by ten bytes per rectangle: ordinal (one-based), pA x/y and pC x/y as four unsigned little-endian 16-bit coordinates, then the job iteration count. The router supplies the same count for each rectangle. The pinned properties define no minimum side length. Sources: `webserver/capabilityRouters/ZoneCleaningCapabilityRouter.js:6-45`, `entities/core/ValetudoZone.js:32-48`, `robots/midea/capabilities/MideaZoneCleaningCapabilityV2.js:15-45,51-61`.

C10 confirms the distinction between a slot number and a pass count on firmware V6.65.529. The single-zone setting is 25 bytes and the double-zone setting is 35 bytes. In the double run the owner supplied `iterations: 2` inside each zone. The installed REST router reads the top-level `iterations`, defaults it to one, and passes that value to the encoder. The two records therefore contain slot numbers 1 and 2 and a final pass byte of 1 each. A two-pass REST job uses top-level `"iterations": 2`. Completed passes were unobserved. Sources: [installed REST router](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/webserver/capabilityRouters/ZoneCleaningCapabilityRouter.js#L8-L39) and [installed zone encoder](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/robots/midea/capabilities/MideaZoneCleaningCapabilityV2.js#L16-L46).

The pinned MQTT setter expects an object with a zones array and optional iterations. The owner documents a bare array from the dashboard. Preserve both input forms and golden-test their equivalence with default iterations. Keep UI selection limits distinct from device capabilities. Sources: `mqtt/capabilities/ZoneCleaningCapabilityMqttHandle.js:20-63` and the C10 contract.

The room selector uses a dedicated segment command. It sends ten fixed slots, with selected segment ID, global iteration count, operation mode, fan and water grade in each populated slot. Its properties advertise 1–3 iterations and customOrderSupport false. No mixed room-and-zone command or per-item pass override appears in these two start paths. Favor separate room and zone favorite kinds. Varying pass counts within one job need firmware validation before being presented as supported. Sources: `robots/midea/capabilities/MideaMapSegmentationCapabilityV2.js:17-70,76-84`, `robots/midea/capabilities/MideaZoneCleaningCapabilityV2.js:15-45`.

No favorite CRUD was identified in the pinned backend routes. The segment and zone capability routers expose cleaning and the preset-selection router selects a setting by name. Named favorite storage and start are project extensions. Sources: `webserver/capabilityRouters/MapSegmentationCapabilityRouter.js:5-45`, `webserver/capabilityRouters/ZoneCleaningCapabilityRouter.js:4-47`, `webserver/capabilityRouters/PresetSelectionCapabilityRouter.js:4-25`.

## Map publication and camera consumer

The firmware map parser recognizes text records `info_map <id> <left> <bottom> <right> <top> <payload>`. The payload is base64 then zlib. Grid dimensions include both bounds. In the segmented variant, the first byte 0xaa occupies a pixel position, cells are row-major, and IDs 1–98 become segment layers. The parser flips y, combines layer metadata and converts positions using a 5 cm pixel size. The public coordinate origin is top left. Sources: `robots/midea/MideaMapParser.js:51-71,190-260,317-340,895-915` and `entities/map/ValetudoMap.js:8-45`.

Public maps carry size in cm, pixelSize, layers, entities and metadata with version 2 and a UUID nonce. Layer pixel runs are flattened triples of starting x, y and count. Preserve run ordering, room identifiers, axis conversion, path and obstacle entities. A randomly generated nonce cannot serve as a stable favorite map fingerprint. Sources: `entities/map/ValetudoMap.js:17-56`, `entities/map/MapLayer.js:129-171`, `robots/midea/MideaMapParser.js:78-137,164-183,317-334`.

The raw `MapData/map-data` topic carries zlib-deflated JSON bytes. The separate `map-data-hass` camera payload embeds the compressed data in a PNG. Missing maps or an uninitialized publisher yield null. The map node requests QoS 0. Source: `mqtt/handles/MapNodeMqttHandle.js:20-40,104-130,138-142,162-204`.

C5 records the installed raw and PNG deliveries during a zone clean, plus the retained segment dictionary. The raw stream starts with `78 9c`; the last 11,341-byte message expanded to 37,995 bytes of UTF-8 JSON. The last PNG was 35,029 bytes at 720 × 480. The PNG wrapper in both source tags adds 23,688 bytes to a compressed map, the difference also seen in the size summaries. The recorder did not pair individual messages. The installed source uses the Node zlib default and writes a CRC-protected `ValetudoMap` zTXt chunk. The replacement uses default-level zlib and the upstream wrapper. [C5 MQTT shape](../fixtures/captures/C5/map-mqtt-shape.json) · [Installed PNG encoder](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/mqtt/handles/MapNodeMqttHandle.js#L158-L224)

C5 saw QoS 0 and retain clear on live image deliveries, and a retained dictionary on subscription. C4 also replayed only the dictionary among those three topics. MQTT clears the retain flag on normal live forwards, so these observations establish HA-facing delivery behavior. The installed February code defaults readable properties to retained and passes that setting to the broker. The replacement implements the observed profile explicitly. Its startup clears legacy retained images and its room dictionary updates when the names or membership change. [C5 manifest](../fixtures/captures/C5/MANIFEST.md) · [February property default](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/mqtt/handles/MqttHandle.js#L39-L43) · [February publisher](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/mqtt/MqttController.js#L758-L767)

The pinned camera consumer selects the raw topic, zlib-decompresses, UTF-8 decodes and JSON-parses the Hypfer payload before rendering. It pins valetudo_map_parser 0.3.5. A contract test should pass actual emitted MQTT bytes to that consumer and render a synthetic segmented map with robot and dock positions. Consumer-only evidence at commit `26531196de60728c4d00cf211ceccc6469cff7fa`: [topic dispatch](https://github.com/sca075/mqtt_vacuum_camera/blob/26531196de60728c4d00cf211ceccc6469cff7fa/custom_components/mqtt_vacuum_camera/utils/connection/connector.py#L692-L706), [decompression](https://github.com/sca075/mqtt_vacuum_camera/blob/26531196de60728c4d00cf211ceccc6469cff7fa/custom_components/mqtt_vacuum_camera/utils/connection/decompress.py#L21-L28), [JSON decoding](https://github.com/sca075/mqtt_vacuum_camera/blob/26531196de60728c4d00cf211ceccc6469cff7fa/custom_components/mqtt_vacuum_camera/utils/connection/decompress.py#L83-L89), [dependency](https://github.com/sca075/mqtt_vacuum_camera/blob/26531196de60728c4d00cf211ceccc6469cff7fa/custom_components/mqtt_vacuum_camera/manifest.json#L13).

## Open questions

- C1–C3 establish the installed build, model, inventory and captured readback. Physical command effects still require the corresponding action captures.
- Determine which HTTPS routes the installed clients actually require during cold and warm startup. Obtain timing of connection, subscription, first valid status, disconnect and recovery to distinguish firmware backoff from service startup.
- Measure minimum practical zone geometry, firmware acceptance of varying per-item passes, map identity across ordinary updates and segment ID behavior after map replacement. Destructive map reset is owner-approved only.
- Validate the actual dashboard zone payload, map consumer output and retained discovery/availability across reconnects.
- Verify TLS with the robot's CA store and determine postboot and userdata survival after a vendor update through owner-run acceptance or prior sanitized observations.

## Migrated interfaces

The pinned MQTT implementation creates normal capability handles and selects optional handles using the migrated capability list. Upstream marks the carpet switches, carpet sensor mode, key lock, obstacle switches, speaker volume and current statistics as optional. A configured list takes precedence over the synthetic discovery fixture. C1, C2 and C4 identify the installed build, inventory and observed retained discovery. Retained messages alone cannot establish which optional handles were enabled at collection time. Sources: `mqtt/handles/RobotMqttHandle.js:47–61`, `mqtt/capabilities/CarpetModeControlCapabilityMqttHandle.js:6`, `mqtt/capabilities/CarpetSensorModeControlCapabilityMqttHandle.js:68`, `mqtt/capabilities/KeyLockCapabilityMqttHandle.js:6`, `mqtt/capabilities/ObstacleAvoidanceControlCapabilityMqttHandle.js:6`, `mqtt/capabilities/PetObstacleAvoidanceControlCapabilityMqttHandle.js:6`, `mqtt/capabilities/SpeakerVolumeControlCapabilityMqttHandle.js:66` and `mqtt/capabilities/CurrentStatisticsCapabilityMqttHandle.js:135`.

External access control checks the direct peer for private or loopback addresses and admits IPv6 addresses within an interface prefix. Broker credentials and private client certificate fields are redacted in the web interface. The application exposes the time client's configuration and status, and timers match UTC minute, hour and weekday. Sources: `webserver/middlewares/ExternalAccessCheckMiddleware.js:24–53`, `webserver/ValetudoRouter.js:118–147,303–309`, `webserver/NTPClientRouter.js:23–45`, `NTPClient.js:30–60,82–97`, and `scheduler/Scheduler.js:67–77`.

### Cleanup report and subsequent file upload

On 2026-11-22 the owner observed the protobuf clean-record POST return 200 on 0.1.10, followed immediately by `res:(null)` and SIGABRT in `MapService::_cleanRecordUpload`. After restart the same pending record produced the same sequence. This identifies the exchange. The sanitized evidence does not reveal the production cloud response, the field read by the vendor code, or which C++ operation threw.

| Candidate for the protobuf POST | Evidence and use |
| --- | --- |
| `{"code":"0","msg":"OK"}` | Default from 0.1.11. Both references send this object on the JSON clean-history route. It provides a success document on a completed protobuf upload. Acceptance by the vendor parser remains unverified. |
| `{"code":0,"msg":"OK","data":{}}` | Experimental comparison selected by starting the service with `J15_RECORD_ACK=numeric-data`. Neither reference establishes this schema for clean history. A different outcome would require a follow-up to distinguish code type from presence of data. |
| Empty HTTP 200 | Both references use this on the protobuf route, with a firmware 529 comment. The physical recurrence on 0.1.10 makes it unsuitable as a success acknowledgement for this installation. |

Both success bodies are static and independent of record contents, size and retry count. The service consumes the bounded binary request without retaining the record. Robot events and completed file PUTs still return an empty 200. [February history and protobuf handlers](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/msmart/MSmartDummycloud.js#L255-L260) · [February upload exchange](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/msmart/MSmartDummycloud.js#L468-L490)

Both references negotiate a file PUT with `POST /v1/biz/file/device/uploadFileUrl`, returning string code zero, message OK and an HTTPS URL in `data.url`. October additionally implements `POST /sts/files/device-diagnoses`, returning string `errorCode` zero, a fresh UUID nonce and a URL in the same field. Its firmware 558 examples include a DETECT request for a rectangle file. Rust now serves both negotiations and accepts the PUT on the returned path. The earlier `bridge_rects` log entry omits the HTTP path. Its association with the diagnoses route on firmware 529 is a hypothesis. The clean-record acknowledgement is a separate exchange. [October upload handlers](https://github.com/Hypfer/Valetudo/blob/78267517d3036258322b6760ba8a9979d197e249/backend/lib/msmart/MSmartDummycloud.js#L470-L537)

## November 21 HTTPS replay, device time and LAN discovery

The host counted successful responses between 16:17 and 19:14 UTC. Counts identify paths and load. The installed February implementation supplies the verbs and response bodies. The logs start after the last abort. [Host observations](../docs/robot-observations.md) · [Installed HTTPS handlers, lines 175–253](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/msmart/MSmartDummycloud.js#L175-L253)

| Observed request | Count | Response and processing |
| --- | ---: | --- |
| POST map/part/upload | 1,323 | Empty 200. Dispatch by mapPart. Borrow ordinary JSON strings while decoding the bounded body. |
| POST map/list/map, mop/forbidden, forbidden, virtual, track | 259, 185, 178, 175, 65 | Empty 200. Apply the map or the named part. The mop path updates no-mop areas separately from no-go areas. |
| POST cruise/list/points, map/list/adjacent, partition, 3d | 177, 3, 2, 1 | Empty 200. The installed map parser ignores these parts. |
| POST map/part/get | 1 | JSON with an empty data object. October additionally offers a semantic-node timing configuration. The J15 follows February. |
| GET /m7-server/actuator/health/ping | 25 | 200 with status UP. |
| POST /v1/biz/file/device/uploadFileUrl, PUT returned URL | 20, approximately 20 | Code 0, message OK and an HTTPS URL on the request hostname. The PUT accepts the file and returns an empty 200. |
| POST /v3/dev2pro/robot/event | 9 | Empty 200. The service drains the opaque payload in bounded chunks. |

The map and cruise paths above use the prefixes /v1/dev2pro/m7/ and /v1/dev2pro/ respectively. The offline replay exercises the reported frequencies with synthetic bodies and follows each returned URL. The live client bodies and the requests immediately preceding the aborts remain unknown. [Installed map dispatch](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/robots/midea/MideaMapParser.js#L82-L128) · [Upload handlers](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/msmart/MSmartDummycloud.js#L463-L490)

The host found eleven vendor NTP names redirected to 127.0.13.37 and no UDP 123 listener. That is consistent with the source. Valetudo implements an outbound time client with a configurable server, timeout and retry. Its own lookup timed out in C6. Rust also uses an ephemeral UDP source port and the migrated time configuration. The deployment's hosts file provides the vendor redirection. [Installed NTP client](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/NTPClient.js#L41-L94)

Valetudo starts both Bonjour and SSDP when advertisement is enabled. The host observed UDP 5353 and 1900. Rust advertises the HTTP and Valetudo service records on mDNS when enabled on the embedded device. Omission of the setting uses the upstream enabled default. SSDP is an intentional compatibility exception for this installation. A Windows Network/UPnP browser loses automatic discovery. The owner's HA entities use MQTT discovery, and the local UI remains reachable by mDNS or its address. [Installed advertisements](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/NetworkAdvertisementManager.js#L64-L110) · [Rust mDNS records](../crates/service/src/advertise.rs)

## Starting, pausing and ending J15 jobs

The J15 Max Ultra inherits BasicControl V2. Start sends work status 4, resume from pause sends 6, pause sends 5, stop sends 7 and home sends 1. Stop polls state after acknowledgement and issues no docking command. The source alone cannot guarantee the robot's physical stopping position. Quick route is explicitly marked one-time by the installed capability. Passes are encoded on room and zone targets. [Installed BasicControl implementation](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/robots/midea/capabilities/MideaBasicControlCapabilityV2.js#L21-L83) · [Installed route properties](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/robots/midea/capabilities/MideaCleanRouteControlCapability.js#L65-L77)

### Navigation IPC evidence

The four observed internal ports are separate from the firmware-to-cloud MQTT and HTTPS contracts. C14 does not identify a normal byte-level greeting or clean-state frame for each port. Synthetic stub labels exercise the harness lifecycle. The private probe only records port-level connections until peer framing is established. [Emulation evidence and runbook](VENDOR-EMULATION.md)

## Firmware requests at cutover

The first Rust installation recorded two redacted `POST /v3/dev2pro/*/*/*` requests. Both pinned dummy clouds register exactly two POST paths of this depth under that prefix, `enc/persistent/key` and `enc/rtc/key`. Both return the same deterministic HTTP 200 JSON with string code `0`, message `success`, a zero request ID and the upstream encrypted zero payload. Rust returns that constant response. Other suffixes follow normal unknown-request handling. Redaction prevents assigning either individual request to a specific path. The normal-operation route table above includes robot events, map parts, upload URL negotiation and file PUTs. It contains neither key route. The offline replay covers both candidates in addition to the observed routes. [February handlers](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/msmart/MSmartDummycloud.js#L414-L460) · [October handlers](https://github.com/Hypfer/Valetudo/blob/78267517d3036258322b6760ba8a9979d197e249/backend/lib/msmart/MSmartDummycloud.js#L416-L462)

## Vendor-client guard telemetry (beta 0.1.12)

The service reads the supervisor's bounded local report beside the heartbeat. The firmware diagnostics expose it as `vendorGuard` while fresh (at most 25 seconds old). The supervisor publishes only the timestamp from the first crash-log line. Action counts and sequence survive a restart. PID and absence durations describe this monitor's observation window.

Under the existing MQTT device identity, discovery adds a diagnostic connectivity binary sensor with unique ID `<id>_iot_node_healthy`. Every five seconds a fresh report produces QoS 1, non-retained `ON` or `OFF` at `<base>/VendorGuard/healthy`. Expiry is 35 seconds after the last publication. A change of action sequence publishes the latest report on `<base>/VendorGuard/event` with QoS 1 and no retain. Consumers can deduplicate by sequence. Multiple actions within one sampling interval share a summary and cumulative counts. The local supervisor log records each action. These publications continue during loss of the firmware poll.

In `performance.negotiatedTls`, `handshakeFailures` and `sessionFailures` each have separate MQTT and HTTPS counters for resets, premature EOF, invalid protocol data, timeout/cancellation and other I/O errors. Handshake cancellation includes a listener deadline expiring before negotiation completes. Session counters cover returned errors. They reset when the service restarts. Correlate deltas with Wi-Fi reconnect times and vendor error 35. These counters alone cannot identify the failing radio or peer.

## Night volume settings

`GET /api/v2/valetudo/config/quiet-volume` returns `{"enabled":true,"quietVolume":0,"quietStart":"20:00","quietEnd":"08:00"}` by default. PUT accepts any subset of those fields and returns the stored configuration. Times use local 24-hour HH:MM. Equal endpoints and volume outside 0–100 are invalid. Firmware writes use the existing speaker capability command and confirmation comes from a fresh status poll.

The HA switch and number belong to the existing device ID. Retained state is published on `<base>/QuietVolume/enabled` (ON or OFF) and `<base>/QuietVolume/volume` (0–100). Non-retained commands go to the same topic plus `/set`. Settings remain available through the broker during a firmware outage. Discovery and retained state are removed on identity retirement.
