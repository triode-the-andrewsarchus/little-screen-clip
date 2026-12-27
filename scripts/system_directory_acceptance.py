#!/usr/bin/env python3
"""Identity-scoped sysfs summaries on the private Weston/Niri runner."""
from pathlib import Path
from file_manager_acceptance import application_arguments, media_fixture_directory, run_application_acceptance


def fixtures(root):
    for name, target in [
        ('a-buses', '/sys/bus'), ('b-classes', '/sys/class'), ('c-power', '/sys/power'),
        ('d-mappings', '/sys/dev/char'), ('e-children', '/sys/devices/platform'), ('f-kernel', '/sys'),
    ]:
        (root / name).symlink_to(target, target_is_directory=True)
    (root / 'notes.txt').write_text('Ordinary text alongside bounded sysfs summaries.\n')


def drill_down(session):
    session.click(*session.word('inspector-buses', 'usb', tree=True, minimum_y=275))
    session.observe('usb-bus', ['Bus registrations', 'Registered device names', 'Driver directories'])
    session.click(*session.word('usb-bus', 'Driver', tree=True, minimum_y=270, last=True))
    session.observe('usb-drivers', ['Registered drivers', 'verified device bindings'])
    # The unchanged inspector header can disappear from sparse OCR in Dark.
    # Its Back button is distinct from Back to folder on the row above.
    back = session.word('usb-drivers', 'Back', minimum_y=90, required=False) or (1100, 117)
    session.click(*back)
    session.observe('usb-return', ['Bus registrations', 'Driver directories'])
    session.click(*back)
    session.observe('buses-return', ['Bus registration inventory', 'Most drivers'])


def exercise(session, root):
    session.observe('01-directory-strips', ['a-buses', 'b-classes', 'Bus registration inventory'])
    session.hide_shelf()
    session.observe('02-mixed-folder', ['a-buses', 'b-classes', 'c-power'])
    previous = '02-mixed-folder'
    for name, label, expected in [
        ('a-buses', 'buses', ['Bus registration inventory', 'usb', 'Registered device names', 'Driver directories', 'Most drivers']),
        ('b-classes', 'classes', ['Functional device classes', 'drm', 'net', 'Class member names', 'Most names']),
        ('c-power', 'power', ['System sleep configuration', 'Supported system sleep states', 'Configured suspend mode', 'Configured hibernation method', 'No power transition']),
        ('d-mappings', 'mappings', ['Character device-number mappings', 'major/minor mappings', 'verified access-node']),
    ]:
        x, y = session.word(previous, name)
        session.click(x + 32, y + 55)
        session.observe(f'inspector-{label}', expected)
        if label == 'buses':
            drill_down(session)
        session.key('Escape')
        previous = f'return-{label}'
        session.observe(previous, ['a-buses', 'b-classes', 'c-power', 'd-mappings'])
    session.scroll_to_visible('03-child-row', ['e-children'], step=150, attempts=5)
    x, y = session.word('03-child-row', 'e-children')
    session.click(x + 32, y + 55)
    session.observe('04-child-inventory', ['Child device inventory', 'directly registered children', 'non-atomic', 'registration snapshot'])
    session.key('Escape')
    session.scroll_to_visible('05-child-return', ['Folders', 'e-children', 'f-kernel', 'notes.txt'], step=150, attempts=5)
    x, y = session.word('05-child-return', 'f-kernel')
    session.click(x + 32, y + 55)
    session.observe('06-sys-root', ['Kernel objects and subsystems', 'Bus registration inventory', 'Functional device classes', 'Kernel module inventory'])
    session.key('Escape')
    session.observe('07-final-folder', ['e-children', 'f-kernel', 'notes.txt'])


def main():
    args = application_arguments(__doc__, Path('target/release/clip-file-manager'))
    output, root = media_fixture_directory(args)
    fixtures(root)
    return run_application_acceptance(args, output, root, exercise, 'Bus/class registration summaries and passive sleep configuration')


if __name__ == '__main__':
    raise SystemExit(main())
