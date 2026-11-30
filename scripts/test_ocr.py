"""Smoke checks for the image OCR worker."""

import io
from pathlib import Path
import shutil
import subprocess
import sys
import unittest

from PIL import Image, ImageDraw, ImageFont


class OcrWorkerTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which("tesseract"), "Tesseract is unavailable")
    def test_reads_image_from_stdin_and_writes_text_to_stdout(self):
        image = Image.new("RGB", (900, 450), "white")
        ImageDraw.Draw(image).text(
            (60, 140), "Amber lighthouse", font=ImageFont.load_default(size=56), fill="black",
        )
        png = io.BytesIO()
        image.save(png, format="PNG")
        result = subprocess.run(
            [sys.executable, str(Path(__file__).with_name("ocr.py")), "-", "-", "--engine", "tesseract"],
            input=png.getvalue(), capture_output=True, timeout=30,
        )
        self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
        self.assertEqual(result.stdout.decode().strip(), "Amber lighthouse")
