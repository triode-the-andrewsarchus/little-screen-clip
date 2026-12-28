#!/usr/bin/env python3
"""Exercise ordinary-file loop inspection on the private compositor.

Positive attachment and replacement cases use Rust fixtures; this script needs
no privileged loop creation and does not assume that the host has attachments.
"""
from pathlib import Path
import ui_acceptance_capture as private
from file_manager_acceptance import application_arguments, media_fixture_directory, run_application_acceptance


def exercise(session, root):
    session.observe('01-ordinary-file', ['a-image.img', 'b-notes.txt'])
    session.hide_shelf()
    session.observe('01a-mixed', ['a-image.img', 'b-notes.txt', 'Raw binary'])
    x, y = session.word('01a-mixed', 'a-image.img')
    private.run_checked([str(session.pointer), 'right-click', '1280', '800', str(x + 10), str(y)], env=session.env)
    session.observe('02-inspection-action', ['Inspect loop associations'], preserve_pointer=True)
    x, y = session.word('02-inspection-action', 'Inspect')
    session.click(x + 10, y)
    session.observe('03-file-associations', ['File loop associations', 'Loop inventory coverage', 'Block entries', 'Loop entries', 'Backing checks', 'Matches'])
    session.click(*session.word('03-file-associations', 'inventory', tree=True, minimum_y=300))
    session.observe('03a-source', ['Loop inventory coverage', 'Properties', 'matching attachments observed'])
    session.key('Escape')
    session.observe('03b-reset', ['Block entries', 'Backing checks'])
    session.key('Escape')
    session.observe('04-restored-folder', ['a-image.img', 'b-notes.txt'])
    if (root / 'c-loop').is_symlink():
        session.observe('05-loop-row', ['c-loop', 'Loop device'])
        x, y = session.word('05-loop-row', 'c-loop')
        session.click(x + 32, y + 55)
        session.observe('06-loop-inspector', ['Storage topology', 'Loop backing', 'Disk sequence', 'Read only'])
        session.key('Escape')
        session.observe('07-return', ['a-image.img', 'b-notes.txt', 'c-loop'])


def main():
    args = application_arguments(__doc__, Path('target/release/clip-file-manager'))
    output, root = media_fixture_directory(args)
    (root / 'a-image.img').write_bytes(b'\x00' * 4096)
    (root / 'b-notes.txt').write_text('Ordinary file navigation stays available.\n')
    # Only browse a sysfs registration. The disposable metadata helper owns all readings.
    registration = Path('/sys/class/block/loop0')
    if registration.is_dir():
        (root / 'c-loop').symlink_to(registration, target_is_directory=True)
    return run_application_acceptance(args, output, root, exercise, 'ordinary file and loop registration metadata')


if __name__ == '__main__':
    raise SystemExit(main())
