#!/usr/bin/env python3
"""Measure the real Files list without a compositor. See docs/strip-performance-dev.md."""
import argparse
import csv
import json
import os
from pathlib import Path
import re
import shutil
import statistics
import subprocess
import sys
import tempfile

from build_docs import ROOT, read_catalog, strip_samples

BINARY = ROOT / 'target/release/clip-file-manager'


def prepare(root, binary):
    entries = {}
    read_catalog(root, entries)
    paths = strip_samples(root, entries)
    # The docs host owns generation of the saved analysis session.
    if 'analysis' in paths:
        subprocess.run([binary, '--internal-doc-strip', paths['analysis']],
                       stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, check=True)
    return {key: [path] for key, path in paths.items()}


def read_manifest(manifest, batch):
    """External inputs are explicit. Never copy an arbitrary fixture's parent."""
    entries = json.loads(manifest.read_text())
    if not isinstance(entries, dict):
        raise ValueError('Expected a JSON object mapping case names to files')
    groups = {}
    for key, value in entries.items():
        values = [value] if isinstance(value, str) else value
        if (not isinstance(values, list) or len(values) != batch
                or not all(isinstance(v, str) and v for v in values)):
            raise ValueError(f'{key} requires exactly {batch} explicit paths')
        files = [Path(v).absolute() for v in values]
        if batch > 1:
            identities = {(info.st_dev, info.st_ino) for info in map(Path.stat, files)}
            if len(identities) != batch:
                raise ValueError(f'{key} requires {batch} distinct files')
        groups[key] = files
    return groups


def capture(child, paths, args, *, directory=False):
    request = dict(paths=list(map(str, paths)), interval_us=args.interval_us, redraws=args.redraws)
    if directory:
        request['directory'] = True
    if args.scroll_frames and (directory or len(paths) > 1):
        request['scroll_frames'] = args.scroll_frames
    print(json.dumps(request), file=child.stdin, flush=True)
    line = child.stdout.readline()
    if not line:
        raise RuntimeError(f'Files stopped while previewing {paths[0].suffix}')
    result = json.loads(line)
    if 'redraw_us' in result:
        result['median_us'] = statistics.median(result['redraw_us'])
    return result


def cases(paths, args, root):
    selected = [(key, files) for key, files in paths.items() if re.search(args.select, key)]
    if not selected:
        raise ValueError('No matching fixtures')
    if args.mixed:
        if len(selected) > 16:
            raise ValueError('Select at most 16 samples for one mixed list')
        yield '+'.join(key for key, _ in selected), [files[0] for _, files in selected]
        return
    for key, files in selected:
        if args.manifest or args.batch == 1:
            yield key, files
        else:
            # Only generated docs fixtures have a private directory to clone.
            path = files[0]
            batch = []
            for i in range(args.batch):
                folder = root / 'batch' / key / str(i)
                shutil.copytree(path.parent, folder)
                batch.append(folder / path.name)
            yield key, batch


def checked_suffixes():
    """Include compound names and keep source aliases separate."""
    with (ROOT / 'docs/file_types-dev.csv').open(encoding='utf-8-sig', newline='') as inventory:
        return {row['Extension'][1:].lower() for row in csv.DictReader(inventory)
                if row['File strip'] == 'TRUE' and re.fullmatch(r'\.[\w.+-]+', row['Extension'])}


def suffix_for(path, suffixes):
    name = path.name.lower()
    if 'ms1x' in suffixes and re.search(r'\.ms1[0-9]$', name):
        return 'ms1x'
    if 'snp' in suffixes and re.search(r'\.s(?:[3-9]|[1-9][0-9]+)p$', name):
        return 'snp'
    return max((s for s in suffixes if name.endswith('.' + s)), key=len, default=None)


def measure(child, paths, args, root):
    if args.scroll_directory:
        return trials(child, 'directory', [args.scroll_directory.absolute()], None, args)
    suffixes = checked_suffixes()
    missing = suffixes.copy()
    for key, files in cases(paths, args, root):
        labels = [suffix_for(p, suffixes) for p in files]
        missing.difference_update(labels)
        suffix = labels if args.mixed or len(set(labels)) > 1 else labels[0]
        trials(child, key, files, suffix, args)
    print(f'Tried {len(suffixes) - len(missing)}/{len(suffixes)} supported strip suffixes',
          file=sys.stderr)
    if args.show_missing and missing:
        print('Missing', *sorted(missing), file=sys.stderr)


def trials(child, key, files, suffix, args):
    for trial in range(args.repeat):
        result = capture(child, files, args, directory=bool(args.scroll_directory))
        print(json.dumps(dict(key=key, suffix=suffix, trial=trial, batch=result.get('entries', len(files)),
                              interval_us=args.interval_us, **result)), flush=True)


def benchmark(args, root):
    if args.manifest:
        paths = read_manifest(args.manifest, args.batch)
    elif args.scroll_directory:
        paths = {}
    else:
        paths = prepare(root / 'samples', args.binary)
    with subprocess.Popen([args.binary, '--internal-strip-benchmark'], text=True,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as child:
        # Load fonts and initialize the common workers before the first timed row.
        warm = root / 'warm.txt'
        warm.write_text('strip warmup\n')
        capture(child, [warm], args)
        measure(child, paths, args, root)
        child.stdin.close()
        if child.wait() != 0:
            raise RuntimeError('Files exited unsuccessfully')


def validate_scroll(parser, args):
    if args.scroll_frames and not 3 <= args.scroll_frames <= 7200:
        parser.error('Use 3–7200 frames for scrolling')
    if args.scroll_directory:
        if args.select != '.' or args.mixed or args.batch != 1 or args.show_missing:
            parser.error('--scroll-directory takes the entire folder without fixture selectors')
        if not args.scroll_frames or not args.scroll_directory.is_dir() or args.scroll_directory.is_symlink():
            parser.error('Use --scroll-directory with an ordinary folder and --scroll-frames')
    elif args.scroll_frames and args.batch == 1 and not args.mixed:
        parser.error('Scrolling needs --mixed, --scroll-directory or a batch of at least two')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, default=BINARY)
    parser.add_argument('--select', default='.', help='Regular expression on sample keys')
    parser.add_argument('--interval-us', type=int, default=0, help='Use 16667 for 60 Hz')
    parser.add_argument('--batch', type=int, choices=range(1, 17), default=1)
    parser.add_argument('--repeat', type=int, default=3)
    parser.add_argument('--redraws', type=int, default=10)
    parser.add_argument('--mixed', action='store_true', help='Display selected keys together')
    parser.add_argument('--scroll-frames', type=int, default=0,
                        help='Scroll down and back in 3–7200 frames at 60 Hz')
    source = parser.add_mutually_exclusive_group()
    source.add_argument('--scroll-directory', type=Path,
                        help='Scroll one entire folder, including hidden samples, with --scroll-frames')
    source.add_argument('--manifest', type=Path,
                        help='JSON mapping keys to paths, or lists of N distinct paths with --batch N')
    parser.add_argument('--show-missing', action='store_true', help='List untested suffixes on stderr')
    args = parser.parse_args()
    if args.repeat < 1 or not 0 <= args.interval_us <= 100000 or not 2 <= args.redraws <= 500:
        parser.error('Require positive repeats, 0–100000 µs intervals, and 2–500 redraws')
    if args.batch != 1 and args.mixed:
        parser.error('Use --batch or --mixed separately')
    validate_scroll(parser, args)
    with tempfile.TemporaryDirectory(prefix='strip-benchmark-', dir=ROOT / 'target') as tmp:
        root = Path(tmp)
        for var in ('CACHE', 'DATA', 'CONFIG'):
            os.environ['XDG_' + var + '_HOME'] = str(root / var.lower())
        try:
            benchmark(args, root)
        except (OSError, ValueError) as error:
            parser.error(str(error))


if __name__ == '__main__':
    main()
