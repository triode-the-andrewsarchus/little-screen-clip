"""Verify the isolated worker's companion layout and failed-build preservation."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import tomllib
import unittest
from unittest.mock import patch

import build_media_helper as helper
import build_media_preview as preview


class MediaDelivery(unittest.TestCase):
    def test_custom_target_carries_minimal_workspace_fixtures_and_vendoring_config(self):
        with tempfile.TemporaryDirectory() as temporary:
            target = Path(temporary) / 'target'
            binary = target / 'debug/clip-media-worker'
            binary.parent.mkdir(parents=True)
            binary.write_bytes(b'worker executable fixture')

            def output(command, **_):
                if command[1] == 'metadata':
                    return json.dumps({'target_directory': str(target)})
                vendor = Path(command[-1])
                vendor.mkdir()
                return '[source.crates-io]\nreplace-with="vendored-sources"\n[source.vendored-sources]\ndirectory=' + json.dumps(str(vendor)) + '\n'

            with patch.object(helper.subprocess, 'check_output', side_effect=output), \
                    patch.object(helper.subprocess, 'run') as run:
                run.return_value.returncode = 0
                helper.build(skip_build=True, profile='debug')
                self.assertEqual(run.call_args.args[0][1], 'metadata')
            package = binary.parent / 'media-helper'
            self.assertFalse((package / preview.BINARY).exists())
            self.assertNotIn('preview', json.loads((package / 'build.json').read_text()))
            self.assertEqual((package / 'clip-media-worker').read_bytes(), binary.read_bytes())
            for name in ['COPYING', 'README.md', 'source/Cargo.lock',
                         'source/crates/clip-media-worker/src/video/timeline.rs',
                         'source/crates/clip-media-protocol/src/lib.rs',
                         'source/crates/little-clip-core/tests/fixtures/video/timed-colors.gif']:
                self.assertTrue((package / name).is_file(), name)
            workspace = tomllib.loads((package / 'source/Cargo.toml').read_text())
            root = tomllib.loads((Path(helper.__file__).resolve().parents[1] / 'Cargo.toml').read_text())
            self.assertEqual(workspace['workspace']['lints'], root['workspace']['lints'])
            self.assertEqual(len(workspace['workspace']['members']), 2)
            self.assertNotIn('little-clip-core', str(workspace['workspace']['members']))
            for name in ['clip-media-worker', 'clip-media-protocol']:
                manifest = tomllib.loads((package / f'source/crates/{name}/Cargo.toml').read_text())
                for dependency, specification in manifest.get('dependencies', {}).items():
                    if isinstance(specification, dict) and specification.get('workspace'):
                        self.assertIn(dependency, workspace['workspace']['dependencies'])
            config = tomllib.loads((package / 'source/.cargo/config.toml').read_text())
            self.assertEqual(config['source']['vendored-sources']['directory'], 'vendor')

    def test_failed_source_preparation_keeps_the_previous_companion(self):
        with tempfile.TemporaryDirectory() as temporary:
            target = Path(temporary)
            (target / 'release').mkdir()
            (target / 'release/clip-media-worker').write_bytes(b'worker')
            package = target / 'release/media-helper'
            package.mkdir()
            sentinel = package / 'previous'
            sentinel.write_text('keep')
            with patch.object(helper.subprocess, 'check_output', return_value=json.dumps({'target_directory': str(target)})), \
                    patch.object(helper.subprocess, 'run', return_value=subprocess.CompletedProcess(['cargo'], 1)):
                with self.assertRaises(subprocess.CalledProcessError):
                    helper.build(skip_build=True)
            self.assertEqual(sentinel.read_text(), 'keep')


class PreviewDelivery(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.cache = self.root / 'cache'
        self.cache.mkdir()
        self.stage = self.root / 'helper'
        (self.stage / 'source').mkdir(parents=True)
        self.archive = self.cache / preview.ARCHIVE

    def test_disabled_and_different_releases_never_download_sources(self):
        include = self.root / 'libavutil'
        include.mkdir()
        (include / 'ffversion.h').write_text(f'#define FFMPEG_VERSION "n{preview.VERSION}.1"\n')
        with patch.object(preview.subprocess, 'check_output', return_value=str(self.root)), \
                patch.object(preview, 'download') as download:
            for mode in ['0', 'auto']:
                with patch.dict(os.environ, LITTLE_CLIP_MEDIA_PREVIEW=mode):
                    self.assertFalse(preview.package(self.stage, self.cache, ()))
            download.assert_not_called()

    def test_missing_or_corrupt_offline_archives_do_not_start_a_build(self):
        with patch.dict(os.environ, CARGO_NET_OFFLINE='true', LITTLE_CLIP_MEDIA_PREVIEW='1'), \
                patch.object(preview.subprocess, 'run'), patch.object(preview, 'compile_worker') as build, \
                patch.object(preview.urllib.request, 'urlopen') as fetch:
            with self.assertRaisesRegex(FileNotFoundError, 'Offline build'):
                preview.package(self.stage, self.cache, ())
            self.archive.write_bytes(b'partial')
            with self.assertRaisesRegex(ValueError, 'checksum'):
                preview.package(self.stage, self.cache, ())
            fetch.assert_not_called()
            build.assert_not_called()
        self.assertFalse((self.stage / preview.BINARY).exists())

    def test_only_a_successful_preview_build_ships_with_rebuildable_source(self):
        archive = b'test source'
        self.archive.write_bytes(archive)
        binary = self.cache / 'worker'
        binary.write_bytes(b'preview')
        with patch.dict(os.environ, CARGO_NET_OFFLINE='true', LITTLE_CLIP_MEDIA_PREVIEW='auto'), \
                patch.object(preview, 'check_host_version'), patch.object(preview.subprocess, 'run'), \
                patch.object(preview, 'SHA256', hashlib.sha256(archive).hexdigest()), \
                patch.object(preview, 'compile_worker', side_effect=[OSError('unavailable'), binary]) as build:
            self.assertFalse(preview.package(self.stage, self.cache, ()))
            self.assertFalse((self.stage / preview.BINARY).exists())
            self.assertTrue(preview.package(self.stage, self.cache, (7,)))
            build.assert_called_with(self.stage / 'source', self.archive, self.cache, (7,))
        self.assertEqual((self.stage / preview.BINARY).read_bytes(), b'preview')
        self.assertEqual((self.stage / 'source' / preview.ARCHIVE).read_bytes(), archive)
        self.assertTrue((self.stage / 'source/build_media_preview.py').is_file())


if __name__ == '__main__':
    unittest.main()
