# Virtual J15 scenarios

Pass a JSON file as the first argument to `besenrein-sim` in a local demo. All files use the same invented 64 × 48 cell plan. A central doorway joins the left room to the right wing. The right wing has two rooms and a second doorway. The dock is at firmware grid coordinate (1, 1). The shoe and wire cells are excluded from navigation. The carpet is a semantic overlay. No household geometry is used.

| Scenario | Initial condition and observations |
| --- | --- |
| driving.json | A running job with 83% battery. The perimeter and hallway are known. A six-second tick moves the robot and surveys neighboring cells. REST/SSE and MQTT deliver the resulting map through the normal Rust service. |
| docked.json | Waiting at the station. Issue a room, zone, favorite or full cleaning job to observe pre-wash, coverage, return, wash, emptying and drying. |
| station-error.json | Poll 6 injects station error 106. Poll 12 models the owner servicing the tank. |
| client-restart.json | Poll 5 starts a return to the dock. Arrival terminates the simulator's two MQTT/TLS sessions. Its emulated vendor client reconnects. The primary needs a fresh correlated poll before commands become available again. HTTPS map uploads open new TLS connections per request. |

A successful firmware status poll advances `seconds_per_poll` virtual seconds (1–60). Tests can issue polls directly without sleeping. The seed selects the initial sweep direction. Commands carry the normal firmware room IDs, rectangular coordinates and pass counts. Movement uses horizontal coverage lanes and shortest traversable paths through doorways. Multiple pass selections add lanes to the target list. The trail retains at most 2,048 positions. Time, selection and seed determine movement; service-generated map nonces are intentionally unique.

## Timing evidence

- C8 recorded a successful early Home acknowledgement while cleaning continued. The model ignores the first Home during pre-wash. The owner also saw two empty REST bodies around dock transitions. Their timing and status codes are unknown. The Chromium test injects two empty state bodies, checks unavailable controls and reconnects to the simulated firmware. HTTP 200 is a test parameter.
- C9 first showed cleaning at +165.541 seconds on firmware and +168.4 seconds over REST. Pre-wash is modeled as 166 virtual seconds, rounded up to the next poll. At six seconds per poll the state changes on tick 28. REST and SSE follow the firmware poll.
- C10 confirms zone selection and shared pass semantics. C9 and C10 do not establish the physical room or zone visit order. Coverage lanes, travel speed, survey range and battery drain/charge rates are simulation parameters.
- C11 and C13 establish dock actions and error 106. Natural wash, empty and dry durations in the model are scenario parameters. The 80-second automatic post-job cycle serves accelerated tests.
- C5 establishes raw zlib JSON, a 720 × 480 Home Assistant PNG, live image delivery and a retained segment dictionary. The simulator uploads the firmware parts through HTTPS. The service encodes and publishes them. The ten-second detail-poll interval and per-poll track updates are local test choices. The C5 capture has no per-message timestamps.
- The host's read-only firmware observations record two vendor client aborts in clean-record upload followed by restarts. The restart scenario tests transport loss and recovery independently of the unconfirmed cause of the aborts.

The existing 21-day virtual-time replay exercises one additional complete room coverage, map and dock cycle per hourly RSS sample. It still gates peak RSS at 25,000,000 bytes and steady range at 1,000,000 bytes.
