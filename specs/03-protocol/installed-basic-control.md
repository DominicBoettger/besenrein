# Installed J15 basic control

The C8 capture covers Valetudo 2026.02.0, commit `e4c924f1cf68da2753133677cbef42efb6ff0c3f`, and firmware V6.65.529. A kind-2 reply acknowledges the setting. Its payload carries the command argument after a zero result byte. Only a full, valid status payload supplies the work state used by the public API.

| Collection window | Setting sent (relative ms) | Correlated reply | Next status reply |
|---|---|---|---|
| start | First start request precedes this window | 444 ms, start argument 4 | 891 ms, docked |
| start | 26508 ms, pause argument 5 | 26572 ms, 64 ms elapsed | 26633 ms, docked |
| pause | 11981 ms, start argument 4 | 12080 ms, 99 ms elapsed | 12141 ms, docked |
| resume | 15070 ms, return argument 1 | 15142 ms, 72 ms elapsed | 15222 ms, docked |
| home | No basic setting in this window | — | All status replies report docked |

The repeated start used argument 4 because the most recent work state was docked. The installed implementation selects argument 6 when the most recent work state is paused. No recorded setting uses argument 6. The first start has no measured round-trip time. Each file has its own time origin. [Installed basic-control implementation](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/robots/midea/capabilities/MideaBasicControlCapabilityV2.js#L21-L84)

All 44 type-3 status replies and type-4 status reports combined carry work code 18 and battery 100. Station work codes 2 and 3 decode to dock cleaning while work remains docked. Station code 8 means dock idle. Job state changed from 0 to 1, which permits the resumable flag. In the second start exchange, unsolicited type-4 events arrived 58 ms and 78 ms after the request, before the matching 99 ms acknowledgement. The actor regression replays both, asserts the request is still pending, observes that the acknowledgement completes it, and confirms the next status poll still reports docked. The map query sequence also returned a zero result byte after opcode 0x22. [Sanitized C8 trace and owner observations](../../fixtures/captures/C8/MANIFEST.md)

The owner observed cleaning approximately three minutes after the first start, and returning after a second, untraced home command. The first home acknowledgement did not establish a return to dock. The owner also saw two empty REST bodies near dock transitions. Their exact HTTP status, cause and timing were not captured. Those observations fall outside the complete wire transition sequence. The simulator can script dock preparation across subsequent polls. The service derives the published work state from decoded firmware status. CI replays every sanitized frame, checks length, checksum, direction and nonce correlation, and distinguishes dock state from robot work. [Frame replay](../../crates/driver-j15/tests/installed_basic.rs) · [Actor regression](../../crates/driver-j15/src/cloud/actor_contract.rs)
