# C12 reversible setting evidence

The running J15 Max Ultra used Valetudo 2026.02.0 (e4c924f) and firmware V6.65.529. The owner used REST and recorded firmware traffic during the set and restore windows. The completion manifest records restoration of the original log level (`info`). [Owner manifest](corrected-run/MANIFEST.md) All eleven accepted settings returned HTTP 200 with plain text `OK` in both directions. A subsequent settings read returned the requested value and another read verified restoration of the initial value. The two changes to the auto-empty interval each used two writes. [Reviewed collection](first-run/windows.jsonl)

| Setting | Initial → temporary → restored | SETTING opcode and arguments (hex), change / restore |
|---|---|---|
| Fan speed | high → low → high | `50 01` / `50 03` |
| Operation mode | vacuum and mop → vacuum → vacuum and mop | `58 01` / `58 00` |
| Water grade | medium → low → medium | `51 6c` / `51 73` |
| Speaker volume | 100 → 50 → 100 | `93 32` / `93 64` |
| Do not disturb | enabled 22:00–08:00 → 22:00–09:00 → 22:00–08:00 | `92 01 16 00 09 00` / `92 01 16 00 08 00` |
| Carpet sensor mode | lift → off → lift | `5e 01 04` / `5e 02 04` |
| Dock wash temperature | hot → warm → hot | `c5 02` / `c5 01` |
| Mop drying time | 2 h → 3 h → 2 h | `9b 06` / `9b 05` |
| Auto-empty interval | normal → frequent → normal | `9c 33 01`, `56 01 01` / `9c 33 00`, `56 01 01` |
| Auto-empty duration | medium → long → medium | `c7 03` / `c7 02` |
| Clean route | normal → quick → normal | `c9 00 00` / `c9 00 01` |

The service and both Valetudo source pins generate all 24 complete setting frames, including checksums. The 24 paired acknowledgements arrived 62–288 ms after their respective requests. The firmware replies echo the selected fan speed, operation mode and frequent-empty selector/value. Each other observed setting receives the short zero-status acknowledgement. The February high-water option encodes 120 and October encodes 122. The hardware exercise used only low (108) and medium (115). To rerun the source comparison, install the reference checkout’s Node dependencies, run its backend code generation, then invoke `node scripts/reference-settings.cjs /path/to/reference` from this repository. [Downstream REST and firmware replay](../../../crates/api/tests/support/installed_settings.rs) · [Upstream encoder replay](../../../scripts/reference-settings.cjs)

Seventeen of the 22 successful windows contain a setting-specific firmware report after the acknowledgement. DND uses an asynchronous `0x91` report, and the interval's readback combines dust frequency with its separate frequent-empty flag. The carpet sensor set window has only the pre-write carpet page. Both drying-time and clean-route directions lack a post-ACK setting-specific page in the window. Their REST readbacks are recorded separately. Actual completion of a cleaning or drying cycle falls outside these settings observations.

## Rejected and skipped requests in the first acquisition

Ten simple toggles received HTTP 500 with the JSON string `"Invalid action"` in both directions. The readbacks equaled each setting's initial value. The captured attempts cover key lock, obstacle avoidance, pet obstacle avoidance, carpet mode, camera light, mop twist, mop extension, collision-avoidant navigation, mop autodrying and furniture-leg handling. Both source pins use an `action` of `enable` or `disable`.

The attempted quirk writes used the quirk UUID as a path component. They covered Hair Cutting, Hair Cutting Turbo, AI Obstacle Classification, Quiet Auto-Empty, Carpet First, Deep Carpet Cleaning, Increased Carpet Avoidance, Stain Cleaning, Mop Cleaning Frequency, Mop Dock Mop Wash Intensity, Mop Dock Self-cleaning Frequency, Threshold Recognition and Threshold Boost. Each returned HTML 404 and the initial value persisted. Both upstream routers accept `PUT /api/v2/robot/capabilities/QuirksCapability` with `id` and `value` in its JSON body. Neither a rejected toggle nor a rejected quirk produced a firmware setting frame. The collector’s equality check for restoration succeeds when a rejected write leaves the setting unchanged.

Cliff Sensors was explicitly skipped. Wi-Fi reprovisioning and map-destructive actions were excluded from the exercise. The first acquisition recorded no successful toggle or quirk write. The owner also reports that map-segment material, obstacle images and key-lock notifications were outside the exercise.

## Corrected requests

All ten previously rejected toggles changed and restored after the owner sent valid actions. All 20 requests returned HTTP 200. Nineteen windows contain a post-acknowledgement firmware field. The carpet mode change has a later owner REST read. The corrected acquisition shows that selector-based toggle acknowledgements return status zero followed by both the selector and the written value. [Corrected switches](corrected-run/switches.jsonl)

The owner's second acquisition used the original capability routes. The second archive contains the new acquisition windows for settings retried after the first collection. The eleven successful cycles from the first acquisition occur only in its own archive. Both pin comparisons execute the unmodified upstream setters against an in-memory peer. The REST replay compares complete outgoing frames, correlates actual acknowledgements by local nonce, reads each successful setting back through the Rust application against the simulator, and compares available fresh firmware fields.

All thirteen permitted quirks changed and restored through the correct root endpoint. Every request received a matching acknowledgement and the subsequent owner REST read returned the requested value. Ten of the 26 quirk windows include a post-acknowledgement firmware report for the relevant field. These show Carpet First changing on, Increased Carpet Avoidance restoring off, plus both directions for Stain Cleaning, Mop Dock Self-cleaning Frequency, Threshold Recognition and Threshold Boost. The other windows have owner REST readback. No Cliff Sensors action was submitted. [Corrected quirks](corrected-run/quirks.jsonl)

| Quirk | Initial → temporary → restored | SETTING opcode and arguments (hex), change / restore |
|---|---|---|
| Hair Cutting | strong → off → strong | `c9 01 00` / `c9 01 02` |
| Hair Cutting Turbo | off → on → off | `c9 06 01` / `c9 06 00` |
| AI Obstacle Classification | normal → off → normal | `9c 15 00` / `9c 15 02` |
| Quiet Auto-Empty | normal → quiet → normal | `c9 04 01` / `c9 04 00` |
| Carpet First | off → on → off | `5e 02 05` / `5e 02 04` |
| Deep Carpet Cleaning | off → on → off | `5e 02 06` / `5e 02 04` |
| Increased Carpet Avoidance | off → on → off | `5e 02 0c` / `5e 02 04` |
| Stain Cleaning | off → on → off | `9c 08 01` / `9c 08 00` |
| Mop Cleaning Frequency | every_15_m2 → every_5_m2 → every_15_m2 | `59 00 05 03 14 03` / `59 00 0f 03 14 03` |
| Mop Dock Mop Wash Intensity | medium → low → medium | `59 00 0f 02 14 03` / `59 00 0f 03 14 03` |
| Mop Dock Self-cleaning Frequency | every_cleanup → every_3_cleanups → every_cleanup | `56 02 03` / `56 02 01` |
| Threshold Recognition | on → off → on | `9c 3a 00` / `9c 3a 01` |
| Threshold Boost | on → off → on | `9c 1c 00` / `9c 1c 01` |

The dock settings query payload starts with `aa 01 93`. The captured firmware replies to this query start with `aa 02 93` and contain five settings bytes. In the mop-cleaning frequency and wash-intensity windows these replies supplied the four companion bytes preserved by the next write. The service accepts this prefix for the dock settings query. Opcode `93` is also used by the unrelated speaker-volume SETTING message. Its captured acknowledgement has the ordinary `aa 01 93` prefix.

The complete review spans 114 windows with 1,873 source frames and 336 REST state samples. Across both acquisitions 34 distinct settings have an accepted change and restoration, with 70 request/acknowledgement pairs. A post-acknowledgement firmware sample for the setting exists in 46 of 68 accepted windows. The first acquisition also preserves 46 rejected windows.

## Archive fields

The initial acquisition contains 1,023 source frames and 198 REST state samples. Each line represents one setting in one acquisition window. It retains relative times, correlated local nonce aliases and full checksummed setting requests and acknowledgements. Other firmware records contribute only a setting-specific numeric projection or an omitted count keyed by direction, message kind, opcode and original frame length. The carpet read-modify-write pages retain two known option bytes. The corrected dock-settings records preserve the complete verified five-option replies and their actual payload prefix. The obstacle-avoidance precondition retains the AI recognition enable bit. The `initial`, `requested` and `readback` fields are the owner's REST observations. Battery, device identity, absolute times, map data, geometry, raw status, dock position and opaque vendor bytes are excluded.
