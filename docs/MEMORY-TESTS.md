# Memory measurements

## Three-week firmware replay

The static x86_64 musl test runs the production firmware actor, request correlator, simulator state machine, frame codec, map parser, track decoder and semantic obstacle decoder in one process. Tokio's paused clock advances to the next scheduled operation. The workload uses the source-derived cleaning fixture and injects silence, corrupt checksums and device reconnects. The actor must report unavailability on each fault and recover before the next hourly sample.

```sh
cargo test --locked -p besenrein-driver-j15 --release --target x86_64-unknown-linux-musl --lib cloud::soak::multi_day_replay -- --exact --ignored --nocapture --test-threads=1
```

The earlier baseline 21-day run finished in 39.69 real seconds. It processed 1,814,750 status polls, 164,948 map uploads with tracks and obstacles, and 420 work commands. It recovered from 28 silent intervals, 28 corrupt responses and 27 reconnects. Across 504 hourly samples, peak test-process RSS was **2,224,128 bytes**. After the first six virtual hours, RSS ranged from **2,215,936 to 2,224,128 bytes**. The test enforces a 1,000,000-byte maximum steady range and a 25,000,000-byte process ceiling. The separate service/broker test measures the full TCP, TLS, MQTT, HTTP and HA process workload.

## Service allocator comparison

`scripts/allocator-benchmark.sh` snapshots the service sources and builds two stripped native static musl executables with the workspace release profile. The original comparison below used mimalloc 0.1.52 with libmimalloc-sys 0.1.49 and their upstream defaults. The script now compares the embedded production defaults against the system allocator. Each run uses the same compiled simulator, a fresh private broker, the same input fixture and the same command sequence. The workload exercises discovery, state polling, maps, a pause, favorite creation/rename/deletion, broker restart and firmware loss. The harness alternates allocator order between trials.

```sh
J15_ALLOCATOR_SECONDS=30 J15_ALLOCATOR_RUNS=3 scripts/allocator-benchmark.sh
```

Set `MOSQUITTO_BIN` to the local Mosquitto server binary if it is outside PATH. Set `J15_TEST_PORT_OFFSET` if the benchmark's default loopback ports 30080, 30443, 30883 and 30884 are occupied. The output directory (`J15_ALLOCATOR_CACHE` or the build directory's `allocator-comparison/`) contains the per-run observations, experimental dependency lock, simulator checksum and summary.

| Allocator | Stripped service bytes | Peak RSS bytes in trials 1, 2, 3 | Median peak RSS bytes |
|---|---:|---|---:|
| musl system allocator | 3,549,640 | 5,373,952 · 5,324,800 · 5,283,840 | 5,324,800 |
| mimalloc | 3,660,136 | 15,912,960 · 18,001,920 · 15,912,960 | 15,912,960 |

All six trials discovered 24 entities and completed the map, favorite lifecycle, restart and offline checks. The same native simulator had SHA-256 `0b51a784969df1e3d54f424e4a4256dea7521a14f2a6a01b1bf18e98411cfc02`. Those short trials informed the 0.1.8 allocator decision. The full upload workload below guided the subsequent change. Device RSS remains an owner hardware acceptance measurement.


## Driving demo and browser load

The browser-load gate starts a native musl service, simulator and private broker. It records process CPU seconds per minute from Linux process ticks and samples service RSS during docked idle, docked with five state streams and driving with five streams. It checks that the sixth stream receives 503, closes one client and verifies admission after the slot is released. Eight-second samples give coarse host CPU estimates; the two-hour physical acceptance measurement uses the same process-time accounting. See the handover for candidate results.

The virtual soak also surveys the invented floor plan and returns to dock in each hourly interval. The one-day reference does 86,419 status polls and 7,855 uploads. The three-week reference does 1,814,750 polls and 164,948 uploads. These operation counts are asserted independently of elapsed host CPU time.

The November 21 host observation from 19:20 to 20:55 UTC covers 20 docked samples. Upstream Valetudo used 5,591 CPU seconds in 5,707 elapsed seconds (0.98 core) and 82.6–84.5 MB RSS. The earlier 0.58-core figure is the longer mixed-activity average. Both describe the installed upstream service. The physical Rust acceptance target remains 0.05 core idle over two hours. [Host measurements](../docs/robot-observations.md)

## Realistic idle upload workload

The isolated `vendor-https-soak` gate opens a fresh local TCP/TLS connection per request, uses the observed route proportions, and advances Tokio time by 10/7 seconds after each exchange. Four cycles produce 9,772 connections in about 3.88 virtual hours. The first three share a client session store, the rest force full handshakes. It tests both TLS resumption and the expensive full-handshake workload. Synthetic grids approximate the owner's 3455 log value using a 192 × 192 grid. The field's unit is unconfirmed. Overlay bodies repeat. `scripts/service-upload-replay.py BINS --rate 0.7` runs the same route proportions against a full native service with a local broker and docked simulator. It changes synthetic grid content every 128 requests and samples only the service PID. The default accelerated run uses 50 connections per second. It models allocation churn and request count, while the virtual-clock gate models the device cadence. The test includes the client and server in the same process. It checks the success replies, the two resumed handshakes, per-route totals, at most seven upload signatures, peak RSS ≤25 MB and a ≤1 MB RSS range after the first cycle.

`scripts/profile-firmware.sh OUTPUT` compares firmware-crate optimization levels with the same 128 grid requests, records Callgrind instruction references and counts DHAT allocations with cold and warm grid caches. It measures ARM service size and runs the TLS soak with static musl. It also builds a disposable copy with mimalloc and runs the same soak. Use a populated offline cache, Valgrind and an absolute CARGO_TARGET_DIR. The process-wide instruction counts include the test harness. Device CPU and allocator retention require the physical time series in [acceptance](../ACCEPTANCE.md).

### Memory and work bounds

| Resource | Bound and measurement |
| --- | --- |
| HTTP and MQTT ingress | Two HTTPS clients, four firmware MQTT clients, 16 service HTTP connections. HTTPS headers are bounded and bodies are capped at 2 MiB. Acknowledgement-only routes stream-discard the body. |
| TLS | Both listeners share a rotating ticket key and a 32-entry session-ID store. Individual cache keys are limited to 256 bytes and records to 16 KiB. Diagnostics expose occupancy and aggregate encrypted byte counts. |
| Upload fingerprints | Seven SHA-256 slots, independent of uptime. Grid reuse requires a current map and the same room-file identity and change time. Track reuse also checks the live map object and dock state. A session generation prevents delayed grid decodes from repopulating invalidated state. |
| Map | One current grid with up to 1,440,000 cells and 24,000 runs. Diagnostics give layer, compressed-pixel-value and entity counts. The MQTT publisher remembers the most recent map with a weak reference and releases the strong reference before waiting. It coalesces bursts to the newest frame within 100 ms. Availability loss bypasses this interval. |
| Store and streams | 50 favorites, 100 timers, 50 events, 32 redacted unknown requests, 128 service log lines, five map SSE clients and five log readers. MQTT discovery caches are bounded by the capability catalog, room IDs and favorite limit. |
| Metrics | Fixed route and stage arrays indexed by known protocol names. Unknown path spellings share one slot. Completed requests report count, total/max microseconds and min/max/sum of body bytes. HTTPS accept measures dispatch after TCP accept. TLS measures encrypted bytes read/written until handshake completion. MQTT publish measures local enqueue time for HA and write time for the firmware link. Response time includes the close. |


### Full-service investigation on native x86_64

The control was rebuilt from the revision embedded in the installed 0.1.8 package (`a4b6328`). Each comparison used a fresh service, docked simulator, synthetic TLS identity and private HA broker. The full-service replay sends a changing synthetic grid every 128 requests and forces a complete TLS handshake each time. Upload bodies were approximately 3,449–3,485 bytes. No device identity or map capture is required. MB in the following results means 1,000,000 bytes.

| Workload | Result |
| --- | --- |
| 0.1.8 control, 4,886 requests at 50/s | 5.32 MB at first sample, 37.81 MB at last sample, 2,363 process ticks |
| Candidate, same load | 5.33 MB at first sample, 6.28 MB at last sample, 6.59 MB sampled peak, 345 process ticks (85.4% fewer) |
| Intermediate candidate with system allocator | Changing grids still reached 39.88 MB over 19,544 connections. Turning HA off reached 24.92 MB over 9,772. Health checks alone stayed near 5.6 MB. Accepting and discarding 3,455-byte bodies peaked at 5.81 MB over 9,772 connections. A fixed connection worker pool did not resolve the growth. |
| Removing map clones and reusing bounded scratch with the system allocator | Moving the layer array into the new snapshot and retaining only a weak MQTT reference reduced the changing-grid result to 19.01 MB at 9,772 requests. Reusing the grid buffers reduced it further to 17.11 MB. |
| Allocator experiments | Unmodified mimalloc reached 27.10 MB. Disabling eager arena commit and purging immediately still reached 12.55 MB with transparent huge pages. Version 2 with eager commit and huge pages disabled reached 7.77 MB with immediate purge. The production v3 build uses direct OS allocations, disables eager arena commit and transparent huge pages through compile-time defaults. The old supervisor can launch it without environment changes. |
| Intermediate allocator build, 19,544 connections | Changing grids measured 6.52 MB steady median, 6.74 MB sampled peak and 0.10 MB fitted increase across the final two thirds. Identical replay uploads measured 6.17 MB median and 6.23 MB peak. The separate docked simulator still sends its normal updates. |
| Intermediate allocator build, 58,632 connections | 23.3 hours of request volume at 0.7/s, delivered at 480/s. Median 7.34 MB, sampled peak 7.78 MB, fitted increase 0.23 MB across the final two thirds. Service had 15–16 open descriptors and 10 live runtime tasks at the last diagnostic sample. |
| Intermediate allocator build at device cadence | 160 connections over 227 s at 0.7/s. Median 6.31 MB and peak 6.38 MB. This short native run establishes the traffic cadence only. |

| Final regression case | Offline result |
| --- | --- |
| 146,580 changing-grid requests at 950/s with HA active | 58.2 hours of request volume. Steady median 6,356,992 bytes, sampled peak 6,569,984 bytes, end 6,238,208 bytes. The linear fit across the final two thirds rose 16,440 bytes. A repeat measured a 6,348,800-byte steady median, a 6,565,888-byte sampled peak and a fitted change of −2,612 bytes. Both runs held 15 open descriptors and finished with 10 runtime tasks. |
| Actual device cadence on the native host | 128 connections over 181.4 s at 0.7/s. Steady median 6.27 MB and sampled peak 6.28 MB. |
| 19,544 identical replay uploads interleaved with the route mix | Median 6.12 MB, sampled peak 6.16 MB, fitted increase 20 kB. |
| Route/stage counters disabled in a disposable build | Median 6.41 MB with 19,544 requests and changing grids. |
| Plain HTTP handler on an in-process stream | 9,772 requests with changing grids. Client and server together used 5.62–5.73 MB across the samples. Run the ignored firmware unit test `plaintext_route_control` to reproduce. |

The extended regression exposed two remaining costs. With 146,580 requests the intermediate allocator build fitted a rise of 1.49 MB. Removing mimalloc's moving virtual-address hints lets Linux reuse released ranges and reduces the number of page-map entries touched. With that change one trial still had a 0.59 MB fitted increase. A second blocking worker appeared during the run. Grid decode, room-file reads and other filesystem operations now share one background worker in addition to the async runtime. The same trial then fitted a 0.016 MB increase. An 8 MiB allocator-arena experiment reached 8.54 MB peak and 7.98 MB median under this load. Production uses direct OS allocations.

The Massif control used a native GNU executable so Valgrind could interpose the system allocator. On the original 0.1.8 control, warm live heap finished near 1.04 MB, with a peak of 1.80 MB. On the intermediate candidate before buffer reuse, warm live heap was about 0.95 MB and peak 1.71 MB. The peak stack included a 337 kB copy of the layered map during an entity update. After reuse, 4,886 connections ended at 1.06 MB live, with a 1.44 MB peak. The retained decompression workspace accounts for some higher warm occupancy. Valgrind's own RSS activates the optional media guards. The uninstrumented musl run exercises HA map publishing at normal pressure. Together the measurements point to page retention and fragmentation under allocation churn on the host. They do not establish the allocator behavior of the installed ARM binary.

At the end of the changing-grid run the application had one map, five layers, eight entities, five upload signatures, two firmware MQTT clients, an empty TLS session-ID cache and no open firmware HTTPS sockets. Favorites, unknown requests and map/log stream readers were zero. Map publication disabled with HA connected measured 6.26 MB median over 14,658 connections. The diagnostic counter arrays have fixed cardinality and use saturating arithmetic. The guard release keeps one compressed-input buffer of at most 64 KiB between calls, a single row of at most 65,535 bytes and a reusable zlib decoder. It reads each row directly from the compressed input and reverses the collected runs to preserve the wire-visible layer order. MQTT reuses one encoder during cleaning and releases its workspace after a docked map publication. Sent PNG and zlib payloads transfer to the bounded MQTT queue.

The service gate sends 146,580 requests and samples RSS every 256 connections. It checks the final two thirds for a median at most 8 MB and a fitted rise at most 256 KiB. The RSS high-water mark and sample ceiling are both 10 MB. These thresholds detect the control regression while allowing page-level oscillations. A finite run cannot demonstrate an exactly zero long-term slope.

```sh
python3 scripts/service-upload-replay.py "$CARGO_TARGET_DIR/x86_64-unknown-linux-musl/release" --cycles 60 --rate 950 --check
```

Use `--grid-interval 0`, `--health-only`, `--disable-ha` or `--disable-maps` for controls. For a live-heap profile, build a native GNU release of the service with `--no-default-features`, place it and the native simulator in the same bin directory, and pass `--massif OUTPUT`. Compare `mem_heap_B` in the resulting snapshots. The instrumented process RSS includes Valgrind.

### Deterministic work and TLS

Over 128 synthetic grid requests, before the buffer reuse change, Callgrind counted 3,759,581 instruction references with firmware optimization level `z`, 3,326,362 with `s` and 3,190,413 with level 2. Stripped ARM service sizes in these trials were 3,314,952, 3,379,984 and 3,407,112 bytes respectively. The rest of the release retains its size-oriented profile. In the cold-cache control DHAT recorded 21,923,835 allocated bytes in 50,216 blocks. The warm-cache replay allocated 370,372 bytes in 1,495 blocks. These figures include the test harness.

Both firmware listeners share a server configuration and parsed signing key. The isolated TLS test observed TLS 1.3, AES-256-GCM with SHA-384, X25519 and a 364-byte synthetic certificate chain. Two resumptions and 9,770 full handshakes occurred in the virtual-clock test. Actual vendor negotiation and acceptance of tickets are visible in the device diagnostics.

## Supervised replay for beta 0.1.12

The native musl gate starts the real supervisor and service with a local broker, a docked simulator, and a synthetic process table. It samples both processes during 146,580 separate full TLS connections, equivalent to 58.2 hours at 0.7 connections per second. The steady window is the final two thirds of the samples. Run `python3 scripts/service-upload-replay.py /path/to/native/release --cycles 60 --rate 950 --check --supervised` after building the release workspace.

The first supervised run measured 8,822,784 bytes steady median with a 644,082-byte fitted rise. The final candidate measured 7,979,008 bytes combined and a −102,619-byte fitted change. Supervisor RSS stayed at 1,675,264 bytes. Service median RSS was 6,303,744 bytes and peak sampled RSS was 6,709,248 bytes. It used 15 descriptors throughout. The combined steady limit for the supervised replay is 8,500,000 bytes. GitHub-hosted runners vary by about 300 kB between runs of identical code (7.77 to 8.07 MB observed), so the limit sits above that spread; the 8 MB product target is judged on the robot, not the runner. The fitted-rise allowance stays at 256 KiB, with the existing 256 KiB fitted-rise allowance for page noise. Hardware measurement remains open.
