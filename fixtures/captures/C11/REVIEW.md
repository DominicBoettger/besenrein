# C11 station action replay

Valetudo 2026.02.0 (e4c924f) and J15 firmware V6.65.529 produced the six windows below. Times are relative to the beginning of each window. These acquisitions have independent clocks. The owner verified restoration of the original log level. [Owner manifest](corrected-run/MANIFEST.md)

| Window | Frames | Status frames | REST state samples | Result |
|---|---:|---:|---:|---|
| First auto-empty | 42 | 18 | 4 | HTTP 200. Setting `aa 01 5a 02 01`, matching zero acknowledgement after 75 ms. Emptying at 720 ms, idle at 21,631 ms. |
| First wash | 33 | 11 | 4 | HTTP 400 on `trigger`. Dock stayed idle. No station setting appeared. |
| First dry | 25 | 11 | 4 | HTTP 400 on the invalid action. Dock stayed idle. No station setting appeared. |
| Corrected wash | 101 | 39 | 6 | HTTP 200. Setting `aa 01 5a 01 01`, zero acknowledgement after 60 ms. Dock cleaning at 467 ms. The wash ended with error 106. |
| Corrected dry | 125 | 42 | 13 | HTTP 200. Setting `aa 01 5c 01` at 865 ms, zero acknowledgement at 942 ms. Dock drying at 1,248 ms and through the last wire sample at 96,327 ms. |
| Dry stop | 64 | 26 | 6 | HTTP 200. Setting `aa 01 5c 00`, matching zero acknowledgement at 77 ms. Dock idle at 442 ms. |

The Rust HTTP replay checks all 390 frame lengths and checksums, pairs request/reply nonces, compares setting bytes and returns the captured acknowledgements to the public route. Each of the 147 status packets passes through the firmware decoder and the REST attributes handler. The 37 REST state samples match a decoded public state within three seconds of the respective sample. The rejected attempts preserve the collector's truncated validation body. The two-hour drying cycle ended through an explicit stop. No natural drying completion or wash stop command was captured. [First acquisition](first-run/) · [Corrected acquisition](corrected-run/)

## Partial C13 error evidence

The corrected wash trace last reported a healthy cleaning dock at 30,203 ms. An `a3` event at 31,750 ms carried station error 106. The 31,770 ms status report retained dock code 3 (cleaning) and set error 106. At 32,417 ms the dock reported idle while error 106 remained. REST showed `status=error` at 35.2 and 42.5 seconds. The installed source maps 106 to a clean-water-tank warning and an empty component. The operator's REST projection recorded overall status, dock state, battery and flag. It omitted error details.

The next dry window opened with 106 still present. A zero-code `a3` event at 963 ms and a status report at 983 ms showed it cleared after the dry-start acknowledgement. C13 subsequently recorded a pending event with the exact installed message “Mop Dock Clean Water Tank empty or not installed”. The owner reports refilling the clean-water tank and emptying the dirty tank before the docked/idle recovery. The elapsed time between the independent windows and the precise instant of this maintenance remain unknown. [C13 event and owner report](../C13/confirmed-event/) The traces contain no firmware-link disconnect or timeout incident. [Installed J15 status mapping](https://github.com/Hypfer/Valetudo/blob/e4c924f1cf68da2753133677cbef42efb6ff0c3f/backend/lib/robots/midea/MideaValetudoRobot.js)

## Redactions

Original frame length, checksum and header fields were verified before export. Station setting and acknowledgement payloads, relative times, pseudonymous nonces and direction were retained. Status frames keep the work, station, error, battery, attachment, preset and resumability fields used by the replay. Other status bytes are zero. Dock-position replies contain synthetic coordinates. Error events keep their documented three codes. Opaque report arguments, all bytes of the opaque type-6 event, and unrelated readback values besides carpet mode/flags were neutralized. The exported frames have regenerated checksums. The host's reusable top-level filenames stay outside version control.
