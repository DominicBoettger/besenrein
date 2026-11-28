# UI data contract

The J15 frontend can run on a workstation against `just demo`. Use the same API for desktop and mobile. The optional fallback UI comes from the pinned release. The design screenshots specify the J15 client's presentation.

| Screens | Data and actions |
| --- | --- |
| 01–04, 15–16 | Read robot state and subscribe to state attributes SSE. Use capability availability and return status to distinguish a silent firmware link from loss of the web service. Disable command controls when stale. The last map may be shown with its previous timestamp. |
| 05, 17–18 | Read robot state/map and its SSE stream. Layers, segments, paths, obstacle points and image references use upstream map coordinates. Wall extrusion is presentation only. |
| 06 and 21 | Read segment and zone properties, select current segments or rectangle points, then submit the matching capability action. Room and zone jobs use separate commands. Show the device's shared iteration limit when a selection cannot represent individual passes. |
| 07 | Use /api/v2/timers and its properties and action routes for the schedule. |
| 08–14 and 20 | Discover supported IDs with /api/v2/robot/capabilities. Load each capability's properties, presets or quirk metadata using the routes in PARITY.md. Confirm destructive actions in the client. |
| 19 | Design tokens are static client resources. |
| 02, 06, 21–23 | GET/POST /api/v2/favorites, GET/PUT/DELETE /api/v2/favorites/{id}, POST /api/v2/favorites/{id}/start. Preserve UUID for HA identity. A busy robot or changed map requires the client to present the returned conflict. |

Keep DE/EN UI strings in the new client's translation resources. Button labels and sample numbers in the design do not define firmware payloads. Hardware-specific open questions are tracked in the capture queue.

Firmware diagnostics use the read-only `GET /api/v2/system/firmware/diagnostics` extension. `firmwareFresh` follows the state actor's last verified poll. `crashLog` reports whether the vendor log could be read, whether its 32 KiB tail was truncated, count of clean-record stack markers in complete local lines, and the last associated timestamp or null. `unknownRequests` holds at most 32 method, redacted path, Unix time and status records. The review gate and its treatment of the token and inventory boards are documented in [browser design review](visual-review.md).

The diagnostics fields `mqttTlsAccepted` and `httpsTlsAccepted` count successful server-side handshakes since service start. The vendor harness requires an increase in each counter and a fresh poll after each client launch.

The schedule editor reads `GET /api/v2/timers/properties` before offering actions. The installed action set includes full and segment cleaning. UTC is explicit in the time control. Segment timers preserve room IDs, shared iterations and optional supported fan, water and operation-mode pre-actions. Favorites retain their UUID through inline rename and map review. Review shows the current map and disables saving until every referenced room exists. Zone coordinates and each item's passes can be amended before updating the stored fingerprint.

### Job options introduced after the demo review

Start actions for BasicControl, MapSegmentation and ZoneCleaning accept optional `jobOptions` and `saveDefault` fields. The keys are the operation-mode, fan-speed, water-usage and clean-route capability IDs. Each value comes from that capability's presets or supported routes. Legacy requests keep their wire contract. Resume, pause and home retain their original actions. The replacement UI exposes the option values as chips and opens the compact sheet before dispatch. Quick route supports one job. Whole-home cleaning has no passes property. Room and zone pass limits come from their respective capability properties.

A temporary launch writes and syncs a bounded recovery record before sending the first settings command. The service serializes changes, awaits firmware acknowledgements and keeps the original values through docked pre-wash and pause. A terminal observation following activity, an error or an acknowledged stop triggers restoration. A restarted service restores as soon as it has a live firmware session. Interrupted restoration retries the idempotent setting commands. Saving defaults keeps the global settings on the robot. For per-target iteration counts the service saves separate room and zone UI defaults, accessible through GET /api/v2/robot/job-defaults. Whole-home has no iteration override. Favorites persist optional settings alongside their existing per-item iterations. A favorite launch without a body uses its saved options, including when started from Home Assistant. An explicit launch override affects that run.

Review boards 24 and 25 show the option sheet and the idle start card. These owner-requested additions have no supplied design PNG. They appear alongside the original boards for review.
