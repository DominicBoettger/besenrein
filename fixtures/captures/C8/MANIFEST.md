# C8 basic control, partial

The owner collected four windows using the installed Valetudo 2026.02.0 (e4c924f) and firmware V6.65.529. The owner approved start, pause, start again and return to dock. The log level was restored to info and verified. Each file has its own relative clock. The window names follow the collection labels. Decode the command argument inside each window to identify the action.

| File | Frames | Setting exchange present |
|---|---:|---|
| start.jsonl | 30 | Start acknowledgement without its request, then a paired pause |
| pause.jsonl | 36 | Paired start, argument 4 |
| resume.jsonl | 9 | Paired return to dock, argument 1 |
| home.jsonl | 54 | Polls, reports and map queries |

The four windows contain 129 frames. All passed original length and checksum validation before sanitization. Topics and nonce values are pseudonyms, and times are relative milliseconds. Basic setting commands, their acknowledgements and the poll requests retain their wire bytes. For 75-byte status payloads the fixture preserves work, fan, water, volume, battery, mop, mode, station error, station work and job state. Other fields are zeroed. Both dock position replies use fabricated coordinates and angle. Uninterpreted event arguments for 0xa8 and 0x90 are zeroed while preserving frame length, type and timing. Checksums were regenerated for changed frames.

The owner reported that REST attributes remained docked at 100% while the dock washed the mop and the job became resumable. The first cleaning status was seen about three minutes after the initial start. After the first return command the owner observed cleaning continue. An untraced second return brought the robot back, followed by dock cleaning, emptying and idle. Two REST reads returned empty bodies during dock transitions. These are coarse observations collected 12–25 seconds apart.

There is no second-return trace, wire confirmation of cleaning, paused-state resume (argument 6), final docking transition, aligned home-broker traffic or exact delay from acknowledgement to movement in these files.
