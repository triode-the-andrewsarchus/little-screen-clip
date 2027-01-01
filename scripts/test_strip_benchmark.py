"""Check format coverage, timing updates and fixture selection without building Files."""
from contextlib import redirect_stdout
import io
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest

from strip_benchmark import capture, cases, checked_suffixes, measure, read_manifest, suffix_for
from sync_strip_timings import BUDGET, TRACKER, read_csv, refresh, timings


class FormatTracker(unittest.TestCase):
    def test_capabilities_are_independent_per_format(self):
        flags = ['File strip', 'Big viewer', 'Canvas', 'Little screen', 'Big viewer editing']
        rows = read_csv(TRACKER)
        self.assertEqual(list(rows[0]), ['Category', 'Extension', *flags,
                                         'first_ms', 'settled_ms', 'Notes', 'TODOs', 'Format'])
        keys = set()
        for row in rows:
            key = row['Format'], row['Extension'].lower()
            with self.subTest(key=key):
                self.assertTrue(row['Category'].strip())
                self.assertTrue(all(s.strip() for s in key))
                self.assertNotIn(key, keys)
                keys.add(key)
                for name in flags:
                    self.assertIn(row[name], {'TRUE', 'FALSE', 'N/A'}, name)
                if row['Big viewer'] == 'N/A':
                    self.assertEqual(row['Big viewer editing'], 'N/A')
                if row['Big viewer editing'] == 'TRUE':
                    self.assertEqual(row['Big viewer'], 'TRUE')
                if row['first_ms'] or row['settled_ms']:
                    self.assertEqual(row['File strip'], 'TRUE')
                    self.assertGreaterEqual(float(row['first_ms']), 0)
                    self.assertGreaterEqual(float(row['settled_ms']), float(row['first_ms']))

    def test_inapplicable_features_are_distinct_from_missing_ones(self):
        by_type = {(r['Format'], r['Extension']): r for r in read_csv(TRACKER)}
        self.assertEqual(by_type['Folder', 'Folder/']['Big viewer'], 'N/A')
        self.assertEqual(by_type['Binary', '.exe']['Big viewer editing'], 'N/A')
        self.assertEqual(by_type['Linux interface', '/proc/']['Little screen'], 'N/A')
        self.assertEqual(by_type['Configuration', '.env']['Canvas'], 'N/A')
        self.assertEqual(by_type['Configuration', '.env']['Little screen'], 'TRUE')

    def test_shared_groups_keep_distinct_measurements(self):
        rows = read_csv(TRACKER)
        workflows = [r for r in rows if r['Category'] == 'Workflows' and r['Extension'] == '.json']
        self.assertEqual({r['Format'] for r in workflows},
                         {'ComfyUI workflow', 'n8n workflow', 'Node-RED workflow'})
        times = [(r['first_ms'], r['settled_ms']) for r in workflows]
        self.assertTrue(all(first and settled for first, settled in times))

    def test_reject_malformed_tables_before_refresh(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'tracker.csv'
            for content in ('', 'A,A\n1,2', 'A,B\n1,2,3', 'A,B\n1'):
                path.write_text(content)
                with self.subTest(content=content), self.assertRaises(ValueError):
                    read_csv(path)

    def test_benchmark_counts_supported_suffixes_only(self):
        suffixes = checked_suffixes()
        self.assertEqual(suffix_for(Path('photo.JPG'), suffixes), 'jpg')
        self.assertEqual(suffix_for(Path('package.pkg.tar.zst'), suffixes), 'pkg.tar.zst')
        self.assertEqual(suffix_for(Path('sweep.s12p'), suffixes), 'snp')
        self.assertEqual(suffix_for(Path('design.ms14'), suffixes), 'ms1x')
        self.assertNotIn('makefile', suffixes)
        supported = {row['Extension'][1:].lower() for row in read_csv(TRACKER)
                     if row['Extension'].startswith('.') and row['File strip'] == 'TRUE'}
        self.assertLessEqual(suffixes, supported)
        self.assertLessEqual({s for s in supported if s.isalnum()}, suffixes)

    def test_timing_refresh_keeps_cases_and_pairs_together(self):
        rows = read_csv(TRACKER)
        refreshed = [row.copy() for row in rows]
        measurements = read_csv(BUDGET)
        refresh(refreshed, measurements)
        for current, expected in zip(rows, refreshed):
            self.assertEqual(current, expected, 'Run python3 scripts/sync_strip_timings.py')
        examples = {(r['Format'], r['Extension']): r for r in rows}
        by_case = {r['case']: r for r in measurements}
        for name, fmt in [('sheet', 'Spreadsheet'), ('orbits', 'Trajectory'),
                               ('radio', 'Radio programming'), ('scope', 'Oscilloscope')]:
            sample = by_case[name]
            for field in ('first_ms', 'settled_ms'):
                self.assertEqual(examples[fmt, '.csv'][field], sample[field])

    def test_ambiguous_cases_require_a_mapping(self):
        variant = {'Extension': '.abc', 'File strip': 'TRUE', 'Category': 'Music notation & tuning', 'Format': 'Music'}
        sample = {'case': 'example', 'suffix': 'abc', 'first_ms': '4', 'settled_ms': '8'}
        with self.assertRaisesRegex(ValueError, 'example'):
            timings([variant, dict(variant, Format='Model')], [sample])
        earlier = dict(sample, first_ms='3', settled_ms='17')
        for samples in ([earlier, sample], [sample, earlier]):
            self.assertEqual(timings([variant], samples), {('Music', '.abc'): ('4', '8')})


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
