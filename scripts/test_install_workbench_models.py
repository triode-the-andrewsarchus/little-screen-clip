"""Exercise the offline model installer with in-memory data only."""
import hashlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import install_workbench_models as models


class ModelInstallerTests(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)
        self.installed = self.root / "models"
        self.installed.mkdir()

    def pack(self, name="sentencepiece.model"):
        path = self.root / "en_es.zip"
        with zipfile.ZipFile(path, "w") as bundle:
            bundle.writestr("test/metadata.json", '{"from_code":"en","to_code":"es"}')
            bundle.writestr("test/model/model.bin", b"inference")
            bundle.writestr("test/" + name, b"vocabulary")
            bundle.writestr("test/stanza/en/tokenize/model.pt", b"unused")
            bundle.writestr("test/../unrelated", b"unused")
        return {"url": "https://example.com/package", "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}

    def test_installs_only_the_files_used_for_inference(self):
        for name in ("bpe.model", "sentencepiece.model"):
            with self.subTest(name=name):
                root = self.installed / name
                root.mkdir()
                models.install_pair(root, "en_es", self.pack(name), self.root)
                files = {str(p.relative_to(root)) for p in root.rglob("*") if p.is_file()}
                self.assertEqual(files, {"en_es/metadata.json", "en_es/model/model.bin", "en_es/" + name})

    def test_invalid_pack_leaves_no_partial_install(self):
        item = self.pack("no-tokenizer")
        with self.assertRaisesRegex(ValueError, "tokenizer"):
            models.install_pair(self.installed, "en_es", item, self.root)
        (self.root / "en_es.zip").rename(self.root / "es_en.zip")
        with self.assertRaisesRegex(ValueError, "Wrong language pair"):
            models.install_pair(self.installed, "es_en", item, self.root)
        self.assertEqual([], list(self.installed.iterdir()))

    def test_checksum_and_size_are_checked_before_installation(self):
        item = {"url": "https://example.com/image", "size": 4, "sha256": hashlib.sha256(b"good").hexdigest()}
        target = self.installed / "weight"
        for payload in (b"bad!", b"too much"):
            with patch.object(models.urllib.request, "urlopen", return_value=io.BytesIO(payload)):
                with self.assertRaises(ValueError):
                    models.install_weight(target, item)
            self.assertEqual([], list(self.installed.iterdir()))
        target.write_bytes(b"mine")
        with self.assertRaises(ValueError):
            models.install_weight(target, item)
        self.assertEqual(target.read_bytes(), b"mine")

    def test_translation_manifest_contains_both_directions(self):
        items = json.loads(Path(models.__file__).with_name("translation_packs.json").read_text())
        self.assertEqual(len(items), 22)
        for name, spec in items.items():
            a, b = name.split("_")
            self.assertIn("en", (a, b))
            self.assertIn(f"{b}_{a}", items)
            self.assertRegex(spec["sha256"], "^[0-9a-f]{64}$")


if __name__ == "__main__":
    unittest.main()
