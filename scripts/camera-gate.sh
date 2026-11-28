#!/bin/sh
set -eu
base=${CARGO_TARGET_DIR:-$PWD/target}
reference=${CAMERA_REFERENCE:-$base/camera-reference}
if [ ! -d "$reference/.git" ]; then
    [ "${CARGO_NET_OFFLINE:-false}" != true ] || { echo "Offline checkout missing: $reference" >&2; exit 1; }
    git clone --quiet --branch 2026.10.0 --depth 1 https://github.com/sca075/mqtt_vacuum_camera "$reference"
fi
python=${CAMERA_PYTHON:-$base/camera-python/bin/python}
if [ ! -x "$python" ]; then
    [ "${CARGO_NET_OFFLINE:-false}" != true ] || { echo "Offline camera interpreter missing" >&2; exit 1; }
    python3 -m venv --without-pip "$base/camera-tools"
    python3 -m pip --python "$base/camera-tools/bin/python" install uv
    "$base/camera-tools/bin/uv" venv --python 3.14 "$base/camera-python"
    "$base/camera-tools/bin/uv" pip install --python "$python" 'valetudo_map_parser==0.3.5' isal
fi
exec "$python" scripts/camera-contract.py "$reference" "$1"
