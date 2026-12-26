"""Exercise cleanup against real, offline Cargo builds in an isolated directory."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from build_workspace import artifact_hash, build_workspace, prune_artifacts
from cargo_cache import cargo_layout, lock_cargo_cache


class WorkspaceCacheTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="clip-build-cache-")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        environment = patch.dict(os.environ, {
            "CARGO_TARGET_DIR": str(self.root / "target"),
            "CARGO_BUILD_BUILD_DIR": str(self.root / "target"),
        })
        environment.start()
        self.addCleanup(environment.stop)
        os.environ.pop("CARGO_BUILD_TARGET", None)
        self.previous_cwd = Path.cwd()
        os.chdir(self.root)
        self.addCleanup(os.chdir, self.previous_cwd)
        for package in ("app", "dep"):
            (self.root / package / "src").mkdir(parents=True)
        (self.root / "Cargo.toml").write_text('[workspace]\nmembers=["app", "dep"]\nresolver="2"\n')
        (self.root / "app/Cargo.toml").write_text(
            '[package]\nname="cache-app"\nversion="0.1.0"\nedition="2024"\n'
            '[dependencies]\ncache-dep={path="../dep"}\n'
            '[build-dependencies]\ncache-dep={path="../dep", features=["build"]}\n')
        (self.root / "dep/Cargo.toml").write_text(
            '[package]\nname="cache-dep"\nversion="0.1.0"\nedition="2024"\n'
            '[features]\nbuild=[]\n')
        (self.root / "dep/src/lib.rs").write_text('pub fn value() -> u32 { 1 }\n')
        (self.root / "dep/build.rs").write_text('fn main() {}\n')
        (self.root / "app/src/main.rs").write_text(
            'fn main() { println!("{}", cache_dep::value()); }\n')
        (self.root / "app/build.rs").write_text(
            'fn main() { println!("cargo:rustc-env=VALUE={}", cache_dep::value()); }\n')

    def cargo(self, *args):
        result = subprocess.run(
            ["cargo", "build", "--offline", "--message-format=json-render-diagnostics", *args],
            capture_output=True, text=True, check=True,
        )
        return [json.loads(line) for line in result.stdout.splitlines()]

    def test_retains_fresh_graph_and_build_scripts_but_removes_obsolete_versions(self):
        self.cargo()  # Debug artifacts must survive release cleanup.
        debug = set((self.root / "target/debug/deps").iterdir())
        self.cargo("--release")
        old = set((self.root / "target/release/.fingerprint").iterdir())
        manifest = self.root / "dep/Cargo.toml"
        manifest.write_text(manifest.read_text().replace('version="0.1.0"', 'version="0.2.0"'))
        current = self.cargo("--release")
        self.assertTrue(any(not m["fresh"] for m in current if m["reason"] == "compiler-artifact"))
        helper = self.root / "target/tools/license.txt"
        helper.parent.mkdir(parents=True)
        helper.write_text("keep bundled helpers")
        self.assertEqual(build_workspace(), 0)  # Entire graph is already fresh.
        remaining = set((self.root / "target/release/.fingerprint").iterdir())
        self.assertTrue(old - remaining)
        self.assertTrue(all(p.exists() for p in debug))
        self.assertTrue(helper.exists())
        after = self.cargo("--release")
        artifacts = [m for m in after if m["reason"] == "compiler-artifact"]
        self.assertTrue(all(m["fresh"] for m in artifacts), after)
        self.assertTrue(any(m["reason"] == "build-script-executed" for m in after))
        self.assertGreaterEqual(sum(m["target"]["name"] == "cache_dep" for m in artifacts), 2)

    def test_separate_build_cache_prunes_intermediates_and_preserves_final_outputs(self):
        target = self.root / "target"
        build = self.root / "intermediate"
        os.environ["CARGO_BUILD_BUILD_DIR"] = str(build)
        self.cargo("--release")
        obsolete = build / "release/deps/old-1234567890abcdef.rlib"
        obsolete.write_bytes(b"old cache")
        # Simulate an exported executable copied across filesystems.
        final_app = target / "release/cache-app"
        contents = final_app.read_bytes()
        final_app.unlink()
        final_app.write_bytes(contents)

        self.assertEqual(build_workspace(), 0)
        self.assertFalse(obsolete.exists())
        self.assertEqual(final_app.read_bytes(), contents)
        self.assertTrue((target / "release/libcache_dep.rlib").is_file())
        self.assertTrue(all(m["fresh"] for m in self.cargo("--release")
                            if m["reason"] == "compiler-artifact"))

    def test_other_target_sharing_the_build_directory_waits_for_the_lock(self):
        layout = cargo_layout()
        other = self.root / "other"
        script = Path(__file__).resolve().with_name("cargo_cache.py")
        marker = self.root / "acquired"
        program = """
import sys
from pathlib import Path
from cargo_cache import CargoLayout, lock_cargo_cache
root, build, marker = map(Path, sys.argv[1:])
print('waiting', flush=True)
with lock_cargo_cache(CargoLayout(root, build)):
    marker.touch()
"""
        env = {**os.environ, "PYTHONPATH": str(script.parent)}
        with lock_cargo_cache(layout):
            worker = subprocess.Popen(
                ["python3", "-c", program, str(other), str(layout.build), str(marker)],
                env=env, stdout=subprocess.PIPE, text=True,
            )
            self.addCleanup(worker.stdout.close)
            self.addCleanup(worker.wait, 3)
            self.addCleanup(worker.kill)
            self.assertEqual(worker.stdout.readline().strip(), "waiting")
            with self.assertRaises(subprocess.TimeoutExpired):
                worker.wait(timeout=0.1)
            self.assertFalse(marker.exists())
        self.assertEqual(worker.wait(timeout=3), 0)
        self.assertTrue(marker.exists())

    def test_partial_build_keeps_old_artifacts_and_packages_helpers(self):
        self.cargo("--release")
        obsolete = self.root / "target/release/deps/old-1234567890abcdef.rlib"
        obsolete.write_bytes(b"old cache")
        with (
            patch("build_media_helper.build") as media,
            patch("build_multisample_helper.build") as nki,
            patch("build_drive_tools.build") as drive,
        ):
            self.assertEqual(build_workspace(["-p", "cache-app"], package=True), 0)
            media.assert_called_once_with(skip_build=False, layout=cargo_layout())
            nki.assert_called_once_with(skip_build=False, layout=cargo_layout())
            target = cargo_layout().target
            drive.assert_called_once_with(target / "release/drive-tools", target / "drive-tools-source")
        self.assertTrue(obsolete.exists())

    def test_failed_build_does_not_clean_any_artifacts(self):
        self.cargo("--release")
        obsolete = self.root / "target/release/deps/old-1234567890abcdef.rlib"
        obsolete.write_bytes(b"old cache")
        (self.root / "app/src/main.rs").write_text("invalid Rust")
        self.assertNotEqual(build_workspace(), 0)
        self.assertTrue(obsolete.exists())

    def test_incomplete_inventory_fails_before_removing_anything(self):
        self.cargo("--release")
        profile = self.root / "target/release"
        before = set((profile / ".fingerprint").iterdir())
        with self.assertRaises(ValueError):
            prune_artifacts({profile: {"0000000000000000"}})
        self.assertEqual(before, set((profile / ".fingerprint").iterdir()))

    def test_hash_parser_ignores_unhashed_files(self):
        self.assertEqual(artifact_hash(Path("libdep-0123456789abcdef.rlib")), "0123456789abcdef")
        self.assertIsNone(artifact_hash(Path("build-script-build")))


if __name__ == "__main__":
    unittest.main()
