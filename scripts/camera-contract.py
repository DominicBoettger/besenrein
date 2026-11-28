"""Run the pinned camera decompressor and its actual Hypfer image renderer."""
import asyncio
from importlib.metadata import version
import io
import logging
from pathlib import Path
import subprocess
import sys
import types

from PIL import Image
from valetudo_map_parser.config.colors import ColorsManagement
from valetudo_map_parser.config.shared import CameraSharedManager
from valetudo_map_parser.hypfer_handler import HypferMapImageHandler


def load_camera(root):
    expected = "26531196de60728c4d00cf211ceccc6469cff7fa"
    assert subprocess.check_output(["git", "-C", root, "rev-parse", "HEAD"], text=True).strip() == expected
    assert version("valetudo-map-parser") == "0.3.5"
    package = "custom_components.mqtt_vacuum_camera"
    # The standalone test supplies HA's logger and imports the consumer modules from disk.
    for name in ["custom_components", package, package + ".utils", package + ".utils.connection"]:
        module = types.ModuleType(name)
        module.__path__ = [str(root.joinpath(*name.split(".")))]
        sys.modules[name] = module
    constants = types.ModuleType(package + ".const")
    constants.LOGGER = logging.getLogger("camera")
    sys.modules[constants.__name__] = constants
    from custom_components.mqtt_vacuum_camera.utils.connection.decompress import DecompressionManager
    return DecompressionManager("source-derived")


async def main():
    consumer = load_camera(Path(sys.argv[1]))
    try:
        data = await consumer.decompress(Path(sys.argv[2]).read_bytes(), "Hypfer")
        assert data["metaData"]["version"] == 2
        manager = CameraSharedManager("source-derived")
        manager.update_shared_data({"def_context_type": "jpeg"})
        shared = manager.get_instance()
        ColorsManagement(shared).set_initial_colours({})
        renderer = HypferMapImageHandler(shared)
        image, attrs = await renderer.async_get_image(data, bytes_format=True)
        assert image is not None and attrs, "Camera failed to render a new map"
        if isinstance(image, bytes):
            image = Image.open(io.BytesIO(image))
        assert image.width > 0 and image.height > 0
        print(f"Rendered {image.width} x {image.height} map using parser {version('valetudo-map-parser')}")
    finally:
        await consumer._thread_pool.shutdown_instance()


if __name__ == "__main__":
    asyncio.run(main())
