"""Bounded image worker input and model selection without downloading weights."""

from contextlib import nullcontext
import io
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, call, patch

import numpy as np
from PIL import Image

import depth_estimation
import image_worker_input
import remove_bg


class ImageWorkerInputTests(unittest.TestCase):
    def test_help_is_available_without_third_party_dependencies(self):
        for name in ("remove_bg.py", "depth_estimation.py"):
            with self.subTest(name=name):
                result = subprocess.run(
                    [sys.executable, "-S", str(Path(__file__).with_name(name)), "--help"],
                    text=True, capture_output=True, timeout=10, check=True,
                )
                self.assertIn("--model", result.stdout)

    def test_oversized_stdin_stops_before_decoding_and_does_not_read_past_the_probe(self):
        stream = io.BytesIO(b"still more data")
        with patch.object(image_worker_input, "MAX_IMAGE_BYTES", 4), \
             patch.object(sys, "stdin", SimpleNamespace(buffer=stream)), \
             patch.object(Image, "open") as decode:
            with self.assertRaisesRegex(ValueError, "byte limit"):
                image_worker_input.load_image("-")
            decode.assert_not_called()
        self.assertEqual(stream.tell(), 5)

    def test_default_model_assets_and_multimatte_tokenizer_share_pinned_revisions(self):
        image = Image.new("RGB", (4, 4))
        model = Mock()
        model.process.return_value = image
        birefnet = Mock()
        birefnet.from_pretrained.return_value = model
        sam3 = Mock()
        sam3.from_pretrained.return_value = model
        tokenizer = Mock()
        own_tokenizer, fallback_tokenizer = object(), object()
        tokenizer.from_pretrained.side_effect = [own_tokenizer, ValueError("missing tokenizer"), fallback_tokenizer]
        modules = {
            "torch": SimpleNamespace(cuda=SimpleNamespace(is_available=lambda: False), inference_mode=nullcontext),
            "nobg": SimpleNamespace(AutoModel=Mock(), BiRefNet=birefnet, Sam3=sam3),
            "transformers": SimpleNamespace(AutoTokenizer=tokenizer),
        }
        with tempfile.TemporaryDirectory() as temporary, patch.dict(sys.modules, modules):
            output = Path(temporary) / "result.png"
            for module, options in (
                (remove_bg, []),
                (remove_bg, ["--prompt", "person"]),
                (remove_bg, ["--prompt", "person"]),
            ):
                with patch.object(sys, "argv", [module.__file__, "-", str(output), *options]), \
                     patch.object(module, "load_image", return_value=image), \
                     patch.object(module, "use_worker_environment"):
                    module.main()
                self.assertTrue(output.is_file())

        for selected, name, count in [(birefnet, remove_bg.FEYNOBG, 1), (sam3, remove_bg.MULTIMATTE, 2)]:
            revision = remove_bg.REVISIONS[name]
            self.assertRegex(revision, r"^[a-f0-9]{40}$")
            self.assertEqual(selected.from_pretrained.call_args_list, [call(name, revision=revision)] * count)
        self.assertEqual(tokenizer.from_pretrained.call_args_list, [
            call(remove_bg.MULTIMATTE, revision=remove_bg.REVISIONS[remove_bg.MULTIMATTE]),
            call(remove_bg.MULTIMATTE, revision=remove_bg.REVISIONS[remove_bg.MULTIMATTE]),
            call(remove_bg.CLIP_TOKENIZER, revision=remove_bg.CLIP_TOKENIZER_REVISION),
        ])
        self.assertEqual(model.process.call_args.kwargs["tokenizer"], fallback_tokenizer)

    def test_depth_v3_uses_pinned_rgb_model_and_crops_before_normalization(self):
        download = Mock(return_value="da3_small.onnx")
        session = Mock()
        distances = np.full((1, 518, 518), 100, dtype=np.float32)
        distances[:, 129:388, :259] = 1
        distances[:, 129:388, 259:] = 3
        session.run.return_value = [distances]
        modules = {
            "onnxruntime": SimpleNamespace(InferenceSession=Mock(return_value=session)),
            "huggingface_hub": SimpleNamespace(hf_hub_download=download),
        }
        with tempfile.TemporaryDirectory() as cache, patch.dict(sys.modules, modules), \
             patch.dict(os.environ, {"XDG_CACHE_HOME": cache}):
            result = depth_estimation.predict_v3(Image.new("RGB", (4, 2), (10, 20, 30)), None)

        self.assertRegex(depth_estimation.MODEL_REVISION, r"^[a-f0-9]{40}$")
        download.assert_called_once_with(
            "zerochocobo/DepthAnything3_ONNX", "da3_small.onnx", revision=depth_estimation.MODEL_REVISION,
        )
        batch = session.run.call_args.args[1]["image"]
        self.assertEqual(batch.shape, (1, 518, 518, 3))
        self.assertEqual(batch.dtype, np.uint8)
        self.assertEqual(batch[0, 0, 0].tolist(), [10, 20, 30])
        self.assertEqual(result.size, (518, 259))
        self.assertEqual(result.getpixel((0, 0)), 255)
        self.assertEqual(result.getpixel((517, 258)), 0)
