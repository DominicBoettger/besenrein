# C5 map observations

## Initial REST delivery
- Delivered: REST map envelope shape, layer/entity type counts. Source: sanitized live (shape only; geometry withheld, would need a synthetic floor plan).
- The later MQTT delivery below supplies the encoding, sizes and field shapes.
- Files: map-rest-shape.json

## Update: MQTT map publications (live, shape only)
- Recorded about 480 s on `valetudo/<id>/MapData/#` while a short zone clean ran (read-only subscriber via the HA broker). Files: `map-mqtt-shape.json`.
- `MapData/map-data`: zlib-compressed JSON (header `78 9c`), QoS 0, not retained, many publications while the robot is out; sizes and the decompressed top-level fields are in the JSON file. `MapData/map-data-hass`: PNG image publications for the camera, QoS 0, not retained. `MapData/segments`: retained JSON id-to-name map (names redacted).
- Publication cadence was not timestamped (the recorder did not stamp messages); 65 map-data and 59 map-data-hass messages arrived within the clean window, 1 retained message each on subscribe for segments and one replay on subscribe.
- No pixel data, coordinates or ids are exported.

## Evidence limits

The JSON summary counts 70 raw and 64 camera publications. The recorder notes above count 65 and 59. Neither record contains individual timestamps or a packet log that would resolve the difference. Both report repeated map updates during the clean and a retained segment dictionary. The exported data contain neither image bytes nor calibration points. Retain and QoS describe the deliveries visible to the subscriber.
