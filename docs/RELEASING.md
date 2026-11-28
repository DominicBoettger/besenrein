# Preparing a local public snapshot

The display project name is defined once in the root PROJECT_NAME file. Change this file before building to set the browser title. Run `just readme-title` to refresh the public README heading from it. Crate and protocol identifiers are stable implementation names. The robot's personal display name is a separate preference under Settings. Its neutral fallback is localized and it can be cleared. Apache-2.0 is confirmed for the project.

## Prepare the offline environment

Use a populated Cargo registry, npm cache, local RustSec advisory database, the supported Rust toolchains with musl targets, QEMU, Mosquitto and the pinned reference checkouts. Set CARGO_TARGET_DIR to an absolute build directory. J15_DIFFERENTIAL_REFERENCE locates the October Valetudo checkout outside the export, J15_INSTALLED_REFERENCE the February checkout. The camera integration uses CAMERA_REFERENCE and CAMERA_PYTHON, or its prepared cache under CARGO_TARGET_DIR. [Pinned source revisions](UPSTREAM.md)

```sh
export CARGO_NET_OFFLINE=true npm_config_offline=true
just ci
just sbom
```

The npm SBOM is matched against every locked production package, including runtime peers. The UI packaging gate validates the license and collects notices for every locked production package. The license gate checks the Rust graph. The two CycloneDX documents go under public-inventory in the build output. The ordinary CI audit uses public patterns and reviewed binary digests. If a private list is configured it also checks those terms.

## Export and verify

PRIVATE_DENYLIST names a UTF-8 file outside the working tree containing one literal per line. Blank lines and lines beginning with a hash are ignored. Include private names and aliases, broker identities, room labels, network addresses, device fragments, key paths and account identifiers. Matching is case-insensitive. No matched value is printed.

```sh
export PRIVATE_DENYLIST=/absolute/private/location/denylist
just release-audit
scripts/export-public.sh /absolute/new/directory
cd /absolute/new/directory
just release-audit
python3 scripts/release-audit.py --history
just ci
```

The exporter reads HEAD, creates a new Git repository and one neutral commit, verifies all stored Git objects and refuses an existing destination. The history audit also rejects ignored build output. Run it on the pristine export before building or on a fresh export. It excludes private planning, reference clones, live intake, development containers and relay tools. It has no remote and performs no push. The source repository's historical revisions remain private. Ship only the audited export. A successful scan covers the configured checks and private terms. It cannot establish that a previously unknown identifier is harmless.

Review binary asset provenance before changing docs/reviewed-images.json. The review set comprises the real simulator UI captures in docs/images, the generated design PNGs, the upstream-compatible map carrier and the source-derived frame fuzz seeds. The export rejects other binary assets. Do not add firmware, shared libraries, private TLS material, real map images or raw capture logs.

## Owner decisions

Choose the final project name, review the private denylist and candidate, and perform physical acceptance. The offline signing key stays with the owner. Sign only the intended build and decide separately whether and where to publish. [Signing procedure](INSTALLATION.md)

## Hosted checks

Pushes to branches and pull requests run the read-only guard, Rust formatting, clippy, workspace tests, pinned upstream comparisons, coverage, Chromium flows and visual checks, dependency audits and both SBOMs. The Monday schedule and manual CI trigger also run fuzzing and mutation tests. Hosted jobs use disposable GitHub runners. Fork pull requests receive read-only access. The npm and Cargo registry caches contain dependencies. Release builds do not restore these CI caches.

`just release-audit` always checks the built-in patterns and reviewed binary digests. Setting `PRIVATE_DENYLIST` adds the owner's terms. The history audit and export still require the external list. Hosted supervisor tests verify five precomputed manifest signatures with a public test key. The owner signing and installer-upgrade shell tests run only in the local suite. Simulator TLS identities are disposable and unrelated to release signing. The guard rejects signing-key material throughout the tracked tree and calls to the owner signer outside the documented local procedure and its two disposable-key test scripts. Code review remains necessary for indirect execution and workflow changes.

## Before enabling GitHub Actions

1. Verify that the owner listed in `.github/CODEOWNERS` has write access. Protect the default branch, require pull requests, passing **CI / guard** and **CI / checks** (select their actual names in the settings), code-owner review and approval after the last change. Restrict bypass, deletion and force pushes.
2. Protect tags matching `v*`. Restrict creation to release maintainers and prohibit moving or deleting tags. Tag a reviewed commit that passed CI. Use `vX.Y.Z` for stable or `vX.Y.Z-beta.N` for beta. The workspace version and channel-specific changelog heading must match. The beta heading may be either `X.Y.Z beta` or the exact version.
3. Create the **release-draft** environment with required owner review, prevent self-review where supported, and restrict it to protected release tags. Use read-only default workflow permissions, disallow fork write tokens and fork secrets, require approval for external contributors and limit permitted actions to the reviewed, SHA-pinned actions. Review automated dependency updates.
4. Set two ordinary repository variables. `J15_RELEASE_PUBLIC_KEY_HEX` contains the **public** Ed25519 verification key (64 lowercase hex characters). `RELEASE_SEQUENCE` is a positive number above every sequence previously accepted, across channels. Record the allocation before tagging. Use the same public key and sequence when retrying that tag. Keep the private key and token PIN exclusively on the owner's machine.

## From tag to signed release

The tag builder produces an unsigned ARM64 package, the manifest, native Linux x86-64 binaries, release notes, checksums and two CycloneDX inventories. These files are a workflow artifact with 14-day retention. A separate job with write permission creates or refreshes a **draft** and adds a link to the artifact. Its only release writes are creation with the draft flag and editing draft notes. It attaches no files. A rerun against a published tag fails.

1. From the draft, follow the artifact link. Check the repository, tag, commit and workflow run against the reviewed source. Download and unzip the artifact into a fresh local directory. Run `sha256sum --check SHA256SUMS` there. Inspect the standalone manifest (version, channel, sequence and four digests) and compare it with the copy inside the unsigned tar. Checksums from the same run establish transport integrity. Trust in the build also depends on the reviewed source and runner.
2. On the owner workstation, use the signer from the trusted checkout. This beta example assumes the downloaded files are in the working directory. The signer accepts the package directly, snapshots its bounded regular members, checks all four digests and checks the installer's public verification key. The signature covers the exact manifest bytes.

   ```sh
   cmp manifest.json <(tar -xOf j15-0.1.6-beta.1-beta.unsigned.tar manifest.json)
   scripts/sign-release.sh j15-0.1.6-beta.1-beta.unsigned.tar /private/owner-ed25519.pem j15-beta.tar
   ```

   Run the comparison in Bash. Point the script path at the trusted checkout when using a separate download directory. For stable use `j15-stable.tar`. Keep the signed file until the release is complete.
3. When ready to attach the signed package, run the owner-only helper. It verifies the raw Ed25519 signature, channel, tag version, sequence range and all four payload digests against the trusted **public** key before asking GitHub for the draft. It uploads the same verified bytes and leaves publication to the owner.

   ```sh
   scripts/publish-signed.sh OWNER/REPO v0.1.6-beta.1 ./j15-beta.tar /private/owner-public.pem
   ```

4. Inspect the draft and its assets. Only the verified signed package should be attached as an installable tar. Remove the time-limited artifact link from the public notes if desired. After hardware acceptance, publish manually in GitHub. Serialize attachment and publication so another maintainer cannot publish during the upload. The helper refuses an existing asset of the same name through GitHub's default no-overwrite behavior.

## Hardware-backed Ed25519

The supervisor verifies a 64-byte **pure Ed25519** signature over the unmodified manifest. The token path uses the same format as the file-key path. A candidate device is a YubiKey 5 Series with **firmware 5.7 or later** and PIV Ed25519 support. Check the exact model and policy, particularly FIPS variants. Use an Ed25519 key generated on the token, a separately trusted PEM public key, a working PC/SC connection, a PIV PKCS#11 module exposing pure EdDSA signing, OpenSSL 3 and an OpenSSL PKCS#11 provider loadable as `pkcs11`. For a YubiKey PIV setup, run the PC/SC daemon and configure the provider to load Yubico's YKCS11 module. Use `ykman info` to check model and firmware, `ykman piv info` to inspect the PIV application and `pkcs11-tool --module /path/to/libykcs11.so --list-mechanisms` to check for EdDSA. A provider mapping for the selected key and non-prehashed one-shot signing must work end to end.

```sh
openssl list -providers -provider default -provider pkcs11
scripts/sign-release.sh --pkcs11 'pkcs11:object=release;type=private' /private/owner-public.pem ./j15-0.1.6-beta.1-beta.unsigned.tar j15-beta.tar
```

Use the actual non-secret URI for the provisioned key. Enter a PIN through the provider's interactive prompt and confirm touch on the token if configured. The signer never requests export of the private key. It verifies the result with the separate public key before producing the tar. A token-generated key has a different public key from an existing file key. Existing installations require a separately trusted key migration before accepting it.

The local environment provided OpenSSL 3.0.22 and its built-in Ed25519 provider. A missing PKCS#11 provider was tested and left no output archive. It had no token, PC/SC module or OpenSSL PKCS#11 provider. The exact working YKCS11/provider versions, PIN/touch handling and successful hardware signature require an owner-side test with a disposable token key first. Standard OpenPGP detached signatures contain packet framing and sign OpenPGP-specific data. Removing the packet header does not yield the required manifest signature. For an offline acceptance check, build a throwaway package with the token’s public key, sign it using the URI, then run `install.sh --verify-bundle SIGNED_TAR PUBLIC_PEM VERSION CHANNEL` from a trusted checkout. This check uses neither SSH nor GitHub. The PIV option preserves the installed verifier format.

## Offline validation and remaining acceptance

The workflow schema and policy check uses the YAML parser from the UI lockfile. With UI dependencies installed, run `node scripts/check-workflows.mjs` and, where available, `actionlint`. Local tests exercise the packager, OpenSSL signer and uploader with disposable keys and a mock GitHub CLI. Hosted runner provisioning, GitHub token scopes, environment approvals, tag rules, artifact download permissions and actual draft creation/upload need a first controlled GitHub run. Workflow definitions do not configure these repository settings themselves.
