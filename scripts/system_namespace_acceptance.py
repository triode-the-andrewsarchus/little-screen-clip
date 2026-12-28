#!/usr/bin/env python3
"""Preview a namespace and a protected entry belonging to the fixture process."""
import os
from pathlib import Path
from file_manager_acceptance import application_arguments, media_fixture_directory, run_application_acceptance


def exercise(session, root):
    session.observe('01-namespace-strip', ['a-namespace.png', 'Namespace handle', 'Mount namespace'])
    session.hide_shelf()
    x, y = session.word('01-namespace-strip', 'a-namespace.png')
    session.click(x + 32, y + 55)
    session.observe('02-namespace-inspector', ['Namespace handle', 'Namespace descriptor', 'Namespace inode',
                                               'Viewer inode', 'Same inode', 'Mount points', 'Permissions'])
    session.click(*session.word('02-namespace-inspector', 'descriptor', tree=True))
    session.observe('02a-descriptor-field', ['Namespace descriptor', 'mnt'])
    session.key('Escape')
    session.observe('02b-namespace-overview', ['Mount namespace', 'Same inode'])
    session.key('Escape')
    session.observe('03-returned-folder', ['a-namespace.png', 'b-notes.txt', 'c-status', 'thread counts'])
    x, y = session.word('03-returned-folder', 'c-status')
    session.click(x + 32, y + 55)
    session.observe('04-process-entry', ['thread counts', 'Metadata only', 'contents were not read',
                                         f'PID {os.getpid()}', 'Permissions', 'Owner'])
    x, y = session.word('04-process-entry', 'Inspect', tree=True)
    session.click(x + 8, y)
    session.observe('05-owned-process', [f'Process {os.getpid()}', 'Resident memory', 'CPU usage'])
    session.click(*session.word('05-owned-process', 'Back', minimum_y=90))
    session.observe('06-entry-return', ['thread counts', 'contents were not read'])
    session.key('Escape')
    session.observe('07-returned-folder', ['a-namespace.png', 'b-notes.txt', 'c-status'])


def main():
    args = application_arguments(__doc__, Path('target/release/clip-file-manager'))
    output, root = media_fixture_directory(args)
    (root / 'a-namespace.png').symlink_to(f'/proc/{os.getpid()}/ns/mnt')
    (root / 'b-notes.txt').write_text('Ordinary text alongside a namespace handle.\n')
    (root / 'c-status').symlink_to(f'/proc/{os.getpid()}/status')
    return run_application_acceptance(args, output, root, exercise, 'Metadata-only namespace and process entry previews')


if __name__ == '__main__':
    raise SystemExit(main())
