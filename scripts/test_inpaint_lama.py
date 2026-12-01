import hashlib
import io
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import tempfile
import time
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import inpaint_lama as lama


class Response(io.BytesIO):
    headers = {}


class LamaModelTests(unittest.TestCase):
    def test_same_size_bad_digest_does_not_replace_existing_cache(self):
        spec = {
            **lama.MODEL_PINS[0],
            "bytes": 4,
            "sha256": hashlib.sha256(b"good").hexdigest(),
        }
        opener = Mock()
        with tempfile.TemporaryDirectory() as directory, patch.object(
            lama.urllib.request, "build_opener", return_value=opener
        ):
            target = Path(directory) / spec["name"]
            target.write_bytes(b"old")
            for invalid in (b"fake", b"shorter-limit", b"x"):
                opener.open.return_value = Response(invalid)
                with self.assertRaises(ValueError):
                    lama.fetch_model(spec, target, time.monotonic() + 10)
                self.assertEqual(target.read_bytes(), b"old")
                self.assertEqual(list(Path(directory).iterdir()), [target])
            opener.open.return_value = Response(b"good")
            lama.fetch_model(spec, target, time.monotonic() + 10)
            self.assertTrue(lama.cached_model_valid(target, spec))

    def test_lock_reuses_the_verified_result_of_another_download(self):
        spec = {
            **lama.MODEL_PINS[0],
            "bytes": 4,
            "sha256": hashlib.sha256(b"good").hexdigest(),
        }

        def fetch(model, target, deadline):
            self.assertEqual(model, spec)
            time.sleep(0.1)
            target.write_bytes(b"good")

        with tempfile.TemporaryDirectory() as directory, patch.object(
            lama, "MODEL_CACHE_DIR", Path(directory)
        ), patch.object(lama, "MODEL_PINS", [spec]), patch.object(
            lama, "fetch_model", side_effect=fetch
        ) as download, patch.dict(lama.os.environ, {"LAMA_MODEL_URL": "", "BIG_LAMA_MODEL_URL": ""}):
            with ThreadPoolExecutor(max_workers=2) as workers:
                first = workers.submit(lama.ensure_model_path, None)
                second = workers.submit(lama.ensure_model_path, None)
                self.assertEqual(first.result(), second.result())
            download.assert_called_once()

    def test_custom_url_and_redirect_cannot_use_plain_http(self):
        for url in ("file:///tmp/model.onnx", "http://example.com/model.onnx"):
            with self.assertRaisesRegex(ValueError, "HTTPS"):
                lama.model_spec(url)
            with self.assertRaisesRegex(ValueError, "HTTPS"):
                lama.HttpsRedirect().redirect_request(None, None, 302, "", {}, url)
        first = lama.model_spec("https://one.example/model.onnx")
        second = lama.model_spec("https://two.example/model.onnx")
        self.assertNotEqual(first["name"], second["name"])
        self.assertNotIn(first["name"], [pin["name"] for pin in lama.MODEL_PINS])

    def test_local_fallback_scale_is_identified_by_digest(self):
        pin = {
            **lama.MODEL_PINS[1],
            "bytes": 4,
            "sha256": hashlib.sha256(b"good").hexdigest(),
        }
        with tempfile.TemporaryDirectory() as directory, patch.object(lama, "MODEL_PINS", [pin]):
            path = Path(directory) / "renamed.onnx"
            path.write_bytes(b"good")
            self.assertEqual(lama.ensure_model_path(str(path)), (str(path), True))
            path.write_bytes(b"fake")
            self.assertEqual(lama.ensure_model_path(str(path)), (str(path), False))

    def test_output_uses_declared_scale_even_when_unit_pixels_overshoot(self):
        import numpy as np
        from PIL import Image

        inputs = [
            SimpleNamespace(name="image", shape=[1, 3, 1, 2]),
            SimpleNamespace(name="mask", shape=[1, 1, 1, 2]),
        ]
        session = Mock()
        session.get_inputs.return_value = inputs
        ort = SimpleNamespace(
            get_available_providers=lambda: [],
            SessionOptions=SimpleNamespace,
            GraphOptimizationLevel=SimpleNamespace(ORT_ENABLE_ALL=99),
            InferenceSession=lambda *args, **kwargs: session,
        )
        with tempfile.TemporaryDirectory() as directory, patch.object(
            lama, "load_inference_dependencies", return_value=(np, Image, ort)
        ):
            source, mask, output = [Path(directory) / f"{name}.png" for name in ("source", "mask", "output")]
            Image.new("RGB", (2, 1)).save(source)
            Image.new("L", (2, 1), 255).save(mask)
            for pixels, byte_scale in [([2.2, 0.5], False), ([255.0, 127.0], True)]:
                session.run.return_value = [np.tile(np.array(pixels, dtype=np.float32), (1, 3, 1, 1))]
                with patch.object(lama, "ensure_model_path", return_value=("model", byte_scale)):
                    lama.inpaint(str(source), str(mask), str(output))
                with Image.open(output) as image:
                    self.assertEqual(image.getpixel((0, 0)), (255, 255, 255))
                    self.assertEqual(image.getpixel((1, 0)), (127, 127, 127))


if __name__ == "__main__":
    unittest.main()
