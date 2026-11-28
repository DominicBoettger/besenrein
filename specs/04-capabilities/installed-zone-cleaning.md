# Installed J15 zone cleaning

C10 covers REST starts on one rectangle and two rectangles, followed by a separate return command for each run. Both starts returned HTTP 200 and a correlated zero-result firmware acknowledgement. The owner used firmware V6.65.529 and Valetudo 2026.02.0. [Capture review](../../fixtures/captures/C10/REVIEW.md)

| Observation | One zone | Two zones |
|---|---:|---:|
| Requested iterations inside each zone | 1 | 2 |
| Actual pass byte in each firmware slot | 1 | 1 |
| Setting frame length | 25 bytes | 35 bytes |
| Setting-to-acknowledgement interval | 76 ms | 99 ms |
| First wire work status reporting cleaning, relative to start trace | 164.186 s | 164.305 s |
| First REST sample reporting cleaning, relative to start action | 165.0 s | 169.1 s |
| First REST sample reporting docked, relative to return action | 17.3 s | 53.4 s |

Both pinned revisions encode the same setting. Kind 2, opcode 0x05 carries a count and ten bytes per rectangle. Each slot contains a one-based index, four little-endian 16-bit coordinate words for pA.x, pA.y, pC.x and pC.y, and a pass byte. Both revisions use the top-level iterations value, defaulting to 1. The two occurrences of 0x02 in the captured two-zone setting identify the count and second slot. The setting and every matching active-zone record show one configured pass per rectangle. Neither run waited for physical completion of the configured passes. A top-level iterations value of 2 is covered by the API regression; its physical execution remains unobserved. [Installed implementation](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/robots/midea/capabilities/MideaZoneCleaningCapabilityV2.js#L15-L45)

Active-zone query replies (kind 3, opcode 0x27) and spontaneous notifications (kind 4, opcode 0x22) use a different ten-byte slot. Both recorded runs return zero-based indices followed by passes and the four coordinate words. These records establish the selected zones during dock preparation. Verified robot status supplies the cleaning transition. Both runs retain selection while returning, then report an empty zone list near docking. Capture replay checks both message types against the simulated query response. A separate actor regression checks primary client identity, state freshness and pending-command isolation before publishing new active-zone polygons. [Installed active-zone decoder](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/msmart/BEightParser.js#L599-L624)

The public REST corner order is pA top left, pB top right, pC bottom right and pD bottom left. The original rectangle dimensions and offsets are withheld. The source conversion uses a five-centimeter grid with a bottom-left firmware origin. Dashboard MQTT wrapping and execution of two passes from a top-level override still require separate evidence. [REST wire comparison](../../crates/api/tests/contracts.rs) · [Reviewed capture replay](../../crates/driver-j15/tests/zone_selection.rs)
