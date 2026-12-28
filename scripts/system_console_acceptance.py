#!/usr/bin/env python3
"""Exercise VCS metadata and optionally a denied capture in private Weston/Niri."""
from functools import partial
import os
from pathlib import Path
from file_manager_acceptance import application_arguments, media_fixture_directory, run_application_acceptance


def exercise(session, root, *, passive_only):
    session.observe('01-console-row', ['a-screen', 'VT 1', 'Cell format', 'On request'])
    session.hide_shelf()
    x, y = session.word('01-console-row', 'a-screen')
    session.click(x + 32, y + 55)
    session.observe('02-console-inspector', ['Capture console snapshot', 'Console screen access',
                                             'Unverified', '2 bytes per cell', 'cursor position'])
    if not passive_only:
        x, y = session.word('02-console-inspector', 'Capture', tree=True)
        session.click(x + 10, y)
        session.observe('03-restricted-screen', ['Screen contents restricted', 'VT 1'])
        x, y = session.word('03-restricted-screen', 'Refresh')
        session.click(x + 10, y)
        session.observe('04-metadata-refresh', ['Screen contents restricted', 'Capture console snapshot'])
    session.key('Escape')
    session.observe('05-folder-return', ['a-screen', 'b-notes.txt'])


def main():
    args = application_arguments(
        __doc__, Path('target/release/clip-file-manager'),
        lambda parser: parser.add_argument('--passive-only', action='store_true',
                                           help='Inspect metadata without requesting capture.'))
    output, root = media_fixture_directory(args)
    node = Path('/dev/vcsa1')
    stat = node.stat()
    # This acceptance deliberately chooses a denied node; it never captures host screen bytes.
    groups = set(os.getgroups()) | {os.getgid()}
    if not args.passive_only and (stat.st_uid == os.getuid() or stat.st_gid in groups
                                  or stat.st_mode & 4 or os.access(node, os.R_OK)):
        raise RuntimeError('Requires a root-owned VCSA node unreadable by this user; no permissions are changed')
    (root / 'a-screen').symlink_to(node)
    (root / 'b-notes.txt').write_text('Ordinary text next to console metadata.\n')
    scope = 'Passive VCS metadata' if args.passive_only else 'Passive VCS metadata and explicit restricted capture'
    return run_application_acceptance(args, output, root, partial(exercise, passive_only=args.passive_only), scope)


if __name__ == '__main__':
    raise SystemExit(main())
