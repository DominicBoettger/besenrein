# J15 replacement handover

## Supervisor updates in beta 0.1.13

The unsigned ARM64 archive for sequence 14 is `/cache/target/releases/j15-0.1.13-beta.unsigned.tar`. Build commit `396e14d`, SHA-256 `4fbae9f610e34bbaa0788b89cbcd87e7a4aab56db5511af9bafc832e6a5e086f`. The packaged installer and supervisor contain the repository's public verification key.

For the installed pairing of supervisor 0.1.11 and service sequence 13, verify the owner-signed bundle on the workstation. Run the bootstrap helper with the verified binary, manifest digest and sequence 14 while docked and idle. The helper proves the new guard and monitor against the existing service before replacing the boot executable. Then apply the same signed bundle with `ctl update FILE beta`. Subsequent signed updates can replace the monitor directly. [One-time commands](../docs/INSTALLATION.md#one-time-bootstrap-from-supervisor-0111) · [Recovery](../docs/OPERATIONS.md#supervisor-probation-and-recovery)

Native tests covered signed handover, guard absence, lost coordinator, cancellation during probation, immediate rollback and an unchanged supervisor. The interruption test killed transaction workers at eleven checkpoints on a disposable filesystem. The exact packaged ARM monitor recovered an interrupted ledger under QEMU and observed its synthetic vendor PID with zero restarts or reboots. The packaged service served the C5 map. The native camera consumer rendered the replayed map. Workspace tests (248), Clippy, installation and packaging checks and the offline release audit passed. Physical power loss, first bootstrap and two-hour docked RSS on the J15 remain owner acceptance items. [Acceptance](../ACCEPTANCE.md)

The final supervised native replay used 146,580 fresh TLS connections. The combined steady RSS median was 7,864,320 bytes (service 6,299,648, supervisor 1,564,672), leaving 135,680 bytes below the 8,000,000-byte limit. The fitted steady change was −242,351 bytes. Two earlier builds exceeded the positive 262,144-byte trend limit. The final encoder releases docked map compression scratch space.

## Child-lock display fix for beta 0.1.12

The preceding unsigned ARM64 archive is `/cache/target/releases/j15-0.1.12-beta.unsigned.tar`, built from `50df93f`. SHA-256 is `ca745f5a0161139abaeb81073e92cd70e2b4037c4adad86f09e4f00b54777af6`. Version 0.1.12 reuses sequence 13 because the previous candidates were never signed or deployed. It includes the night-volume schedule and the vendor-client guard below.

The lock bit comes from byte 45 of the firmware status payload. The API already used this payload. The startup race was an immediate 503 before the first poll. A status-backed switch now waits up to two seconds for the existing firmware poll and returns 503 if the state remains unknown. Overview and settings read each capability independently. Failed reads retry after one, two and four seconds, then every five seconds. The switch shows the unknown state in German or English, and confirmed lock reads refresh every ten seconds. Firmware writes still require a live state.

The browser reloaded the overview with the simulator locked, a broken statistics endpoint and a failed initial lock read. It displayed the unknown state and recovered to on. The API test also covers the first frame arriving during the GET and a subsequent change to unlocked. The packaged ARM service passed its integrity and C5 map smoke test under QEMU. The 25 rendered review boards are available under `/cache/target/ci/visual/`. The simulator reload flow also produced `/cache/target/ci/lock-review/unknown.png` and `locked.png` in the same review subdirectory. Owner visual baseline approval and confirmation on the physical device are pending.

The supervised upload replay on native musl reached 7,995,392 bytes combined steady median over 146,580 TLS connections. Headroom was 4,608 bytes (0.058%) below the unchanged 8,000,000-byte limit. The steady-window fit increased by 122,706 bytes, within the 262,144-byte allowance. The first candidate reached 8,019,968 bytes. Releasing the docked decoder worsened the median to 8,171,520 bytes, so the final build keeps the reusable decoder. Axum handlers share one application state and HTTP connections wrap one shared router. The result is close to the limit and needs the two-hour device measurement. [Memory test method](../docs/MEMORY-TESTS.md#supervised-replay-for-beta-0112)

All 33 offline gates passed across the initial run and the corrected coverage and supervised memory runs. The final workspace passed 244 Rust tests and the UI passed eleven component tests. Chromium exercised the simulator reload and accessibility checks. Coverage reached 95.64% of lines and 85.30% of branches. The mutation gate caught all 131 viable generated variants and all four session mutations. Five generated variants did not compile. The packaged supervisor and installer contain the trusted public verification key.

## Superseded night-volume candidate

The preceding unsigned ARM64 beta was 0.1.12, built from `67c1662`. Sequence 13 was reused because the earlier guard-only package was never signed or deployed. The archived copy is `/cache/target/quiet-67c1662/j15-0.1.12-beta.unsigned.tar`, SHA-256 `8cd88bc65a2f38bcf7299489b2b36fcd73cb80a9ea07291efad86d93fde37b45`. The package verification checked the embedded public key and the C5 map. Installing the new watchdog still requires replacing the supervisor. [Installation](../docs/INSTALLATION.md#installing-the-firmware-watchdog)

The schedule defaults to volume 0 from 20:00 to 08:00 local time. It saves the daytime setting across restarts and restores at least 60. The existing heartbeat handles the schedule. Watchdog reboot and update activation during the window require fresh volume confirmation and known DND state. Existing update restrictions still apply. Under QEMU, the packaged ARM service and local firmware simulator exercised daytime volume 82, scheduled volume 4, manual override 23 and restoration to 82. The heartbeat granted permission after readback and revoked it after the louder override. Owner acceptance on hardware is still needed to establish whether stored volume silences the firmware startup tone. [Operations](../docs/OPERATIONS.md) · [Acceptance](../ACCEPTANCE.md)

236 Rust tests, ten UI tests, Clippy and the offline broker cutover checks passed. The final native supervised replay made 146,580 fresh TLS connections. Service and supervisor together used 7,921,664 bytes steady median, giving 78,336 bytes (0.98%) of headroom against the unchanged 8,000,000-byte median limit. The fitted steady change was −1,239 bytes. An intermediate build exceeded the median limit at 8,118,272 bytes. The two-hour docked measurement on hardware remains pending. [Memory gate](../docs/MEMORY-TESTS.md#supervised-replay-for-beta-0112)

## Superseded guard-only candidate

Beta 0.1.12, sequence 13, addresses the 23 November outage after a zero-byte record backup. The supervisor quarantines closed empty records and independently monitors the vendor process. Home Assistant can report its absence while ordinary vacuum state is unavailable. Automatic recovery and the rolling reboot limit were exercised with a synthetic client and reboot helper. Vendor restart environment and real-device RSS, polling recovery and reboot behavior await owner acceptance. A service-only OTA cannot install this supervisor. [Installation](../docs/INSTALLATION.md#installing-the-firmware-watchdog) · [Recovery and diagnostics](../docs/OPERATIONS.md) · [Acceptance](../ACCEPTANCE.md#firmware-client-recovery-0112)

The unsigned ARM64 archive from `c0a8c0f` has SHA-256 `e5e571856a4dd8da22abeac27868353e9779e7a8b9eac4a88067da79e9ca8709`. The embedded public key and packaged component hashes were verified. Under QEMU the packaged supervisor detected a mock PID and moved an empty record, and the service delivered the C5 map. Native broker tests verified the camera PNG, OFF/event delivery with simulated firmware absent, broker reconnect and discovery rollback for both configured and derived identities. Rust workspace tests, Clippy, UI tests and the release audit passed offline.

Across 146,580 fresh TLS connections the combined steady median was 7,979,008 bytes (service 6,303,744, supervisor 1,675,264). The fitted change after warm-up was −102,619 bytes. The margin to the combined 8 MB target was 20,992 bytes in this run. The ARM device still needs the docked two-hour measurement. [Memory gate](../docs/MEMORY-TESTS.md#supervised-replay-for-beta-0112)

## Clean-record acknowledgement candidate

Beta 0.1.11 sequence 12 changes the protobuf clean-record acknowledgement to a static success document and adds the October diagnostic-file URL negotiation. The host observed two failures of the same pending record on 0.1.10. The true cloud schema and physical recovery remain open. Record success requires the vendor client to continue polling and consume the pending record. [Protocol evidence](../docs/PROTOCOL.md) · [Offline acceptance harness](../docs/VENDOR-EMULATION.md)

The unsigned archive from commit `b123242` passed the packaged ARM smoke test under QEMU. The supervisor verification key matched the repository public key. Archive SHA-256 is `a296539a4b462527275f889f18eeb823382da4c76d2e77f234fb232dec54e982`. Workspace tests, Clippy, TLS acknowledgement goldens and the 146,580-connection memory gate passed. Native service RSS measured 6.49 MB steady median and 6.74 MB peak. The vendor process was not run in the development container.

## Performance candidate after 0.1.9

The release build uses one async runtime thread and at most one background worker for map decoding and filesystem I/O. It shares the firmware TLS configuration, skips duplicate map work, retains the published map weakly, reuses bounded grid buffers and builds mimalloc with page settings for the embedded workload. The allocator defaults travel with the executable, including when the existing supervisor performs the update.

The native full-service gate replayed 146,580 complete TLS connections with a local HA broker and changing synthetic grids. This represents 58.2 hours of connections at the observed 0.7/s. Across the final two thirds the service had a 6.36 MB median RSS, a fitted increase of 16 kB and 15 open descriptors. Peak sampled RSS was 6.57 MB. A second run measured a 6.35 MB median and a fitted change of −2.6 kB. In a separate matched replay of 4,886 requests the service used 345 process ticks versus 2,363 on 0.1.8 (85.4% fewer). The physical targets are steady RSS at or below 8 MB and idle CPU at or below 0.05 core. Both need two hours of device measurements. [Memory and profiling results](../docs/MEMORY-TESTS.md)

The stripped ARM service was 3,520,824 bytes. QEMU delivered the C5 map, preserved the HA discovery and favorite lifecycle, and exercised pressure-based camera shedding. The emulator process reached 32.26 MB RSS, including translation overhead. The native broker gate verifies the camera payload at normal pressure.

All 33 offline gates passed, including ARM/QEMU, the whole-service memory regression, the firmware virtual-clock soak, HA cutover, browser tests, release audit and fuzzing. Coverage was 95.91% of lines and 86.82% of branches. Mutation testing caught 131 of 136 generated variants, five did not compile, and all four explicit session mutations were caught.

The host coordinates the candidate build from the final handover commit in a separate clean worktree. The proposed beta version is 0.1.10 with sequence 11, following the host's 0.1.9 sequence 10. Embed the trusted public key when building. The owner handles local signing and any device update. Once installed, compare firmware freshness, HA availability, upload/handshake metrics, process CPU ticks and the RSS time series with the 0.1.8 baseline. Reboot testing is deferred until separate owner approval. [Owner acceptance](../ACCEPTANCE.md)

## First installation and owner rollout

The owner installed 0.1.8 sequence 9 on 2026-11-22 at 09:15 local time. Firmware, MQTT and poll health passed. UI served on port 80. The real vendor client made 101 HTTPS connections and two MQTT/TLS sessions with no observed restart. Service RSS was 4.7–5.9 MB and supervisor RSS 1.2 MB, compared with about 83 MB for Valetudo. The owner manually repaired the boot guard and HA identity and cleared 22 duplicate entities. Reboot, two-hour CPU, clean-end upload/SIGABRT and physical update/rollback are pending. [Acceptance](../ACCEPTANCE.md)

All 31 offline gates passed on the fixes. Coverage was 96.16% of lines and 87.07% of branches. The mutation gate caught 131 of 136 generated mutations, five failed to build, and four explicit session mutations were caught. The native broker workload reached 5,840,896 bytes RSS over 60.81 seconds. An earlier run exceeded the steady RSS variation gate. Two subsequent runs passed its unchanged limit.

1. Rebuild locally with the trusted public verification key, a new version and a sequence greater than the device high-water mark (at least 10 for this installation). Check the installer, service, supervisor and UI digests, sign with the owner’s local key and verify the signed archive. [Release procedure](../docs/RELEASING.md)
2. Preserve the repaired boot hook, original Valetudo backup, working identifier and private settings. Check the installed hook with the target’s `sh -n` before updating. When docked, idle and outside DND, apply the signed local archive with `/userdata/j15/ctl update FILE CHANNEL`. Check health, existing HA entities, diagnostics and retained discovery. OTA changes the service and UI and stages the new restore script. The existing supervisor and boot hook stay installed.
3. To deploy the updated bootstrap supervisor and exercise automatic hook generation, schedule a separate owner-controlled uninstall and fresh install using the verified bundle. Back up service settings and favorites before uninstall. Compare the resulting hook mode and syntax with the saved original before a supervised reboot. Capture cold/warm startup, idle CPU and update/rollback separately.

The default installation now serves the J15 web interface from the Rust service. The owner can try it with `MQTT_TEST_HOST=127.0.0.1 just demo` with a local test broker and open `http://127.0.0.1:18080`. The demo starts a synthetic driving robot, a local broker and the service. A browser run observed the robot moving from (35, 230) to (65, 230) cm while its track grew from 7 to 13 points. All development runs used synthetic or sanitized data.

## GitHub CI and owner signing

The [CI workflow](../.github/workflows/ci.yml) has read-only jobs for pull requests and branch pushes. Fuzzing and mutation testing run on a schedule or manual trigger. The [tag workflow](../.github/workflows/release.yml) builds unsigned artifacts and links them from a draft. Only the draft metadata job has repository write permission. It has no checkout and uploads no release assets. Signatures for supervisor unit tests come from public verification vectors.

Local rehearsal of the beta tag build produced the ARM package, native host archive, manifest, checksums, notes and both CycloneDX inventories. ARM emulation and the host supervisor reported the supplied public test anchor. Mock GitHub calls exercised draft creation, draft refresh and refusal of an existing public release. The owner upload helper rejected a modified payload, wrong public key, unsigned tar and tag mismatch. All remote operations were simulated.

All 30 local CI gates passed offline, including workflow validation, fuzzing and mutation testing. The final public-vector workspace run passed 227 Rust tests. Coverage was 96.42% of lines and 87.58% of branches. The offline workflow schema, SHA-pin, permission, shell syntax and guard checks passed. `actionlint` was unavailable. The file-key signer was tested with disposable local keys. The PKCS#11 option preserves the supervisor's raw Ed25519 format. The missing-provider failure produced no signed file. Hardware-token success and a first hosted workflow run remain owner acceptance items.

Before enabling Actions, verify CODEOWNERS write access, require CI and code-owner review on the default branch, restrict release tags, configure the protected `release-draft` environment and set the **public** verification key and release sequence variables. The owner signs on a local machine, uploads only the verified signed archive and publishes manually. [Settings and owner procedure](../docs/RELEASING.md)

## Public README and simulator screenshots

The English [README](../README.md) shows the 0.1.6 beta, its measured resource use and the outstanding hardware checks. Its static heading is generated from PROJECT_NAME with `just readme-title`. Benchmark rows cite the existing release measurements.

The seven new PNGs in `docs/images/` were captured with Chromium 143.0.7499.0 against the running Rust service and driving simulator. The tablet hero is `driving.png` (1024 × 720). The six phone captures are `idle.png`, `controls.png`, `rooms.png`, `zones.png`, `favorites.png` and `settings.png` (390 × 844). All show synthetic rooms and state. Each file was visually reviewed and registered in [the image digest list](../docs/reviewed-images.json). The largest is 97,225 bytes. Offline Markdown rendering verified the image paths, descriptions, internal links and section anchors. A browser layout check showed the six gallery images in two rows on desktop and one per row on a phone.

## Local release candidate

The public source snapshot contains one Git commit and has no configured remote. Its release version is 0.1.6 beta, sequence 7. Only the exported tree is intended for distribution. The development repository and previous build outputs are private.

Apache-2.0 is confirmed. PROJECT_NAME holds the single project-name placeholder. A separate setting controls the robot display name in German and English. The UI stores the name locally through the service. The example Home Assistant discovery identity and floor plan are synthetic. The export includes license texts, dependency inventory tooling and the sanitized device observations. The build emits separate CycloneDX inventories for 157 ARM Rust workspace and dependency packages and 37 production npm packages.

Use `just ci` inside the export with the pinned local reference inputs and populated caches. Run `just release-audit` with the owner's external private denylist, followed by the history audit. The built-in checks also run in CI. An offline rehearsal used a limited list of previously identified terms. Verification with the complete owner-held list is outstanding. The export and signing commands are in the [release procedure](../docs/RELEASING.md).

Build the unsigned archive with `just release` and verify it with `scripts/package-smoke.sh`. The manifest covers the ARM service, supervisor, installer and UI archive. The build output and the signing key stay outside the public source repository. [Installation, signing and recovery](../docs/INSTALLATION.md)

## Verified local snapshot, 2026-11-21

The tested one-commit export is `80a0e54d8b5c15e8cbf973eee6af73fa83e2d60b`, generated from development revision `3beac13`. Its 359 tracked files passed the tree and history checks with the limited external list. After moving generated build files out of the export, the history check and full Git object verification passed again. Negative controls rejected a private test string and an unreachable object. The owner-held denylist remains a separate release check.

All 29 offline CI gates passed inside this export. The run included 227 Rust tests, nine UI component tests, 25 browser review boards, Home Assistant cutover and rollback, and 21 virtual days of firmware traffic. Playwright verified that an edited display name survived a reload. Coverage reached 96.40% of lines and 87.58% of branches. Both fuzz parsers completed 20,000 inputs each. The mutation tests caught 131 variants, five did not compile and the four additional session checks all caught their changes.

The unsigned `j15-0.1.6-beta.unsigned.tar` from this export is 5,396,480 bytes. SHA-256 is `f9c736c9b3402458691acc7d7d79668cb8a9fe2c375b2117e4b428241a2ba029`. The package test verified all four manifest payloads and served the packaged UI with the ARM service under QEMU. Native service peak RSS was 5,435,392 bytes over 60.56 seconds. Five SSE browsers during synthetic cleaning used 6,193,152 bytes. Initial gzip JS and CSS totaled 69,750 bytes. The installed interface used 551,882 bytes and the throttled tablet median was 596 ms. These are offline simulator measurements. Signing, device acceptance and publication are pending.

## Evidence and limits

- The November host route replay covers 1,323 map-part uploads, the named map lists, cruise points, health, events and 20 negotiated PUTs. The map renderer keeps no-mop and no-go areas distinct. Opaque file and event bodies are drained in bounded chunks. February's part/get reply, the absence of an NTP listener, mDNS on port 5353 and the SSDP exception are documented against the upstream code. [Protocol and source comparison](../docs/PROTOCOL.md)
- Whole-home, room, zone and favorite starts now expose the available mode, fan, water and route values. Passes follow each target capability. Temporary starts save the previous settings to a synchronized recovery record and restore them on completion, stop, error or the first fresh firmware session after a service restart. Room command bytes include the selected presets. Favorites retain their options for UI and HA launches. Saving defaults retains the settings and stores room/zone iteration defaults. The one-time quick route is excluded from permanent defaults. Pause resumes the existing job. End issues work command 7 and offers a new start or return to dock. [Job API and recovery contract](08-interface-freeze/contract.md)
- The installed system runs firmware V6.65.529 and Valetudo 2026.02.0. Captures C1–C13 cover the capability list, settings, HA discovery, map delivery, command and dock transitions, and a water-tank fault. C5 established zlib JSON and 720 × 480 PNG delivery at QoS 0 and segment replay on subscription. It supplied no physical map geometry or per-message timing. C12 recorded 34 changed and restored settings. The version comparison, row-level evidence and outstanding checks are documented in the [compatibility note](../docs/J15-COMPATIBILITY.md), [parity matrix](PARITY.md) and [device acceptance](../ACCEPTANCE.md).
- The host observed two vendor-client aborts in MapService::_cleanRecordUpload followed by automatic restart and reconnection. Both Valetudo tags implement JSON/protobuf work-history responses, an upload-URL negotiation and the subsequent PUT. Rust now supports that negotiation. No captured request identifies which exchange preceded either crash. A simulator scenario exercises abort, restart and reconnect. Bounded redacted unknown-request history and read-only crash diagnostics support physical acceptance. [Endpoint evidence](../docs/PROTOCOL.md)
- Synthetic rooms, obstacles, carpets, jobs, station cycles, map growth and faults drive the same service used for acceptance. Replay distinguishes observed transitions from assumed movement and geometry. Both upstream versions exercised the simulator. An isolated Mosquitto cutover ran February Valetudo → Rust → February Valetudo, verified the 23 captured discovery records and retained last wills, and removed two Rust-only discovery records on rollback.
- The new offline UI provides a Canvas map, room/zone/favorite flows, capability-driven settings, timers, events and diagnostics, with German and English resources. Chromium exercised the real service, map and SSE flows on phone and tablet profiles, accessibility checks and recovery from stale data. All 25 boards rendered under pinned Chromium 143.0.7499.0. The design references were regenerated offline with an invented floor plan for the public snapshot. The cliff-sensor confirmation now requires the acknowledgement shown in board 14. Boards 24–25 are new review candidates for job options and start-card chips. Owner approval of per-board baselines remains open. The review shows originals, browser captures and the regression tolerance for each board. [Design boards](../design/README.md)
- The parity matrix records explicit exceptions including SSDP/Windows browsing and destructive configuration reset. The capture privacy review documents limits on historical Git revisions. [Parity](PARITY.md) · [Privacy review](../fixtures/captures/PRIVACY.md)

## Verification and budgets

For the preceding 0.1.5 beta, all 27 gates in `just ci` passed offline using cached dependencies and the local RustSec database. The workspace passed 227 Rust tests, including 54 named parity contracts and simulator cases for setting restoration. Nine UI component tests passed. Playwright selected a temporary option, ended the job, observed the restored value, and opened the next start sheet. Rust coverage reached 96.42% of lines and 87.71% of branches. Both fuzz targets completed 20,000 runs. The mutation suite caught 131 variants, 5 could not compile, and all four additional session mutations were caught. [CI entry point](../scripts/ci.sh)

The following measurements are from the scoped-options beta (0.1.5).

| Measurement | Result | Gate or environment |
| --- | ---: | --- |
| Packaged static ARM64 service / supervisor | 3,240,360 / 1,556,904 bytes | ≤8,000,000 each |
| Native service peak RSS | 5,545,984 bytes over 60.31 s | ≤25,000,000, broker, TLS, commands and maps |
| Native supervisor peak RSS | 1,818,624 bytes | ≤2,000,000, 119 samples |
| First successful firmware poll | 0.1444 s native, 0.1695 s packaged under QEMU | ≤5 s |
| 21 virtual days | 4,571,136 bytes peak, 69,632 bytes steady range | 504 samples, ≤1,000,000-byte steady range |
| Five SSE browsers | 6,664,192 bytes docked, 6,803,456 bytes driving | Native synthetic workloads |
| CPU seconds per minute | 0.075 docked, 0.224 docked with five SSE clients, 0.224 driving with five | Host measurements, physical target ≤0.05 core idle |
| Initial JS+CSS gzip / total installed UI | 69,693 / 538,126 bytes | ≤180 KiB / ≤2 MiB |
| Cold tablet interactivity | 492 ms median, five loads 475–677 ms | ≤2.5 s throttled Chromium |

The 21-day run processed 1,814,750 polls, 164,948 map uploads and 420 commands. Deterministic scenario work counts are gated separately from host CPU time. The packaged QEMU run reached the memory-shedding threshold and exercised its retry response. The native broker run verified full camera PNG output. The November host idle sample measured upstream Valetudo at 0.98 core over 95 minutes. The first installation supplied the short RSS observation above. Sustained CPU/RSS, Wi-Fi and tablet measurements remain open. [Measurement procedure](../docs/MEMORY-TESTS.md)

## Owner steps

1. Choose the final project name in PROJECT_NAME and check the export against the complete private denylist. Decide whether and when to publish after hardware acceptance. Apache-2.0 is confirmed.
2. Review the 25 rendered boards and approve or request changes to individual baselines.
3. For private vendor emulation, authorize staging the required libraries and test trust outside the repository. C14 identified the executable and AArch64 glibc 2.29 dependencies. The preflight requires bubblewrap and user namespaces. This container lacks those prerequisites. Vendor TLS and the crash hypothesis remain open. [Private harness and evidence queue](BLOCKED.md)
4. Use the owner’s trust key to build and sign a hardware candidate. Run the two-hour docked CPU/RSS check, dashboard continuity, local UI/Wi-Fi checks and reversible install/update on the J15. A physical cleaning run needs separate owner approval. Publish after acceptance. [Acceptance checklist](../ACCEPTANCE.md) · [Signing and installation](../docs/INSTALLATION.md)

## Offline emulation handover

The public ARM64 stub exercises docked, start, end, silence and peer restart with synthetic messages. The private client run is pending a staged root, isolated host and sufficient IPC evidence. Record real client TLS rejection, fresh poll after cloud restart and any observed upload sequence separately from stub results. [Commands, conditions and evidence](../docs/VENDOR-EMULATION.md)

All 31 local CI gates passed offline, including the ARM stub gate. The standalone route replay emitted 20 ordered URL/PUT pairs. The release audit passed with the locally available term list. No real vendor client or physical robot participated.

### Staged-client follow-up

The private root was assembled inside the existing private staging directory with synthetic configuration and trust. Static ELF checks passed. The observer now connects to the guest on 12109 and listens on 12108, 12127 and 12128. An ARM fixture verified the reversed connection and a synthetic greeting. No vendor process ran: the container denies the namespace preflight, has no bubblewrap and has no system QEMU executable for a NIC-free VM. The first real application message, license behavior, cloud sessions and upload outcome remain unknown.
