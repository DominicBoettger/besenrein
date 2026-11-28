# C7 manifest
- Valetudo 2026.02.0 (e4c924f), firmware V6.65.529, robot docked and idle (battery 100).
- Action: GET log/level (saved: info), PUT {"level":"trace"}, read back (trace), collected about 20 s of idle operation via GET log/content, then PUT {"level":"info"}; restore verified by GET (info).
- idle-polls.jsonl retains 12 frames with relative times, directions, topic aliases, frame lengths and nonce correlations. The five long status payloads retain only model-decoded status and settings fields as listed in the installed-idle replay test, including individual documented option bits. All other status arguments are zero and checksums have been recomputed. Carpet replies and short request frames retain their protocol bytes.
- The fixture uses a device alias and nonce pseudonyms. Wall-clock times and the MQTT product field were removed.
- Limits: collection window was short; log buffer holds the last few KB only. Home-broker messages were not aligned to this timeline.
