# Installation, release updates and rollback

The release contains the J15 service, supervisor, installer and offline J15 UI. Run the installer from a trusted checkout on the owner's computer. The host uses SSH, Python 3.11+, tar and OpenSSL 3. Target-side shell operations use BusyBox ash. The installer recognizes firmware V6.65.529 and preserves the existing Valetudo binary, config and AI model files.

## Install or restore

Supply the offline signed tar and the owner's trusted Ed25519 public key. A release installer built with the owner public key reads the adjacent signed file named `j15-stable.tar` or `j15-beta.tar`. When invoked from a trusted source checkout, an adjacent `release-public.pem` supplies the trust anchor. With those files the command is `./install.sh ROBOT`. For other paths, set `J15_RELEASE_BUNDLE` and `J15_RELEASE_PUBLIC_KEY_FILE` in the host environment.

```sh
./install.sh --dry-run ROBOT
./install.sh --bundle ./j15-stable.tar --public-key ./owner-public.pem ROBOT
./install.sh --uninstall ROBOT
```

An HTTPS URL also works as the bundle. For unattended updates, set `J15_RELEASE_FEED` to the stable signed tar URL, or use the installing URL as the feed. For an offline install without a feed the owner can apply signed files with ctl. Set `J15_RELEASE_CHANNEL=beta` to select beta. Robot HTTPS uses rustls and certificates from `/etc/ssl/cacert.pem`. Device TLS and vendor reconnect after replacing Valetudo require the owner acceptance run.

On a fresh rooted J15 with existing local firmware cloud redirection and no Valetudo config, pass `--config /path/to/owner-config.json` with the existing broker credentials. A robot already running Valetudo uses its on-device config automatically.

The installer backs up postboot, Valetudo and the original config in a mode-0700 timestamped directory under `/userdata`. It copies config to `/userdata/j15/config.json` with mode 0600. Exact matching of the old startup line preserves other postboot commands. A successful fresh firmware poll and MQTT connection accept the new installation. A failed first activation restores the hook and restarts the original Valetudo. After power loss before acceptance, the boot hook starts the original binary. Re-running the installer recovers the interrupted installation. Uninstall keeps the backup.

## Release production

Obtain the owner's **public** verification key before building the production supervisor. Withheld production keys leave development builds unable to accept releases. The release sequence must increase across stable and beta and survive rollback. `version` is the human-readable package version.

```sh
J15_RELEASE_PUBLIC_KEY_HEX=$(openssl pkey -pubin -in owner-public.pem -outform DER | tail -c 32 | od -An -tx1 | tr -d ' \n')
export J15_RELEASE_PUBLIC_KEY_HEX
just ui
RELEASE_SEQUENCE=8 RELEASE_VERSION=0.1.6 RELEASE_CHANNEL=stable just release
```

The default development artifact is the unsigned 0.1.6 beta at sequence 7. The stable example above uses sequence 8. For subsequent releases choose a sequence above the highest already accepted on the device. The unsigned tar and its staging directory go into the release directory. On the owner's signing machine, inspect the staged files and manifest and produce the signed asset. The private key stays on that machine.

```sh
scripts/sign-release.sh /path/to/j15-0.1.6-stable /path/to/owner-ed25519.pem j15-stable.tar
```

The first tar members are the JSON manifest and its raw Ed25519 signature. Each binary, the installer and the UI archive have a SHA-256 digest in the signed manifest. The host verifies before connecting for installation, then compares the shipped supervisor's compiled key with the trusted key. Automatic service updates check every six hours while live, stream into a private staging directory, and verify channel, sequence and checksums before activation. UI assets move with the service. Protocol 1 also verifies and trials a changed supervisor. Identical supervisor bytes leave the monitor running.

For GitHub build artifacts, local hardware-token signing and verified upload to a draft, follow the [owner release procedure](RELEASING.md#from-tag-to-signed-release).

## On-device controls

```sh
/userdata/j15/ctl status
/userdata/j15/ctl doctor
/userdata/j15/ctl update /userdata/release.tar stable
/userdata/j15/ctl rollback
```

Status returns JSON with sequence, version, health, availability of a verified newer release, wall-clock time, and process/system memory samples. Doctor adds free disk space and tests the configured HTTPS endpoint using the device CA bundle. A null HTTPS result means no HTTPS feed was configured. Restore a manually rolled-back service by installing a new, higher release sequence.

The service writes `J15_HEALTH_FILE` (default `/tmp/j15-health.json`) atomically at least every ten seconds. Its boolean fields are `firmware`, `mqtt`, `poll`, `idle`, `docked`, and `dnd`. Future or older-than-30-second observations cannot authorize an update. Updating also requires the robot to be idle and docked outside DND. A signed candidate must demonstrate fresh firmware, broker and polling health within 300 seconds. The supervisor remembers the highest activated sequence even after rollback. Memory samples rotate between two roughly 64 KiB logs, sampled once per five minutes. Samples include available memory and the five largest processes with RSS, PID and bounded process name. Lifecycle diagnostics rotate between two 32 KiB logs beside the health file.

## Local verification

Run `busybox sh crates/supervisor/tests/installer.sh` for preflight, repeat installation, rejected startup and restore on a disposable filesystem. Run `busybox sh crates/supervisor/tests/release.sh` for signer and host bootstrap checks with a mock SSH client. Run `crates/supervisor/tests/upgrade.sh` for signed test releases with the native supervisor, a simulated service, live process checks, activation, rollback and uninstall. The upgrade test creates its own temporary signing key and uses a separate native build directory.

The connectivity settings pages update the private configuration in `/userdata/j15/config.json`. Changes to MQTT, Basic auth, or network advertisement restart the service in the same process. Firmware and MQTT clients reconnect. Blank passwords retain an existing enabled HTTP Basic password. MQTT credentials and client key material round-trip using the original UI's redaction marker. The in-memory service log retains the most recent 128 diagnostic lines.

The updater page maps its `github` setting to the signed stable feed and `github_nightly` to beta. To enable switching channels, the owner can add a `sources` object to `/userdata/j15/feed.json` with `stable` and `beta` HTTPS archive URLs. A missing destination feed returns HTTP 409. The supervisor reads the chosen feed on its next scheduled check and verifies the release signature and channel.

The version and commit shown by the packaged UI come from the release build. The UI shows signed update availability and the selected provider. Installation, explicit activation and rollback use the supervisor controls above. An offline bundle can receive a subsequent signed file through `ctl update`. Hardware acceptance covers the actual device CA store and reachable feed.

The default demo and release use the J15 UI built by `just ui`. The host demo opens at http://127.0.0.1:18080 after `MQTT_TEST_HOST=127.0.0.1 just demo` with a local test broker. While the host demo is running, use `cd ui && npm ci && npm run dev` inside the container for live UI development at http://127.0.0.1:5173. Its API proxy targets port 18081 (set J15_HTTP_BIND=127.0.0.1:18081 for this workflow). Use `just legacy-ui` to build the optional standalone `valetudo-ui-fallback-2026.10.0.tar.gz` and its unpacked directory, then set `J15_UI_DIR` to the resulting valetudo-ui directory for a fallback demo or separately packaged release. Select a fresh sequence for each signed package.

The installer persists the effective MQTT identifier in the private migrated config. An empty setting uses Valetudo’s Linux interface ordering, MAC filtering, UUIDv5 and zoo-ids 2.0.7. If no usable interface exists, set the original identifier explicitly. During normal service startup an unresolved identity disables MQTT publication and appears in `/api/v2/mqtt/status`.

The service keeps its previous MQTT publishing configuration in a private mode-0600 journal. After an identifier change it removes the previous identifier’s static discovery topics, update discovery and owned favorite buttons using acknowledged retained empty messages. Cleanup retries before publication under the new identity. Keep the previous broker reachable with valid credentials during a rename. On upgrades from versions predating the journal, check any previously mispublished identity against the owner's broker inventory before manually removing its retained discovery.

## Installing the firmware watchdog

Beta 0.1.12 sequence 13 includes a new supervisor. A service-only OTA leaves the installed supervisor executable in place. An absent `vendorGuard` after such an update means the watchdog has yet to be installed.

The owner reports the installed pair as service 0.1.12 sequence 13 and supervisor 0.1.11. That supervisor cannot hand over to another monitor and rejects the new manifest field. Use the one-time bootstrap below during a docked, idle maintenance window. It needs the 0.1.12 service heartbeat for quiet-volume authorization. Save a private backup of the installation and note the current sequence and high-water value before maintenance.

### One-time bootstrap from supervisor 0.1.11

On the owner's workstation, use a trusted checkout of this release, the owner-signed sequence 14 archive and the already trusted public key. Keep the verified local archive in a private directory through the copy. The example uses a user-selected device address and assumes ordinary root SSH access.

```sh
set -eu
robot=ROBOT_ADDRESS
work=$(mktemp -d)
cp /path/to/owner-signed-0.1.13.tar "$work/release.tar"
sh install.sh --verify-bundle "$work/release.tar" release-public.pem 0.1.13 beta
tar -xOf "$work/release.tar" manifest.json > "$work/manifest.json"
digest=$(python3 -c 'import json,sys; m=json.load(open(sys.argv[1])); assert m["sequence"]==14 and m["supervisor_protocol"]==1; print(m["supervisor_sha256"])' "$work/manifest.json")
tar -xOf "$work/release.tar" supervisor > "$work/supervisor"
stage=$(ssh "root@$robot" 'umask 077; mktemp -d /userdata/.j15-bootstrap-XXXXXX')
scp "$work/release.tar" "$work/supervisor" scripts/bootstrap-supervisor.sh "root@$robot:$stage/"
ssh "root@$robot" "chmod 700 '$stage/supervisor'; sh '$stage/bootstrap-supervisor.sh' '$stage/supervisor' '$digest' 14"
ssh "root@$robot" "/userdata/j15/ctl update '$stage/release.tar' beta"
```

The helper checks the staged digest, verification key, sequence, live service and quiet authorization. Under the update lock it stops the process identified by the installed supervisor inode, PID and start ticks. The staged monitor starts the **existing sequence 13 service**, confirms the vendor guard and live heartbeat, preserves the old binary as `supervisor.previous`, then atomically replaces the boot executable. The service reconnects during this handover. The bootstrap leaves the release ledger and boot hook in place. A failed trial restarts the previous monitor. Power loss before the final rename boots the old monitor, and power loss after the rename boots the tested one. The final `ctl update` verifies the signed archive again and upgrades the service and UI to 14. If the connection drops, inspect `ctl protocol`, `ctl status` and the ledger before repeating either step.

Once `ctl status` shows sequence 14, `pending:false` and live firmware/MQTT/poll, confirm a fresh `vendorGuard.present` in firmware diagnostics and the existing HA identity. Remove the private staging directory after acceptance. Keep the installation backup and `supervisor.previous`. Subsequent versions use the ordinary signed `ctl update FILE CHANNEL` command. [Rollback and manual recovery](OPERATIONS.md#supervisor-probation-and-recovery)
