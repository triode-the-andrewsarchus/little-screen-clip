#!/usr/bin/env python3
"""Metadata-only kernel object/control filesystems in private Weston/Niri."""
from pathlib import Path

from file_manager_acceptance import application_arguments, media_fixture_directory, run_application_acceptance


FILESYSTEMS = (
    ('a-config', '/sys/kernel/config', 'Kernel configuration objects', 'creates no objects'),
    ('b-bpf', '/sys/fs/bpf', 'Pinned BPF objects', 'does not acquire object handles'),
    ('c-pstore', '/sys/fs/pstore', 'Persistent kernel records', 'reads no record payloads'),
)


def fixtures(root):
    for name, target, _, _ in FILESYSTEMS:
        (root / name).symlink_to(target, target_is_directory=True)
    (root / 'notes.txt').write_text('Ordinary text next to protected kernel filesystems.\n')


def exercise(session, root):
    names = [name for name, *_ in FILESYSTEMS]
    session.observe('01-filesystem-strips', ['a-config', 'b-bpf', 'Kernel configuration objects', 'Metadata only'],
                    expected_any=['Subdirectories', 'No directory listing'])
    session.hide_shelf()
    previous = '02-mixed-folder'
    session.observe(previous, names)
    for name, _, title, policy in FILESYSTEMS:
        label = name.split('-', 1)[1]
        inspector = f'inspector-{label}'
        session.open_preview_strip(previous, name)
        session.observe(inspector, [title, policy, 'Metadata only', 'Directory mode', 'Effective access'],
                        expected_any=['Directory sample', 'No directory listing'])
        if label == 'config' and 'Directory sample' in (session.output / f'{inspector}.txt').read_text():
            session.click(*session.word(inspector, 'Subdirectories', tree=True, minimum_y=230))
            session.observe('sample-details', ['Inventory coverage', 'regular files', 'symbolic links'])
            session.key('Escape')
            session.observe('sample-return', ['Directory sample', 'Directory links'])
        session.key('Escape')
        previous = f'return-{label}'
        session.observe(previous, names)


def main():
    args = application_arguments(__doc__, Path('target/release/clip-file-manager'))
    output, root = media_fixture_directory(args)
    fixtures(root)
    return run_application_acceptance(args, output, root, exercise,
                                      'Metadata-only configfs, BPF and persistent kernel record previews')


if __name__ == '__main__':
    raise SystemExit(main())
