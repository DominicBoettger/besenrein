# C9 independent capture review

The six collection windows use independent elapsed clocks. The host supplied a completion manifest for the third acquisition. The top-level files are temporary intake paths reused by the sender. [First acquisition](first-run/) · [Second acquisition](second-run/) · [Third acquisition and owner manifest](third-run/MANIFEST.md)

| Acquisition and window | Frames | Matched reads | Matched settings | Status frames | Active-room replies | REST state samples |
|---|---:|---:|---:|---:|---|---:|
| First room | 171 | 64 | 0 | 62 docked | 2 with IDs 5 and 6 | 24 |
| First return | 38 | 15 | 0 | 11 docked | 1 with IDs 5 and 6 | 4 |
| Second room | 271 | 104 | 0 | 86 docked, 2 cleaning | 6 with IDs 5 and 6 | 32 |
| Second return | 149 | 67 | 1 home | 1 cleaning, 14 returning, 4 docked | 13 with IDs 5 and 6, then 1 empty | 3 |
| Third room | 265 | 100 | 1 room | 79 docked, 5 cleaning | 6 with IDs 5 and 6 | 31 |
| Third return | 187 | 86 | 1 home | 1 cleaning, 14 returning, 5 docked | 16 with IDs 5 and 6, then 2 empty | 4 |

The first and second return windows begin during a read already in progress. The first room and return windows report dock preparation at 98–99% charge. In the second room window the first cleaning status appears at 165.038 seconds. In the second return window the home request has argument 1 and its acknowledgement echoes 0, 1 after 308 ms. The subsequent wire status changes from cleaning to returning and then docked. The final active-room reply, 625 ms after the first docked status, reports zero members. Each REST timeline starts with HTTP 200. The first two acquisitions contain 63 REST state samples. Neither of their room traces includes the initial setting frame.

The third room command was sent at 0 ms. Its 115 bytes encode ID 6 and ID 5 in request order with two passes each. The matching-nonce response at 303 ms contains payload `aa 01 03 00`. The first firmware cleaning report arrives at 165.541 seconds and the first REST cleaning sample at 168.4 seconds. In the separate third return window a home setting at 5.475 seconds receives its acknowledgement at 5.632 seconds. The first returning and docked wire statuses occur at 7.707 and 34.732 seconds. A read at 37.394 seconds reports no active rooms. The last request of each third-run window is an active-room read with no subsequent reply in the window.

The host manifest names the installed software, owner approval, REST request and log-level restoration. It describes earlier attempts as cut short. Their separately received partial snapshots are preserved under the first and second acquisition directories. Across the three acquisitions the replay checks all 1,081 frames and 98 REST samples. The final state readbacks establish membership and docking. They do not identify a physical sequence of room visits or confirm completion of two cleaning passes.

All original frame lengths and checksums were verified before sanitization. Pseudonymous device topics, nonce labels and relative timings are retained. Status payloads preserve work status, fan, water, volume, battery, mop attachment, operation mode, station error, dock status and resumability. Other status fields and the opaque arguments of `0xa8` events are zeroed. For the second and third return windows' `0xa3` events, the three documented error fields are retained and the two trailing bytes are zeroed. Dock-position replies use fabricated coordinates and angle. Modified frames have regenerated checksums. Room IDs are numeric protocol identifiers. The REST timelines contain elapsed time, HTTP status and public state fields.

The February source generator uses the third acquisition's status presets and the documented request. Its output, the Rust encoder output and the captured room request match in all 115 bytes. The simulator returns the captured setting acknowledgement and reports the same active-member bytes. The observed readback lists 5 then 6.
