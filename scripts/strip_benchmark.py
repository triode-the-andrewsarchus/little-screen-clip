#!/usr/bin/env python3
"""Measure the real Files list without a compositor. See docs/strip-performance-dev.md."""
import argparse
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
    return paths


def capture(child, paths, args):
    request = dict(paths=list(map(str, paths)), interval_us=args.interval_us, redraws=args.redraws)
    if args.scroll_frames and len(paths) > 1:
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
    selected = [(key, path) for key, path in paths.items() if re.search(args.select, key)]
    if not selected:
        raise ValueError('No matching fixtures')
    if args.mixed:
        if len(selected) > 16:
            raise ValueError('Select at most 16 samples for one mixed list')
        yield '+'.join(key for key, _ in selected), [path for _, path in selected]
        return
    for key, path in selected:
        if args.batch == 1:
            yield key, [path]
        else:
            # Clone the whole sample directory to preserve relative resources.
            batch = []
            for i in range(args.batch):
                folder = root / 'batch' / key / str(i)
                shutil.copytree(path.parent, folder)
                batch.append(folder / path.name)
            yield key, batch


def checked_suffixes():
    """Include compound names and keep source aliases separate."""
    inventory = (ROOT / 'docs/file_types-dev.md').read_text()
    return {s.lower() for line in inventory.splitlines() if '[x]' in line
            for s in re.findall(r'`\.([^\s`]+)`', line)}


def suffix_for(path, suffixes):
    name = path.name.lower()
    if re.search(r'\.ms1[0-9]$', name):
        return 'ms1x'
    if re.search(r'\.s(?:[3-9]|[1-9][0-9]+)p$', name):
        return 'snp'
    return max((s for s in suffixes if name.endswith('.' + s)), key=len, default=None)


def measure(paths, args, root):
    suffixes = checked_suffixes()
    missing = suffixes.copy()
    with subprocess.Popen([args.binary, '--internal-strip-benchmark'], text=True,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as child:
        # Load fonts and initialize the common workers before the first timed row.
        warm = root / 'warm.txt'
        warm.write_text('strip warmup\n')
        capture(child, [warm], args)
        for key, files in cases(paths, args, root):
            labels = [suffix_for(p, suffixes) for p in files]
            missing.difference_update(labels)
            suffix = labels if args.mixed else labels[0]
            for trial in range(args.repeat):
                result = capture(child, files, args)
                print(json.dumps(dict(key=key, suffix=suffix, trial=trial, batch=len(files),
                                      interval_us=args.interval_us, **result)), flush=True)
        child.stdin.close()
        if child.wait() != 0:
            raise RuntimeError('Files exited unsuccessfully')
    print(f'Tried {len(suffixes) - len(missing)}/{len(suffixes)} checked suffixes',
          file=sys.stderr)
    if args.show_missing and missing:
        print('Missing', *sorted(missing), file=sys.stderr)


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
                        help='Scroll a mixed list or batch down and back in 3–600 frames at 60 Hz')
    parser.add_argument('--manifest', type=Path, help='Local JSON object mapping keys to paths')
    parser.add_argument('--show-missing', action='store_true', help='List untested suffixes on stderr')
    args = parser.parse_args()
    if args.repeat < 1 or not 0 <= args.interval_us <= 100000 or not 2 <= args.redraws <= 500:
        parser.error('Require positive repeats, 0–100000 µs intervals, and 2–500 redraws')
    if args.batch != 1 and (args.manifest or args.mixed):
        parser.error('Only individual generated fixtures may be duplicated')
    if args.scroll_frames and (not 3 <= args.scroll_frames <= 600
                               or (args.batch == 1 and not args.mixed)):
        parser.error('Use --scroll-frames 3–600 with --mixed or a batch of at least two')
    with tempfile.TemporaryDirectory(prefix='strip-benchmark-', dir=ROOT / 'target') as tmp:
        root = Path(tmp)
        for var in ('CACHE', 'DATA', 'CONFIG'):
            os.environ['XDG_' + var + '_HOME'] = str(root / var.lower())
        if args.manifest:
            paths = {k: Path(v).absolute() for k, v in json.loads(args.manifest.read_text()).items()}
        else:
            paths = prepare(root / 'samples', args.binary)
        measure(paths, args, root)


if __name__ == '__main__':
    main()
