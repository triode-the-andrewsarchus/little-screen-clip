#!/usr/bin/env python3
"""Refresh the two timing columns in the format tracker from the detailed strip budget."""
from collections import defaultdict
import csv
import io
from pathlib import Path

DOCS = Path(__file__).resolve().parents[1] / 'docs'
TRACKER = DOCS / 'file_types-dev.csv'
BUDGET = DOCS / 'strip-budget-dev.csv'

# Some fixtures exercise a named file even though the benchmark logged its suffix.
NAMES = {
    'folders': 'Folder/', 'minecraft': 'level.dat', 'colmap': 'points3D.txt',
    'chrome-trace': 'trace.json', 'limine': 'limine.conf', 'elf-core': 'core.*',
    'perf-data': 'perf.data', 'system-map': 'System.map', 'arm-image': 'Image',
    'riscv-image': 'Image', 'uboot': 'u-boot', 'initrd': 'initrd', 'initramfs': 'initramfs',
}

# A suffix alone cannot distinguish these fixtures. Keep their reader identities
# independent of the Files category so adding a second use of a suffix never copies timings across formats.
FORMATS = {
    'extra-raw': 'Circuit simulation', 'extra-cap': 'Packet capture',
    'dts': 'Hardware description', 'disk-image': 'Disk image',
    'character-card': 'Character card', 'extra-webp': 'Character card',
    'workflow-png': 'ComfyUI workflow', 'workflow': 'ComfyUI workflow',
    'node-red': 'Node-RED workflow', 'n8n': 'n8n workflow',
    'extra-tif': 'Image', 'raster': 'Image',
    'graymap': 'Image', 'mpc-program': 'Sampler program', 'midi-program': 'MIDI program',
    'extra-wfm': 'Oscilloscope', 'extra-trc': 'Oscilloscope', 'scope': 'Oscilloscope',
    'brushes': 'Brush', 'extra-ase': 'Color', 'hls': 'Streaming media',
    'playlist': 'Playlist', 'extra-m3u': 'Playlist', 'pdf': 'Document', 'text': 'Text',
    'extra-log': 'CAN capture', 'extra-trace': 'CAN capture', 'extra-asc': 'CAN capture',
    'markdown': 'Markup', 'license': 'License', 'timing': 'Diagram',
    'source-json': 'Structured data', 'source-json5': 'Structured data',
    'source-xml': 'Structured data', 'source-asm': 'Code', 'alias-exs': 'Code',
    'source-scala': 'Code', 'scala-tuning': 'Tuning', 'source-ts': 'Code',
    'alias-mts': 'Code', 'alias-edn': 'Code', 'source-bf': 'Code',
    'orbits': 'Trajectory', 'radio': 'Radio programming', 'sheet': 'Spreadsheet',
    'extra-glb': '3D model', 'gaussian': 'Gaussian splat', 'extra-plt': 'Manufacturing',
    'extra-dsn': 'PCB manufacturing', 'extra-tgz': 'PCB manufacturing',
    'archives': 'Archive', 'extra-tar': 'Archive', 'generated-tar.gz': 'Archive',
    'extra-sub': 'Pulse capture', 'binary': 'Binary', 'email': 'Mail',
}

# These samples contained plain text. They did not exercise a diagram renderer.
TEXT_ONLY = {'alias-bob', 'alias-diag', 'source-dsl', 'source-mmd',
             'source-c4plantuml', 'source-vega-lite'}


def read_csv(path):
    with path.open(encoding='utf-8-sig', newline='') as stream:
        reader = csv.DictReader(stream, strict=True)
        rows = list(reader)
    if not rows or len(set(reader.fieldnames)) != len(reader.fieldnames):
        raise ValueError(f'Empty data or duplicate column in {path}')
    for row in rows:
        if None in row or None in row.values():
            raise ValueError(f'Unexpected column count in {path}: {row}')
    return rows


def timings(rows, measurements):
    """Match each sample to one supported row. Keep both values from the slower first open."""
    by_name = defaultdict(list)
    for row in rows:
        if row['File strip'] == 'TRUE':
            by_name[row['Extension'].lower()].append(row['Format'])

    result = {}
    for sample in measurements:
        case = sample['case']
        if case in TEXT_ONLY and sample['reader'] == 'Text':
            continue
        name = NAMES.get(case, '.' + sample['suffix'] if sample['suffix'] else case).lower()
        options = by_name[name]
        if case in FORMATS:
            options = [fmt for fmt in options if fmt == FORMATS[case]]
        if len(options) != 1:
            raise ValueError(f'Check the tracker mapping for {case!r} ({name!r}, {options})')
        key = options[0], name
        pair = sample['first_ms'], sample['settled_ms']
        if key not in result or float(pair[0]) > float(result[key][0]):
            result[key] = pair
    return result


def refresh(rows, measurements):
    expected = timings(rows, measurements)
    for row in rows:
        key = row['Format'], row['Extension'].lower()
        row['first_ms'], row['settled_ms'] = expected.get(key, ('', ''))
    return len(expected)


def main():
    rows = read_csv(TRACKER)
    count = refresh(rows, read_csv(BUDGET))
    stream = io.StringIO()
    writer = csv.DictWriter(stream, fieldnames=rows[0], lineterminator='\n')
    writer.writeheader()
    writer.writerows(rows)
    content = stream.getvalue().encode('utf-8')
    if content != TRACKER.read_bytes():
        TRACKER.write_bytes(content)
    print(f'{count} of {len(rows)} formats have strip timings.')


if __name__ == '__main__':
    main()
