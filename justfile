set shell := ["bash", "-eu", "-o", "pipefail", "-c"]

ci:
    scripts/ci.sh

demo:
    scripts/demo.sh

ui:
    scripts/build-ui.sh "${CARGO_TARGET_DIR:-target}/j15-ui"

legacy-ui:
    scripts/build-legacy-ui.sh "${CARGO_TARGET_DIR:-target}/valetudo-ui"
    tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner -czf "${CARGO_TARGET_DIR:-target}/valetudo-ui-fallback-2026.10.0.tar.gz" -C "${CARGO_TARGET_DIR:-target}/valetudo-ui" .

release: ui
    J15_BUILD_COMMIT="$(git rev-parse HEAD)" J15_BUILD_VERSION="${RELEASE_VERSION:-0.1.6}" cargo zigbuild --locked --release --target aarch64-unknown-linux-musl -p besenrein-service -p besenrein-supervisor
    J15_UI_DIR="${J15_UI_DIR:-${CARGO_TARGET_DIR:-target}/j15-ui}" scripts/package-release.sh "${RELEASE_SEQUENCE:-7}" "${RELEASE_VERSION:-0.1.6}" "${RELEASE_CHANNEL:-beta}" "${CARGO_TARGET_DIR:-target}/aarch64-unknown-linux-musl/release/besenrein-service" "${CARGO_TARGET_DIR:-target}/aarch64-unknown-linux-musl/release/besenrein-supervisor" "${RELEASE_DIR:-${CARGO_TARGET_DIR:-target}/releases}"

release-audit:
    python3 scripts/release-audit.py --builtin

sbom:
    python3 scripts/sbom.py "${CARGO_TARGET_DIR:-target}/public-inventory"

# GitHub renders a static heading. PROJECT_NAME is its editable source.
readme-title:
    python3 -c 'from pathlib import Path; p=Path("README.md"); p.write_text("# " + Path("PROJECT_NAME").read_text().strip() + "\n" + p.read_text().split("\n", 1)[1])'
