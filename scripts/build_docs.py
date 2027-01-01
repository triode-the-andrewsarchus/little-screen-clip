#!/usr/bin/env python3
"""Build static user guides and the shared egui examples into target/web-docs."""

from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
import gzip
from html import escape
import json
from pathlib import Path
import re
import shutil
import subprocess
from string import Template
from tempfile import TemporaryDirectory
from urllib.parse import unquote, urlsplit

from markdown_it import MarkdownIt

from doc_fixtures import samples, screen_inputs
from serve_docs import ARTWORK_READERS, Renderer

ROOT = Path(__file__).resolve().parents[1]
DOCS = ROOT / 'docs'
WEB = ROOT / 'crates/clip-docs/web'
INDEX = DOCS / 'File Manager/file-strips-user.md'
MARKDOWN = MarkdownIt('commonmark', {'html': False}).enable('table')


def slug(text):
    return re.sub(r'[^\w -]', '', text.lower()).strip().replace(' ', '-')


def destination(path):
    if path == INDEX:
        return 'index.html'
    relative = path.relative_to(DOCS).with_name(path.name.removesuffix('-user.md'))
    return '--'.join(slug(part) for part in relative.parts) + '.html'


@dataclass
class StripPage:
    key: str
    title: str
    category: str
    extensions: str
    description: str
    source: str | None = None

    @property
    def url(self):
        return f'strip-{self.key}.html'

    @property
    def anchor(self):
        return 'format-' + (self.key or slug(self.title))


@dataclass
class Section:
    title: str
    entries: list[StripPage] = field(default_factory=list)
    content: list[str] = field(default_factory=list)

    @property
    def url(self):
        return f'strips-{slug(self.title)}.html'


def preview(key, caption):
    screen = key.startswith('screen-')
    kind, width, height = ('screen', 1200, 720) if screen else ('strip', 900, 152)
    return (f'<span class="strip {kind}-example" data-strip="{key}">'
            f'<canvas width="{width}" height="{height}" aria-label="{escape(caption)}"></canvas>'
            '<span class="status" role="status">Loading preview…</span></span>')


def format_entry(row, category):
    title, names, body = row
    key = title.children[0].attrGet('data-example') or ''
    label = title.children[1].content if key else title.content
    description = MARKDOWN.renderer.renderInline(body.children, MARKDOWN.options, {})
    source = None
    if key.startswith('source-'):
        example, = body.children
        if example.type != 'code_inline':
            raise ValueError(f'{key}: expected an inline code sample')
        source = example.content
    return StripPage(key, label, category, names.content, description, source)


def parse_guide(path, output, strips):
    source = re.sub(r'\A---\n.*?\n---\n', '', path.read_text(), count=1, flags=re.S)
    tokens = MARKDOWN.parse(source)
    title = None
    for index, token in enumerate(tokens):
        if token.type == 'heading_open':
            label = tokens[index + 1].content
            token.attrSet('id', slug(label))
            if token.tag == 'h1' and title is None:
                title = label
        elif token.type == 'inline':
            resolve_links(token.children, path, output, strips)
    return title or path.stem.removesuffix('-user'), tokens


def render(tokens):
    return MARKDOWN.renderer.render(tokens, MARKDOWN.options, {})


def read_catalog(output, strips):
    title, tokens = parse_guide(INDEX, output, strips)
    starts = [i for i, token in enumerate(tokens)
              if token.type == 'heading_open' and token.tag == 'h2']
    intro = render(tokens[:starts[0]])
    sections = []
    for start, end in zip(starts, starts[1:] + [len(tokens)]):
        section = Section(tokens[start + 1].content)
        sections.append(section)
        render_section(section, tokens[start + 3:end], strips)
    return title, intro, sections


def render_section(section, tokens, strips):
    """Replace catalog tables with full-width strips, preserving nearby prose."""
    cursor = 0
    row = []
    for i, token in enumerate(tokens):
        if token.type in ('heading_open', 'heading_close') and token.tag == 'h3':
            # Each catalog section has become a page with its own h1.
            token.tag = 'h2'
        elif token.type == 'table_open':
            section.content.append(render(tokens[cursor:i]))
        elif token.type == 'table_close':
            cursor = i + 1
        elif token.type == 'td_open':
            row.append(tokens[i + 1])
        elif token.type == 'tr_close' and row:
            entry = format_entry(row, section.title)
            if entry.key in strips:
                raise ValueError(f'Duplicate strip: {entry.key}')
            if entry.key:
                strips[entry.key] = entry
            section.entries.append(entry)
            section.content.append(format_block(entry))
            row = []
    section.content.append(render(tokens[cursor:]))


def format_block(entry):
    title = escape(entry.title)
    example = ''
    if entry.key:
        example = preview(entry.key, entry.title + ' in List view')
        title = f'<a href="{entry.url}">{title}</a>'
    return (f'<section class="format" id="{entry.anchor}"><div class="format-heading">'
            f'<h2>{title}</h2><span class="extensions">{escape(entry.extensions)}</span></div>'
            f'<p>{entry.description}</p>{example}</section>')


def index_links(section):
    links = []
    for entry in section.entries:
        names = escape(entry.extensions)
        links.append(f'<a href="{section.url}#{entry.anchor}" data-names="{names}" '
                     f'title="{names}">{escape(entry.title)}</a>')
    return (f'<section class="directory" id="{slug(section.title)}">'
            f'<h2><a href="{section.url}">{escape(section.title)} <span aria-hidden="true">→</span></a></h2>'
            f'<div>{"".join(links)}</div></section>')


def resolve_links(children, path, output, strips):
    for token in children:
        if token.type == 'image' and token.attrGet('src').startswith(('strip:', 'screen:')):
            kind, key = token.attrGet('src').split(':', 1)
            if not re.fullmatch(r'[a-z0-9-]+', key) or (kind == 'strip' and key not in strips):
                raise ValueError(f'{path}: invalid {kind} {key}')
            token.type = 'html_inline'
            token.content = preview('screen-' + key if kind == 'screen' else key, token.content)
            continue
        if token.type != 'link_open':
            continue
        link = urlsplit(token.attrGet('href'))
        if link.scheme == 'strip':
            if not re.fullmatch(r'[a-z0-9-]+', link.path):
                raise ValueError(f'{path}: invalid strip name')
            token.attrSet('href', f'strip-{link.path}.html')
            token.attrSet('data-example', link.path)
            continue
        if link.scheme or link.netloc or not link.path:
            continue
        href = local_link(path, link, output)
        if href is None:
            token.attrs.pop('href')
        else:
            token.attrSet('href', href)


def local_link(path, link, output):
    target = (path.parent / unquote(link.path)).resolve()
    if target.is_relative_to(DOCS) and target.name.endswith('-user.md'):
        if not target.is_file():
            raise FileNotFoundError(f'{path}: {target}')
        href = destination(target)
    elif target.is_relative_to(DOCS / 'examples') and target.suffix != '.md':
        relative = target.relative_to(DOCS)
        (output / relative.parent).mkdir(parents=True, exist_ok=True)
        shutil.copyfile(target, output / relative)
        href = relative.as_posix()
    else:
        # Keep internal and developer links out of the published guides.
        return None
    return href + ('#' + link.fragment if link.fragment else '')


def navigation(groups, current, topics):
    links = []
    for label, pages in groups.items():
        links.append(f'<section><h2>{label}</h2>')
        for url, title in pages:
            active = ' aria-current="page"' if url == current else ''
            links.append(f'<a href="{url}"{active}>{escape(title)}</a>')
            for anchor, heading in topics.get(url, []):
                links.append(f'<a data-topic hidden href="{url}#{anchor}">{escape(heading)}</a>')
        links.append('</section>')
    return ''.join(links)


def render_guide(path, output, strips, topics):
    label, tokens = parse_guide(path, output, strips)
    body = render(tokens)
    if 'class="strip screen-example"' not in body:
        return label, body, 'guide'
    headings = [(token.attrGet('id'), tokens[i + 1].content)
                for i, token in enumerate(tokens)
                if token.type == 'heading_open' and token.tag == 'h2']
    topics[destination(path)] = headings
    links = ''.join(f'<a href="#{anchor}">{escape(heading)}</a>' for anchor, heading in headings)
    contents = f'<nav class="contents" aria-label="On this page">{links}</nav>'
    return label, body.replace('</h1>', '</h1>' + contents, 1), 'screens'


def write_pages(output):
    template = Template((WEB / 'page.html').read_text())
    strips = {}
    title, intro, sections = read_catalog(output, strips)
    index = destination(INDEX)
    groups = {'Start here': [], 'Workbench': [], 'Files': [(index, title)], 'Studios': [],
              'Strip sections': [(s.url, s.title) for s in sections],
              'Tools': [], 'Examples': []}
    guides = {index: (title, intro + ''.join(map(index_links, sections)), 'catalog')}
    topics = {}
    for section in sections:
        first = next((entry for entry in section.entries if entry.key), None)
        jump = f'<a href="#{first.anchor}">Jump to examples ↓</a>' if first else ''
        body = (f'<div class="crumbs"><a href="{index}">{escape(title)}</a>{jump}</div>'
                f'<h1>{escape(section.title)}</h1>' + ''.join(section.content))
        guides[section.url] = (section.title, body, 'collection')

    for path in sorted(DOCS.rglob('*-user.md')):
        if path == INDEX:
            continue
        url = destination(path)
        if url in guides:
            raise ValueError(f'Duplicate output URL: {url}')
        guides[url] = render_guide(path, output, strips, topics)
        folder = path.relative_to(DOCS).parts[0]
        group = {'File Manager': 'Files', 'examples': 'Examples', 'Workbench': 'Workbench',
                 'Studios': 'Studios', 'screens-user.md': 'Start here'}.get(folder, 'Tools')
        groups[group].append((url, guides[url][0]))

    for group in ['Files', 'Tools', 'Examples']:
        groups[group].sort(key=lambda page: (page[0] != index, page[1].casefold()))
    for url, (title, body, kind) in guides.items():
        html = template.substitute(title=escape(title), article=body, page=kind,
                                   navigation=navigation(groups, url, topics))
        (output / url).write_text(html)
    write_strips(output, template, groups, topics, sections, list(strips.values()))
    for name in ['docs.css', 'docs.js']:
        shutil.copyfile(WEB / name, output / name)
    (output / 'live.json').write_text('false')
    return len(guides) - len(sections), strips


def write_strips(output, page, groups, topics, sections, entries):
    layout = Template((WEB / 'strip.html').read_text())
    categories = {s.title: s.url for s in sections}
    for position, entry in enumerate(entries):
        before = entries[position-1]
        after = entries[(position+1) % len(entries)]
        category = categories[entry.category]
        body = layout.substitute(
            title=escape(entry.title), category=escape(entry.category),
            section=f'{category}#{entry.anchor}', extensions=escape(entry.extensions),
            description=entry.description, example=preview(entry.key, entry.title + ' in List view'),
            previous=before.url, previous_title=escape(before.title),
            next=after.url, next_title=escape(after.title))
        (output / entry.url).write_text(page.substitute(
            title=escape(entry.title), article=body, page='example',
            navigation=navigation(groups, category, topics)))


def screen_keys(site):
    return {key for page in site.glob('*.html')
            for key in re.findall(r'data-strip="(screen-[a-z0-9-]+)"', page.read_text())}


def strip_samples(root, strips):
    paths = samples(root)
    for key, entry in strips.items():
        if entry.source is not None:
            extension = entry.extensions.split()[0]
            if not re.fullmatch(r'\.[a-z0-9-]+', extension):
                raise ValueError(f'{key}: invalid sample extension')
            path = root / key / ('sample' + extension)
            path.parent.mkdir()
            path.write_text(entry.source + '\n')
            paths[key] = path
    if paths.keys() != strips.keys():
        raise ValueError(f'Check strip fixtures: {paths.keys() ^ strips.keys()}')
    return paths


def build_frames(target, site, root, strips):
    paths = strip_samples(root, strips)
    screens = screen_keys(site)
    tools = subprocess.check_output([target / 'debug/clip-workbench', '--list-tools'], text=True)
    expected = {'screen-tool-' + line.split()[0] for line in tools.splitlines()} - {'screen-tool-data'}
    if missing := expected - screens:
        raise ValueError(f'Workbench screens missing from guides: {sorted(missing)}')
    paths.update(screen_inputs(root, paths, screens))
    (root / 'paths.json').write_text(json.dumps({k: str(p.relative_to(root)) for k, p in paths.items()}))
    frames = site / 'strips'
    frames.mkdir()

    def render(key):
        renderer = Renderer(target, paths[key], key)
        try:
            wait = 350 if key.startswith(('source-', 'screen-tool-')) else 900
            if key.startswith('screen-files-'):
                wait = 2400
            if key.removeprefix('screen-viewer-') in {
                    *ARTWORK_READERS,
                    'openscad', 'ifc', 'usdz', 'usd', 'vrml', 'x3d', 'collada', 'studio-mesh', 'step'}:
                wait = 2800
            if key in {'gaussian', 'office', 'visio', 'video', 'minecraft', 'screen-viewer-office'}:
                wait = 3800
            if key in {'screen-tool-character-lookup', 'screen-viewer-video', 'screen-tool-antenna-coverage'}:
                wait = 5000
            data = renderer.draw(1200 if key in screens else 900, 1, [], wait=wait)
            (frames / f'{key}.egui').write_bytes(gzip.compress(data))
        except Exception as error:
            raise RuntimeError(f'Could not render {key}') from error
        finally:
            renderer.close()

    with ThreadPoolExecutor(max_workers=3) as pool:
        # The viewer reopens the recipe created by the analysis strip.
        render('analysis')
        list(pool.map(render, (key for key in paths if key != 'analysis')))


def main():
    metadata = subprocess.check_output(
        ['cargo', 'metadata', '--no-deps', '--format-version=1'], cwd=ROOT)
    target = Path(json.loads(metadata)['target_directory'])
    output = target / 'web-docs'
    triple = 'wasm32-unknown-unknown'
    subprocess.run(['cargo', 'build', '--locked', '-p', 'clip-workbench',
                    '--features', 'docs'], cwd=ROOT, check=True)
    subprocess.run(['cargo', 'build', '--locked', '-p', 'clip-file-manager',
                    '--features', 'docs'], cwd=ROOT, check=True)
    subprocess.run(['cargo', 'build', '--locked', '-p', 'clip-media-worker',
                    '-p', 'clip-scad-worker', '-p', 'little-clip-scene',
                    '-p', 'clip-file-formats', '-p', 'clip-lottie-worker'], cwd=ROOT, check=True)
    subprocess.run(['cargo', 'build', '--locked', '--release', '--target', triple,
                    '-p', 'clip-docs'], cwd=ROOT, check=True)
    # Publish a complete tree so a guide renamed to -dev.md cannot linger.
    with TemporaryDirectory(dir=target) as build:
        site = Path(build) / 'site'
        site.mkdir()
        count, strips = write_pages(site)
        fixtures = Path(build) / 'fixtures'
        build_frames(target, site, fixtures, strips)
        subprocess.run(['wasm-bindgen', '--target', 'web', '--out-dir', site,
                        target / triple / 'release/clip_docs.wasm'], check=True)
        if output.exists():
            output.rename(Path(build) / 'previous')
        if (target / 'doc-fixtures').exists():
            (target / 'doc-fixtures').rename(Path(build) / 'previous-fixtures')
        fixtures.rename(target / 'doc-fixtures')
        site.rename(output)
    print(f'Built {count} guides with {len(screen_keys(output))} screens and {len(strips)} strip pages in {output}')


if __name__ == '__main__':
    main()
