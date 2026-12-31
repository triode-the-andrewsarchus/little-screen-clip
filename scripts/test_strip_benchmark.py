"""Check fixture selection without building the Files binary."""
from contextlib import redirect_stdout
import io
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest

from strip_benchmark import capture, cases, measure, read_manifest


class StripFixtures(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.manifest = self.root / 'files.json'
        self.first = self.root / 'a.svg'
        self.second = self.root / 'b.svg'
        for path in (self.first, self.second):
            path.write_text('<svg/>')

    def groups(self, entries, batch, mixed=False):
        self.manifest.write_text(json.dumps(entries))
        paths = read_manifest(self.manifest, batch)
        args = SimpleNamespace(manifest=self.manifest, batch=batch, select='.', mixed=mixed)
        return list(cases(paths, args, self.root))

    def test_external_paths_are_used_in_order_without_copying_siblings(self):
        files = [self.second, self.first]
        groups = self.groups({'../untrusted': list(map(str, files))}, 2)
        self.assertEqual(groups, [('../untrusted', files)])
        self.assertFalse((self.root / 'batch').exists())

    def test_single_path_manifests_still_mix(self):
        entries = {'first': str(self.first), 'second': str(self.second)}
        self.assertEqual(self.groups(entries, 1, True),
                         [('first+second', [self.first, self.second])])

    def test_batch_rejects_missing_inputs_and_duplicates(self):
        path = str(self.first)
        alias = self.root / 'alias.svg'
        alias.hardlink_to(self.first)
        for value in (path, [], [path, ''], [path, path], [path, str(alias)], None):
            with self.subTest(value=value), self.assertRaises(ValueError):
                self.groups({'entry': value}, 2)

    def test_directory_scroll_is_explicit_and_never_applies_to_warmup(self):
        args = SimpleNamespace(interval_us=0, redraws=2, scroll_frames=1200)
        child = SimpleNamespace(stdin=io.StringIO(), stdout=io.StringIO('{}\n{}\n'))
        capture(child, [self.first], args)
        capture(child, [self.root], args, directory=True)
        warmup, scroll = map(json.loads, child.stdin.getvalue().splitlines())
        self.assertNotIn('directory', warmup)
        self.assertNotIn('scroll_frames', warmup)
        self.assertEqual(scroll['paths'], [str(self.root)])
        self.assertTrue(scroll['directory'])
        self.assertEqual(scroll['scroll_frames'], 1200)

    def test_directory_measurement_uses_real_row_count_and_no_file_suffix(self):
        folder = self.root / 'folder.txt'
        folder.mkdir()
        args = SimpleNamespace(interval_us=0, redraws=2, repeat=2,
                               scroll_frames=24, scroll_directory=folder)
        child = SimpleNamespace(stdin=io.StringIO(), stdout=io.StringIO('{"entries":19}\n' * 2))
        with redirect_stdout(io.StringIO()) as output:
            measure(child, {}, args, self.root)
        rows = list(map(json.loads, output.getvalue().splitlines()))
        self.assertEqual([row['trial'] for row in rows], [0, 1])
        for row in rows:
            self.assertEqual(row['batch'], 19)
            self.assertIsNone(row['suffix'])

    def test_generated_batch_keeps_relative_resources(self):
        folder = self.root / 'generated'
        folder.mkdir()
        source = folder / 'file.obj'
        source.write_text('mtllib colors.mtl')
        (folder / 'colors.mtl').write_text('newmtl Blue')
        args = SimpleNamespace(manifest=None, batch=2, select='.', mixed=False)
        [(key, paths)] = cases({'model': [source]}, args, self.root)
        self.assertEqual(key, 'model')
        self.assertEqual(len(paths), 2)
        self.assertFalse(paths[0].samefile(paths[1]))
        for path in paths:
            self.assertEqual(path.with_name('colors.mtl').read_text(), 'newmtl Blue')


if __name__ == '__main__':
    unittest.main()
