# Owner acceptance on the J15

## Two-hour idle CPU and memory check

On 0.1.8 sequence 9 the owner observed 0.31–0.32 core over five consecutive five-minute intervals while docked. The ten-second thread sample attributed about 33% of one core to the runtime thread and 0.1% to mDNS. The vendor client opened about 0.7 HTTPS connections per second. RSS readings went from 4.7 MB to 7.2, 8.4, 8.1, 8.3 and 9.0 MB over roughly twenty minutes, with a 10 MB peak. At five-minute intervals the subsequent owner series reached 7,204, 8,376, 8,100, 8,304, 9,036, 9,684, 11,072, 10,692, 10,728, 10,804 and 11,476 kB. That is +4,272 kB over 50 minutes with no observed sustained plateau. The owner recorded end-to-end map upload times of 77–88 ms under Valetudo and 175–391 ms under 0.1.8. A repeated vendor log value of 3455 may represent the built message length. HTTP body sizes and the division of client, network, handshake and server time remain unverified. Valetudo used about 0.98 core docked.

On the candidate, keep the robot docked and idle for two hours with browsers closed. From the owner's authenticated local connection save `GET /api/v2/system/firmware/diagnostics` at the start, every five minutes, and at the end. Use snapshots from one uninterrupted service process. A reset of elapsed time or counters starts a new measurement window.

- For each pair of snapshots, add user and system ticks from `performance.processTicksNow`. Divide the difference by `ticksPerSecond × (difference in elapsedMs / 1000)` to obtain mean service cores. Apply the same calculation to `runtimeTicksNow` to isolate the event-loop thread. The acceptance target is at most **0.05 service core idle** over two hours. The comparable native replay used 345 process ticks versus 2,363 on 0.1.8. CPU cycles, clock rate and TLS capabilities differ on the device.
- Plot `memoryKiB.VmRSS`, `VmHWM`, `RssAnon` and `RssFile` against elapsed time. Report peak, first/last, and the RSS slope in KiB/hour over the final 90 minutes. Aim for steady RSS at or below 8 MB with no sustained upward trend. Compare the slope with `caches`, `serviceCaches` and `performance.runtimeTasks`. VmData includes private writable mappings. These procfs readings do not measure live allocator objects.
- Compare interval deltas of `performance.routes` and `performance.stages`. Count full, resumed and failed TLS handshakes. Record the HTTPS and MQTT protocol, cipher suite, key exchange and DER chain length from `performance.negotiatedTls`. A resumed handshake can omit a fresh key exchange. Compare the firmware client's end-to-end upload durations with the server stage deltas. Compare `mapPartsApplied`, `mapPartsSkipped`, `gridInflate` and MQTT bytes against the request rate. Wall times include I/O and queue waits. The stage totals overlap and cannot be summed as CPU time.
- Keep firmware/poll health, both vendor MQTT connections and HA availability under observation. Compare camera refresh and retained room discovery with C4/C5. Record cold-start time and service RSS separately. Hardware resumption, CPU and memory slope are owner acceptance results.

The reboot test is deferred until separate owner approval. The idle measurement uses the current running process.

## First physical installation

On 2026-11-22 at 09:15 local time the owner installed signed 0.1.8, sequence 9, on V6.65.529 over Valetudo 2026.02.0. Firmware, MQTT and poll health were true. The UI served on port 80. The real vendor client completed 101 HTTPS connections and two MQTT/TLS sessions with zero observed client restarts. Service RSS was 4.7–5.9 MB, supervisor RSS 1.2 MB and the prior Valetudo measurement about 83 MB. The report gives the installation time of day only.

The owner repaired the empty boot guard before reboot and restored the existing HA identities by setting the original identifier and removing 22 duplicates and their retained discovery. Cold/warm reboot, automatic identity migration on hardware, two-hour idle CPU, clean-end upload and SIGABRT behavior, and signed update/rollback on hardware remain open.

Record release commit, upstream build/firmware version, signed sequence, robot uptime, available flash and each measured result. Keep the original installer backup until rollback and uninstall have both passed. Only the owner runs these steps on the device.

## Baseline verified on the installed Valetudo

The owner collected C1–C13 on the Eureka J15 Max Ultra with Valetudo 2026.02.0 (`e4c924f1cf68da2753133677cbef42efb6ff0c3f`) and firmware V6.65.529. The Rust replacement has replayed these observations in the development environment. The owner subsequently installed Rust 0.1.8 as recorded above. [Version comparison](docs/J15-COMPATIBILITY.md) · [Capability evidence by row](specs/PARITY.md)

| Area | Installed evidence | Remaining physical comparison |
| --- | --- | --- |
| Inventory and REST | C1–C3 establish model, 40 ordered capabilities, 14 quirk records, empty timer collection and 20 status/body observations. C6 records ten ordered attributes twice. | Check the same reads on the installed replacement, including after restart. |
| Home Assistant and map | C4 contains 23 discovery configurations, 13 retained state records and four live Wi-Fi updates. C5 records 5 cm pixels in REST, zlib JSON and a 720 × 480 camera PNG delivered at QoS 0 during cleaning, and a retained segment dictionary. | The broker and camera gates compare the captured shape using synthetic geometry. Check camera alignment and refresh on the installed replacement. Verify real dashboard room/zone commands, map display, availability and entity continuity. |
| Basic, room and zone movement | C7–C10 establish idle polling, asynchronous reports, ACKs, delayed departure during dock pre-wash, a two-room/two-pass setting and single/double-zone settings. In C10 the nested per-zone iteration values produced one configured pass per zone. | A confirmed paused-state resume, physical room visit order and completed passes remain open. Measure command acknowledgement and the first reported work-state transition separately. |
| Station actions and faults | C11 records auto-empty, wash start, early wash failure and dry start/stop. C13 records the clean-water-tank event and owner-reported recovery after tank servicing. | Verify station status and event presentation in the replacement. The traces do not establish natural wash/dry completion or recovery after a firmware-link loss. |
| Settings | C12 establishes set/read/restore for 34 settings, including ten switches and thirteen quirks. Earlier invalid switch actions and quirk subpaths establish the 500 and 404 responses. | High water is source-verified. Cliff Sensors was read only. Wi-Fi provisioning, destructive map operations and obstacle image retrieval have no device-write evidence here. Use the parity matrix to distinguish direct observations from simulator scenarios. |

## Owner checks on the signed Rust build

- [ ] Record the signed replacement build and reuse the installed baseline above. Compare the raw MQTT stream, camera PNG and retained segment dictionary with C5. On the physical map, verify room boundaries and robot position line up with the dashboard overlay. Record discrepancies by capture ID.
- [ ] From a trusted host run the signed installer with --dry-run. Verify J15 model, firmware V6.65.529, free space and backup plan. Install a signed beta. Confirm original config permissions, boot hook, AI models and credentials handling. Re-run installation and verify idempotence.
- [ ] From cold and warm boots separately record elapsed time to first successful firmware poll, MQTT ready, service/supervisor RSS and memory availability. Observe both firmware clients, cached local credentials and rustls certificate validation using the robot's CA bundle. Use the supervisor's ctl status and doctor.
- [ ] Compare existing HA entity IDs and discovery to the capture. Exercise basic commands, a known room and a harmless zone under direct observation. Check dock/attachment/setting readback, map calibration, obstacle markers and camera refresh. Rename and delete an HA-enabled favorite and verify existing automations retain identity.
- [ ] Verify DND crosses midnight correctly and prevents a scheduled update. Exercise the owner-approved firmware-silence scenario, verify unavailable on MQTT and disabled commands, then verify fresh state after recovery. Confirm response to a service exit and to failure of a candidate release.
- [ ] Apply a signed update, verify its sequence and UI, then explicitly roll back. Reject incorrectly signed and downgraded packages. Check a second reboot and storage writes on ext2. Use a controlled acceptance environment for interruption scenarios.
- [ ] Sample over an ordinary multi-day workload, including map streaming and dock errors. Compare steady service RSS ≤25 MB, supervisor ≤2 MB, stripped binaries ≤8 MB and firmware connect ≤5 s. Record peaks, slope and reboot behavior.
- [ ] Run uninstall and verify the original Valetudo binary, config, startup line and HA behavior. Document any supervised hardware-only divergences before enabling unattended updates.

## Replacement UI and quiet resource checks

- [ ] From the normal tablet over robot Wi-Fi, open the new UI with internet access disabled. Record navigation-to-map and first working map interaction for five cold loads. Verify German/English selection, focus ring, accessible names, zoom, room selection, zone editing and the 2D/2.5D display. Use a dry selection and cancel before dispatch during quiet acceptance.
- [ ] Test favorite editing, name stability in HA, an occupied-job conflict and changed-map review in simulation first. Exercise movement or station actions only during an explicitly owner-approved hardware window. Confirm stale state, last map timestamp, reconnect and recovery from a fresh poll.
- [ ] Record `utime` and `stime` from fields 14 and 15 in the service process's /proc/PID/stat, process starttime (field 22), the host clock-tick frequency (AT_CLKTCK from the ARM64 ELF auxiliary vector if getconf is unavailable), and /proc/uptime at both ends of a two-hour docked idle interval. Compute cores as delta process ticks divided by ticks per second and elapsed uptime. Repeat a shorter UI-open interval separately. The target is at most 0.05 core for idle. The 0.58-core upstream observation covers mixed activity over 557 minutes.
- [ ] Read vendor firmware diagnostics. Match recognized clean-record crashes against the available bounded crash-log window. Verify recovery with a fresh poll. If a normal, independently scheduled cleanup produces another fault, retain sanitized timestamp, path shape, status and reconnect timing. The cause of the two historical crashes is unresolved.
- [ ] Compare all 23 visual design boards with the deterministic browser output and record approved per-board baselines. Verify existing entity IDs before and after cutover/rollback and confirm the unsigned default archive includes only the new UI. Use the signed package for the physical run.

### Owner review of cleaning options

- [ ] Review boards 24 and 25 in German and English. Check that whole-home cleaning has no pass control, rooms and zones use their reported pass limits, and favorites show their stored options.
- [ ] Compare the displayed chips with the current capability values. Check the single-use route and the scope of saved defaults.
- [ ] During a separately approved physical cleaning run, distinguish pause/resume, end and return to dock. Compare the previous settings before and after a temporary run. Record the actual position after end and the firmware transition from pre-wash through docking.

## Private emulation evidence

The public ARM64 stub exercises docked, start, end, silence and peer restart with synthetic messages. The private client run is pending a staged root, isolated host and sufficient IPC evidence. Record real client TLS rejection, fresh poll after cloud restart and any observed upload sequence separately from stub results. [Commands, conditions and evidence](docs/VENDOR-EMULATION.md)

## Firmware-client recovery (0.1.12)

- [ ] Confirm the installed supervisor is from the signed guard release. Check a fresh PID and the diagnostic connectivity sensor while docked.
- [ ] Compare the init environment using C15. On a naturally observed outage, correlate the last poll, RSSI/reconnect time, HTTPS/MQTT failure deltas, crash timestamp and supervisor events.
- [ ] Check quarantine counts, retained backups, restart working directory and recovery of fresh firmware polls. Confirm the independent HA connectivity sensor reports absence while the service remains connected.
- [ ] Verify the durable action counters across ordinary maintenance. A physical reboot test requires separate owner approval. Offline fake-process tests cover the reboot gates and rolling limit.
- [ ] Measure both processes together for two hours docked with real traffic. Record steady median RSS (target ≤8 MB), trend, peak RSS and CPU. Keep simulator and device results separate.

## Night volume (owner hardware acceptance pending)

- [ ] Check the robot's local clock, schedule, DND and current speaker volume. Confirm entry into the quiet window, a manual change for that night, firmware reconnection and next-morning restoration (minimum 60).
- [ ] In a separately approved owner-run reboot test, set volume to 0, verify it through a later firmware poll, reboot and listen for the startup tone. Record the audible result, stored volume immediately after boot and first service readback. The simulator cannot establish whether an early boot tone follows the stored volume.

## Supervisor handover on 0.1.13

- [ ] Record the pre-maintenance ledger, monitor and vendor PIDs/start times, config and favorites hashes, HA IDs, accepted marker and boot-hook hash. Confirm docked, idle, outside DND and quiet-volume readback.
- [ ] Bootstrap the legacy supervisor using the verified owner-signed archive. Confirm the new guard and service on sequence 13, then apply sequence 14. Observe the service reconnection and verify the vendor PID/start time, HA IDs, settings, favorites, boot hook and accepted marker.
- [ ] On the approved device, verify consistent service and supervisor health, `pending:false`, `high_water:14` and unchanged supervisor PID during the identical-image update. Record combined RSS and CPU for two docked hours.
- [ ] Exercise a later changed-supervisor update and eligible manual rollback in an owner-approved maintenance window. Record both component identities and preservation of the high-water sequence. Power-cut and unresponsive-candidate scenarios use the offline fixture.
