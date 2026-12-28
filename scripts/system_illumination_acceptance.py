#!/usr/bin/env python3
"""LED strips and attributes on private Weston/Niri without changing outputs."""
from pathlib import Path
from file_manager_acceptance import application_arguments, media_fixture_directory, run_application_acceptance


def fixtures(root):
    led = next(device for device in sorted(Path('/sys/class/leds').iterdir())
               if (device / 'brightness').is_file() and (device / 'trigger').is_file())
    (root / 'a-indicator').symlink_to(led, target_is_directory=True)
    (root / 'b-level').symlink_to(led / 'brightness')
    (root / 'c-trigger').symlink_to(led / 'trigger')
    (root / 'notes.txt').write_text('Ordinary file beside LED metadata. No outputs changed.\n')


def exercise(session, root):
    session.observe('01-led-strips', ['a-indicator', 'b-level', 'LED'])
    session.hide_shelf()
    session.observe('02-mixed-folder', ['a-indicator', 'b-level', 'c-trigger', 'notes.txt'])
    x, y = session.word('02-mixed-folder', 'a-indicator')
    session.click(x + 32, y + 55)
    session.observe('03-led-inspector', ['Measurements and limits', 'Reported LED brightness', 'Maximum brightness', 'Selected trigger', 'Trigger/choices'])
    session.click(*session.word('03-led-inspector', 'Trigger/choices', tree=True))
    session.observe('03b-led-choices', ['Selected trigger', 'Trigger/choices', 'available', 'none'])
    session.filter_inspector('trigger')
    session.observe('03-led-trigger-details', ['LED trigger and choices'])
    session.filter_inspector('observation policy')
    session.observe('03-led-policy', ['observation policy', 'read-only observations'])
    session.key('Escape')
    session.key('Escape')
    session.observe('04-browser-return', ['a-indicator', 'b-level', 'c-trigger'])
    x, y = session.word('04-browser-return', 'b-level')
    session.click(x + 16, y, delay=0.05)
    session.click(x + 16, y)
    session.observe('05-level-inspector', ['attribute', 'Measurements and limits', 'Reported LED brightness', 'Maximum brightness'])
    session.key('Escape')
    session.observe('06-final-folder', ['a-indicator', 'b-level', 'notes.txt'])


def main():
    args = application_arguments(__doc__, Path('target/release/clip-file-manager'))
    output, root = media_fixture_directory(args)
    fixtures(root)
    return run_application_acceptance(args, output, root, exercise, 'LED read-only observations')


if __name__ == '__main__':
    raise SystemExit(main())
