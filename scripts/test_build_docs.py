"""Check the generated guides without installing the Rust web toolchain."""
from concurrent.futures import ThreadPoolExecutor
from html.parser import HTMLParser
from pathlib import Path
import tempfile
from threading import current_thread
import unittest
from unittest.mock import patch
from urllib.parse import unquote, urlsplit

from build_docs import DOCS, INDEX, destination, screen_keys, slug, write_pages
from doc_fixtures import samples, screen_inputs
from serve_docs import ARTWORK_READERS, Server, screen_command


class Page(HTMLParser):
    def __init__(self, path):
        super().__init__()
        self.ids = set()
        self.links = set()
        self.examples = []
        self.feed(path.read_text())

    def handle_starttag(self, tag, attributes):
        attrs = dict(attributes)
        if 'id' in attrs:
            self.ids.add(attrs['id'])
        if tag == 'a' and 'href' in attrs:
            self.links.add(attrs['href'])
        if 'data-strip' in attrs:
            self.examples.append(attrs['data-strip'])


class UserGuideTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        directory = tempfile.TemporaryDirectory()
        cls.addClassCleanup(directory.cleanup)
        cls.output = Path(directory.name)
        cls.count, cls.entries = write_pages(cls.output)
        cls.root = cls.output / 'screen-fixtures'
        cls.fixtures = samples(cls.root)
        cls.keys = screen_keys(cls.output)
        cls.paths = screen_inputs(cls.root, cls.fixtures, cls.keys)
        cls.pages = {path.name: Page(path) for path in cls.output.glob('*.html')}
        cls.sections = {f'strips-{slug(line[3:])}.html' for line in INDEX.read_text().splitlines()
                        if line.startswith('## ')}

    def test_paired_strip_fixtures_have_local_companions(self):
        attached = self.fixtures['handwriting'].with_suffix('.xopp.bg_1.png')
        self.assertTrue(attached.read_bytes().startswith(b'\x89PNG'))
        original = self.fixtures['sidecar'].with_suffix('.jpg')
        self.assertEqual(original.read_bytes(), (self.root / 'Coast/Coast-05.jpg').read_bytes())

    def test_publication(self):
        sources = list(DOCS.rglob('*-user.md'))
        self.assertEqual(self.count, len(sources))
        guides = {destination(source) for source in sources}
        examples = {entry.url for entry in self.entries.values()}
        self.assertEqual(set(self.pages), guides | self.sections | examples)
        self.assertEqual(self.pages['eda_previews.html'].examples, ['gerber'])
        self.assertIn('fn twice', self.entries['source-rs'].source)
        self.assertEqual(set(self.fixtures),
                         {key for key, entry in self.entries.items() if entry.source is None})

    def test_index_links_to_sections_without_loading_previews(self):
        index = self.pages['index.html']
        self.assertFalse(index.examples)
        self.assertTrue(self.sections <= index.links)
        self.assertTrue(all(destination(path) in index.links for path in DOCS.rglob('*-user.md')))
        self.assertFalse(index.links.intersection(entry.url for entry in self.entries.values()))
        for entry in self.entries.values():
            section = f'strips-{slug(entry.category)}.html'
            self.assertIn(f'{section}#{entry.anchor}', index.links)

    def test_artwork_sandboxes_expose_only_the_selected_decoders(self):
        for name, readers in ARTWORK_READERS.items():
            key = 'screen-viewer-' + name
            command = screen_command(self.output, key, self.paths[key])
            self.assertIn('/bin/bwrap', command)
            self.assertEqual('/usr/bin/python3' in command, 'python3' in readers)
            for helper in readers:
                self.assertIn('/usr/bin/' + helper, command)
            self.assertEqual('/usr/bin/inkscape' in command, 'inkscape' in readers)
            self.assertEqual('/clip-lottie-worker' in command, name == 'animation')
            self.assertEqual('/clip-design-worker' in command, name in {'pixelmator', 'pixelmator-pro'})

        for name in ('appx', 'msix', 'affinity', 'dreams', 'installer'):
            key = 'screen-viewer-' + name
            command = screen_command(self.output, key, self.paths[key])
            self.assertNotIn('/usr/bin/python3', command)
            self.assertNotIn('/bin/bwrap', command)
        for name in ('bpg', 'jxr', 'wdp', 'film', 'heics', 'heifs', 'wordperfect', 'pages',
                     'keynote', 'disk-image', 'apple-disk'):
            self.assertNotIn('python3', ARTWORK_READERS[name])

    def test_screen_guides_and_isolated_fixtures(self):
        keys = self.keys
        for name in ('tool-quick-palette', 'tool-node-flows', 'tool-finder', 'tool-auto-actions',
                     'files-drive-jobs', 'files-list', 'files-columns', 'files-shelf', 'files-search', 'files-masonry',
                     'files-similarity', 'files-globe', 'files-constellation', 'files-rack',
                     'viewer-raster', 'viewer-system', 'viewer-system-memory', 'viewer-system-sensors',
                     'viewer-compare', 'viewer-rf'):
            self.assertIn('screen-' + name, keys)
        root, fixtures, paths = self.root, self.fixtures, self.paths
        self.assertEqual(set(paths), keys)
        self.assertIn('xmp:Rating="4"', paths['screen-viewer-raw'].with_suffix('.xmp').read_text())
        self.assertFalse(self.pages['screens.html'].examples)
        self.assertIn('workbench--calculators.html#bit-math', self.pages['screens.html'].links)
        self.assertIn('#bit-math', self.pages['workbench--calculators.html'].links)
        self.assertEqual(len(list(paths['screen-files-globe'].glob('*.jpg'))), 24)
        self.assertEqual(len(list(paths['screen-files-rack'].glob('*.wav'))), 36)
        self.assertIn('screen-tool-globe-and-solar-system', keys)
        self.assertIn('screen-tool-hackrf', keys)
        tile = paths['screen-tool-antenna-coverage'] / 'N20E000.hgt'
        self.assertEqual(tile.stat().st_size, 1201 * 1201 * 2)
        self.assertEqual(paths['screen-tool-quick-palette'], fixtures['audio'])
        self.assertIn('values.mean()', paths['screen-viewer-base'].read_text())
        self.assertIn('![[Reading.base#Shelf]]', paths['screen-viewer-embedded-base'].read_text())
        edited = paths['screen-viewer-edited-license']
        self.assertNotEqual(edited, paths['screen-viewer-license'])
        self.assertIn('for educational use only', edited.read_text())
        for key, path in paths.items():
            with self.subTest(screen=key):
                self.assertTrue(path.is_relative_to(root))
                command = screen_command(self.output, key, path)
                self.assertIn('--unshare-all', command)
                self.assertIn('--clearenv', command)
                self.assertNotIn('--share-net', command)
                self.assertNotIn(root, command)
                self.assertNotIn('--bind', command)

    def test_reading_guides_stay_with_their_sections(self):
        index = self.pages['index.html']
        for section in INDEX.read_text().split('\n## ')[1:]:
            title, body = section.split('\n', 1)
            page = self.pages[f'strips-{slug(title)}.html']
            headings = {slug(line[4:]) for line in body.splitlines() if line.startswith('### ')}
            with self.subTest(section=title):
                self.assertTrue(headings)
                self.assertTrue(headings <= page.ids)
                self.assertTrue(headings.isdisjoint(index.ids))
                if page.examples:
                    self.assertIn('#' + self.entries[page.examples[0]].anchor, page.links)

    def test_sandbox_parent_outlives_the_first_request(self):
        # Linux kills --die-with-parent children when their launching thread exits.
        folder = self.output / 'doc-fixtures'
        folder.mkdir()
        (folder / 'paths.json').write_text('{"screen-tool-finder": "."}')
        request = {'width': 1200, 'scale': 1, 'events': []}
        with patch('serve_docs.Renderer') as renderer, Server(self.output, 0) as server:
            def launch(target, path, key):
                child = renderer.return_value
                child.key = key
                child.parent = current_thread()
                return child

            renderer.side_effect = launch
            with ThreadPoolExecutor(max_workers=1) as first:
                token, _ = first.submit(server.frame, 'screen-tool-finder', request).result()
            parent = renderer.return_value.parent
            self.assertTrue(parent.is_alive())
            again, _ = server.frame('screen-tool-finder', dict(request, session=token))
            self.assertEqual(again, token)
            renderer.assert_called_once()
        self.assertFalse(parent.is_alive())

    def test_each_strip_appears_once_in_its_section_and_has_a_direct_link(self):
        self.assertCountEqual([key for section in self.sections for key in self.pages[section].examples],
                              self.entries.keys())
        for key, entry in self.entries.items():
            section = self.pages[f'strips-{slug(entry.category)}.html']
            self.assertIn(key, section.examples)
            self.assertIn(entry.url, section.links)
            self.assertEqual(self.pages[entry.url].examples, [key])

    def test_internal_navigation(self):
        for name, page in self.pages.items():
            for href in page.links:
                url = urlsplit(href)
                self.assertNotEqual(url.scheme, 'strip')
                if url.scheme or url.netloc:
                    continue
                target = unquote(url.path) or name
                with self.subTest(page=name, link=href):
                    self.assertTrue((self.output / target).is_file())
                    if url.fragment:
                        self.assertIn(unquote(url.fragment), self.pages[target].ids)


if __name__ == '__main__':
    unittest.main()
