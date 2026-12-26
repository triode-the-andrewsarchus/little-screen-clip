#!/usr/bin/env python3
"""Exercise portable-drive controls and real backend jobs in the private compositor."""
from contextlib import contextmanager
from pathlib import Path
import hashlib
import json
import os
import signal
import select
import subprocess
import socket
import sqlite3
import stat
import csv
import io
from PIL import Image

from file_manager_acceptance import (
    application_arguments, media_fixture_directory, preserve_file_clipboard,
    run_application_acceptance, wait_for,
)
from file_manager_search_controls_acceptance import type_text
from file_manager_search_acceptance import submit
from file_manager_reuse_acceptance import inventory, link_installed_inference
import ui_acceptance_capture as private


def request(env, payload):
    path = Path(env['XDG_RUNTIME_DIR']) / 'little-screen-clip.sock'
    with socket.socket(socket.AF_UNIX) as stream:
        stream.settimeout(5)
        stream.connect(str(path))
        stream.sendall(json.dumps({'Drives': payload}).encode() + b'\n')
        line = stream.makefile('rb').readline(4 * 1024 * 1024)
    reply = json.loads(line)
    if 'Error' in reply:
        raise RuntimeError(reply['Error']['error'])
    return reply['Drives']


def status(env, offset=0):
    return request(env, {'Status': {'offset': offset}})['Status']


def completed(env, reply, expected_state='complete', *, timeout_seconds=20):
    operation = reply['Accepted']
    result = {}
    def ready():
        for item in status(env)['operations']:
            if item['id'] == operation and item['finished'] is not None:
                result.update(item)
                return True
        return False
    wait_for(ready, 'retained drive operation completion', timeout_seconds=timeout_seconds)
    assert result['state'] == expected_state, result
    return result


def right_click(session, shot, word, *, tree=False, last=False):
    point = session.word(shot, word, tree=tree, last=last, required=False)
    if point is None and word.endswith(':'):
        point = session.word(shot, word[:-1], tree=tree, last=last, required=False)
    if point is None:
        raise RuntimeError(f'{shot}: no right-click target {word!r}')
    x, y = point
    private.run_checked([str(session.pointer), 'right-click', *map(str, session.logical_size), str(x + 5), str(y)], env=session.env)


def word_position(session, shot, word, *, tree=False):
    position = session.word(shot, word, tree=tree, required=False) or session.word(shot, word, tree=not tree, required=False)
    if position is None:
        data = private.run_checked(['tesseract', str(session.output / (shot + '-ocr.png')), 'stdout', '--psm', '11', '-c', 'tessedit_create_tsv=1', '-c', 'tessedit_create_txt=0'], env=session.env)
        for item in csv.DictReader(io.StringIO(data), delimiter='\t', quoting=csv.QUOTE_NONE):
            x = int(item['left']) // 3
            if (x < 330) == tree and item['text'].strip().rstrip('.…:;').lower() == word.lower():
                position = (x + 5, (int(item['top']) + int(item['height']) // 2) // 3)
                break
    if position is None:
        # Rounded small buttons can disappear in full-window segmentation.
        for bounds in [(120, 247, 193, 274), (114, 332, 193, 359), (105, 270, 225, 325), (105, 320, 240, 400), (105, 390, 300, 670), (820, 505, 888, 520), (1030, 440, 1184, 526)]:
            crop = session.output / 'drive-button.png'
            with Image.open(session.output / (shot + '.png')) as screen:
                region = screen.crop(bounds)
                region.resize((region.width * 6, region.height * 6)).save(crop)
            data = private.run_checked(['tesseract', str(crop), 'stdout', '--psm', '6', '-c', 'tessedit_create_tsv=1', '-c', 'tessedit_create_txt=0'], env=session.env)
            for item in csv.DictReader(io.StringIO(data), delimiter='\t', quoting=csv.QUOTE_NONE):
                if item['text'].strip().strip('()[]{}|').rstrip('.…:;').lower() == word.lower():
                    position = (bounds[0] + int(item['left']) // 6 + 5, bounds[1] + (int(item['top']) + int(item['height']) // 2) // 6)
                    break
            if position:
                break
    assert position, (shot, word)
    return position


def click_word(session, shot, word, *, tree=False):
    position = word_position(session, shot, word, tree=tree)
    print(f'{shot}: clicking {word!r} at {position[0] + 8},{position[1]}', flush=True)
    session.click(position[0] + 8, position[1])


def drive_menu(session, label, *, mount_label=None):
    shot = label + '-ready'
    expected = ['Portable test drive']
    alternatives = ()
    if mount_label:
        alternatives = (*expected, mount_label)
        expected = []
    visible = session.observe(shot, expected, expected_any=alternatives)
    ram = session.word(shot, 'RAM:', tree=True, required=False)
    if ram:
        session.scroll(270, ram[1], 35)
        visible = session.observe(shot, expected, expected_any=alternatives)
    target = 'Portable'
    if mount_label and 'portabletestdrive' not in ''.join(visible.lower().split()):
        target = mount_label
    right_click(session, shot, target, tree=True, last=True)
    # Let Files process the secondary click at its original position.
    session.observe(label, ['Back up partition', 'Keep in sync', 'Contents catalog'], preserve_pointer=True)


def caption(session, shot, bounds):
    label = session.output / (shot + '-caption-' + str(bounds[1]) + '.png')
    with Image.open(session.output / (shot + '.png')) as screen:
        interior = screen.crop(bounds)
        interior.resize((interior.width * 6, interior.height * 6)).save(label)
    rendered = private.run_checked(['tesseract', str(label), 'stdout', '--psm', '7'], env=session.env)
    return ''.join(character for character in rendered.lower() if character.isalpha())



def assert_address(session, shot, expected):
    with preserve_file_clipboard(session.env):
        session.key('l', 'ctrl')
        session.key('a', 'ctrl')
        session.key('c', 'ctrl')
        actual = private.run_checked(['wl-paste', '--no-newline'], env=session.env)
        session.key('Escape')
    assert actual == str(expected), (shot, actual, expected)
    return actual


def browse_offline_ram(session, ram_path):
    # Full-window OCR can skip dark text on the selected cyan sidebar card.
    session.ocr_regions = [('drive-ram-sidebar-ocr.png', (105, 360, 330, 535))] + getattr(session, 'ocr_regions', [])
    session.observe('ram-mounts', ['Mounts'])
    x, y = session.word('ram-mounts', 'Mounts', tree=True)
    # Opening the drive menu can scroll the RAM row off the top of Mounts.
    session.scroll(x + 155, y + 45, -200)
    session.observe('ram-after-removal', ['RAM:', '(offline)'])
    x, y = (session.word('ram-after-removal', 'RAM:', tree=True, required=False)
            or session.word('ram-after-removal', 'RAM', tree=True))
    session.click(x + 8, y)
    session.scroll_to_visible('ram-browsed-after-removal', ['readme.txt', '(offline)'],
                              attempts=8, position=(1050, 400))
    assert_address(session, 'ram-browsed-after-removal', ram_path)


def click_status_action(session, shot, label):
    # Private fixture geometry, verified against the actual rendered interior.
    bounds = {'Retry': (1041, 448, 1093, 464), 'Dismiss': (1109, 448, 1171, 464)}[label]
    assert caption(session, shot, bounds) == label.lower(), (shot, label)
    session.click((bounds[0] + bounds[2]) // 2, (bounds[1] + bounds[3]) // 2)


def cancel_review(session, shot):
    # Verify the bordered button's interior instead of accepting its frame as text.
    point = session.word(shot, 'Start', tree=True, required=False) or session.word(shot, 'Start', required=False)
    if point is None:
        # Full-window OCR can omit small bordered buttons. The private fixture's
        # settings region retains them; verify Cancel below before clicking.
        bounds = (100, 145, 660, 690)
        controls = session.output / (shot + '-backup-controls.png')
        with Image.open(session.output / (shot + '.png')) as screen:
            region = screen.crop(bounds)
            region.resize((region.width * 3, region.height * 3)).save(controls)
        data = private.run_checked(['tesseract', str(controls), 'stdout', '--psm', '6', '-c', 'tessedit_create_tsv=1', '-c', 'tessedit_create_txt=0'], env=session.env)
        for item in csv.DictReader(io.StringIO(data), delimiter='\t', quoting=csv.QUOTE_NONE):
            if item['text'].strip().strip('|[]').lower() == 'start':
                point = (bounds[0] + int(item['left']) // 3, bounds[1] + (int(item['top']) + int(item['height']) // 2) // 3)
                break
    if point is None:
        raise RuntimeError(f'{shot}: no verified Start button')
    x, y = point
    assert caption(session, shot, (x - 3, y + 43, x + 54, y + 68)) == 'cancel'
    session.click(x + 20, y + 54)
    session.observe(shot + '-closed', ['Mounts'])


def dismiss_completion_notice(session, shot, title):
    session.observe(shot, [title], timeout_seconds=60)
    point = session.word(shot, 'Dismiss', required=False) or session.word(shot, 'Dismiss', tree=True, required=False)
    if point is None:
        # The status dock height follows its message. Its action stays at the
        # right, aligned with the first rendered line rather than a fixed y.
        anchor = title.split()[0]
        _, y = session.word(shot, anchor, required=False, last=True) or session.word(shot, anchor, tree=True, last=True)
        assert caption(session, shot, (1108, y - 12, 1171, y + 12)) == 'dismiss'
        session.click(1140, y)
    else:
        session.click(point[0] + 8, point[1])
    session.observe(shot + '-dismissed', ['Mounts'])


def backup_review(session, backups):
    env = session.env
    session.ocr_regions = [
        ('drive-backup-dialog-ocr.png', (108, 70, 644, 735)),
        ('drive-backup-menu-ocr.png', (306, 450, 475, 775)),
    ] + getattr(session, 'ocr_regions', [])
    drive_menu(session, 'backup-menu')
    click_word(session, 'backup-menu', 'Back', tree=True)
    session.observe('backup-actions', ['As files', 'As partition image'], preserve_pointer=True)
    click_word(session, 'backup-actions', 'As')
    session.observe('backup-directory', ['Choose backup directory', 'Use current folder'])
    x, y = session.word('backup-directory', 'Use', tree=True)
    session.click(x + 70, y - 27)
    type_text(session, str(backups))
    click_word(session, 'backup-directory', 'Continue')
    session.observe('backup-review-cancel', [
        'Review partition backup', 'Available', 'Estimated standalone file data', 'Start backup',
    ])
    assert status(env)['backup_directory'] is None
    assert not status(env)['backups']
    click_word(session, 'backup-review-cancel', 'Temporarily')
    session.observe('backup-review-read-only', ['Close open files', 'original access mode is restored', 'Start backup'])
    cancel_review(session, 'backup-review-read-only')
    assert status(env)['backup_directory'] is None
    assert not status(env)['backups']
    drive_menu(session, 'backup-retry-menu')
    click_word(session, 'backup-retry-menu', 'Back', tree=True)
    session.observe('backup-retry-actions', ['As files', 'As partition image'], preserve_pointer=True)
    click_word(session, 'backup-retry-actions', 'As')
    session.observe('backup-retry-directory', ['Choose backup directory', 'Use current folder'])
    x, y = session.word('backup-retry-directory', 'Use', tree=True)
    session.click(x + 70, y - 27)
    type_text(session, str(backups))
    click_word(session, 'backup-retry-directory', 'Continue')
    identity = ['No partition UUID', 'filesystem UUID', 'Saved identity', 'Backup folder'] if status(env)['drives'][0]['part_uuid'] is None else []
    session.observe('backup-review-start', [
        'Review partition backup', 'Available', 'Estimated standalone file data', 'Start backup',
    ] + identity)
    click_word(session, 'backup-review-start', 'Start')
    wait_for(lambda: bool(status(env)['backups']), 'completed file backup through lazy directory prompt')
    wait_for(lambda: any(job['title'] == 'Back up files' and job['finished'] is not None and job['state'] == 'complete' for job in status(env)['operations']), 'terminal file backup completion')
    wait_for(lambda: status(env)['backup_directory'] == str(backups), 'published backup directory preference')
    dismiss_completion_notice(session, 'backup-completion-notice', 'Back up files')
    saved = status(env)['backups'][0]
    assert Path(status(env)['backup_directory']) == backups

    choose_partition_backup(session, 'image-review')
    session.observe('image-review-cancel', ['Full independent image estimate', 'Mount again after imaging', 'Start backup'])
    assert len(status(env)['backups']) == 1
    cancel_review(session, 'image-review-cancel')
    assert len(status(env)['backups']) == 1

    return saved



def exercise_fallback_identity(session, root, restart_fixture):
    env = session.env
    portable, local, backups = root / 'portable', root / 'local', root / 'backups'
    session.observe('fallback-initial', ['Portable test drive', 'portable', 'local'])
    observed = status(env)
    assert observed['drives'][0]['part_uuid'] is None
    assert observed['drives'][0]['id'] == 'fs:fixture'
    assert not observed['pairs'] and not observed['backups']
    assert observed['backup_directory'] is None
    session.address(local)
    drive_menu(session, 'fallback-sync-menu')
    click_word(session, 'fallback-sync-menu', 'Keep', tree=True)
    session.observe('fallback-sync-actions', ['Pair with a folder'], preserve_pointer=True)
    click_word(session, 'fallback-sync-actions', 'Pair')
    session.observe('fallback-sync-dialog', ['No partition UUID', 'filesystem UUID', 'Saved identity', 'Both folders', 'Use current folder'])
    click_word(session, 'fallback-sync-dialog', 'Use')
    click_word(session, 'fallback-sync-dialog', 'Continue')
    wait_for(lambda: (portable / 'local-only.txt').exists() and (local / 'readme.txt').exists(), 'explicit fallback enrollment union')
    pair = status(env)['pairs'][0]
    assert pair['drive'] == 'fs:fixture'
    dismiss_completion_notice(session, 'fallback-sync-completion', 'Enroll folder sync')
    operation = next(item for item in status(env)['operations'] if item['title'] == 'Enroll folder sync')
    expected_bytes = sum(path.stat().st_size for path in [portable / 'readme.txt', portable / 'many/hidden.txt', local / 'local-only.txt'])
    assert operation['sync_completion'] == {'installed': 4, 'removed': 0, 'bytes': expected_bytes}
    session.observe('fallback-receipts-ready', ['Jobs'])
    click_word(session, 'fallback-receipts-ready', 'Jobs', tree=True)
    session.observe('fallback-receipts', ['Confirmed common writes', '4 installed', '0 removed', f'{expected_bytes} bytes', 'excludes scans and conflict variants'])
    session.key('Escape')
    saved = backup_review(session, backups)
    bucket = backups / 'fs-fixture'
    assert Path(saved['path']).parent == bucket
    assert not (backups / 'portable-test').exists()
    drive_menu(session, 'fallback-browse-menu')
    click_word(session, 'fallback-browse-menu', 'Back', tree=True)
    session.observe('fallback-browse-actions', ['Browse saved'], preserve_pointer=True)
    click_word(session, 'fallback-browse-actions', 'Browse')
    session.observe('fallback-backup-folder', ['current-files.json'])
    assert_address(session, 'fallback-backup-folder', bucket)
    (root / 'portable').rename(root / 'removed-portable')
    wait_for(lambda: not status(env)['drives'], 'fallback removal')
    (local / 'offline-fallback.txt').write_text('saved by filesystem identity')
    (root / 'removed-portable').rename(root / 'portable')
    wait_for(lambda: (portable / 'offline-fallback.txt').exists(), 'fallback reconnect without re-enrollment')
    restart_fixture()
    restored = status(env)
    assert restored['pairs'][0]['id'] == pair['id']
    assert restored['pairs'][0]['drive'] == pair['drive']
    assert restored['backup_directory'] == str(backups)
    completed(env, request(env, {'Backup': {'drive': pair['drive'], 'kind': 'Files', 'restore_mounted': False}}))
    versions = status(env)['backups']
    assert len(versions) == 2
    assert all(Path(version['path']).parent == bucket and version['drive'] == pair['drive'] for version in versions)
    replacement = next(version for version in versions if version['id'] != saved['id'])
    current = json.loads((bucket / 'current-files.json').read_text())
    assert current['id'] == replacement['id'] and current['path'] == replacement['path']
    assert (Path(saved['path']) / 'readme.txt').read_text() == 'original portable contents\n'
    # Inline manifest previews can push the reference file below the viewport.
    session.observe('fallback-after-restart', ['Portable test drive'])
    assert_address(session, 'fallback-after-restart', bucket)


def exercise_backup_review(session, root):
    session.observe('initial', ['Portable test drive', 'portable', 'local'])
    saved = backup_review(session, root / 'backups')
    assert (Path(saved['path']) / 'readme.txt').read_text() == 'original portable contents\n'
    assert not status(session.env)['ram']
    assert not status(session.env)['catalogs']


def choose_partition_backup(session, label, *, mount_label=None, kind="Image"):
    menu = label + '-menu'
    drive_menu(session, menu, mount_label=mount_label)
    click_word(session, menu, 'Back', tree=True)
    actions = label + '-actions'
    session.observe(actions, ['As files', 'As partition image'], preserve_pointer=True)
    if kind == 'Files':
        click_word(session, actions, 'As')
        return
    assert kind == 'Image', kind
    x, y = session.word(actions, 'partition', last=True)
    observed = caption(session, actions, (x - 24, y - 13, x + 137, y + 13))
    assert observed == 'aspartitionimage', (actions, observed)
    session.click(x + 44, y)


def open_drive_jobs(session, jobs):
    session.observe(jobs, ['Mounts'])
    x, y = (session.word(jobs, 'Jobs...', tree=True, required=False)
            or session.word(jobs, 'Jobs…', tree=True, required=False)
            or word_position(session, jobs, 'Jobs', tree=True))
    assert x < 330, (jobs, 'missing sidebar Jobs button')
    session.click(x + 8, y)


def exercise_backup_recovery(session, root, restart):
    env = session.env
    session.observe('ready', ['Portable test drive'])
    initial = status(env)
    config = initial['config'] | {'backup_directory': str(root / 'backups')}
    completed(env, request(env, {'Configure': {'config': config}}))
    backup = {'Backup': {'drive': initial['drives'][0]['id'], 'kind': 'Files', 'restore_mounted': False}}
    completed(env, request(env, backup))
    original = Path(status(env)['backups'][0]['path'])
    pointer = original.parent / 'current-files.json'
    retained = root / 'saved-pointer'
    pointer.rename(retained)
    pointer.mkdir()  # Block atomic publication after the new version is prepared.
    (root / 'portable/readme.txt').write_text('prepared version')
    completed(env, request(env, backup), 'failed')
    restart(abrupt=True)
    wait_for(lambda: status(env)['recovery'], 'blocked publication after restart')
    recovery, = status(env)['recovery']
    prepared = Path(recovery['artifact'])
    assert (prepared / 'readme.txt').read_text() == 'prepared version'
    open_drive_jobs(session, 'recovery-ready')
    session.observe('backup-recovery', ['Prepared backup needs recovery', 'Retained data'])
    session.key('Escape')
    pointer.rmdir()
    retained.rename(pointer)
    restart(abrupt=True)
    wait_for(lambda: not status(env)['recovery'] and len(status(env)['backups']) == 2,
             'automatic publication after restoring access')
    assert json.loads(pointer.read_text())['id'] == recovery['id']
    assert (original / 'readme.txt').read_text() == 'original portable contents\n'
    assert (prepared / 'readme.txt').read_text() == 'prepared version'


def exercise_job_pages(session, root):
    env = session.env
    session.observe('ready', ['Portable test drive'])
    for number in range(101):
        for folder in ['portable', 'local']:
            (root / folder / f'report{number:03}.txt').write_text(folder)
    completed(env, request(env, {'Pair': {'drive': status(env)['drives'][0]['id'],
              'relative': '', 'local': str(root / 'local')}}), timeout_seconds=60)
    first = status(env)
    assert len(first['conflicts']) == 100 and first['next_offset'] == 100
    older, = status(env, 100)['conflicts']
    assert older['complete'] and not older['resolved']
    open_drive_jobs(session, 'pages-ready')
    session.observe('jobs-first', ['Next page', 'Page 1'])
    click_word(session, 'jobs-first', 'Next', tree=True)
    session.observe('jobs-older', ['Page 2', older['path'], 'keep variants'])
    click_word(session, 'jobs-older', 'Acknowledge', tree=True)
    wait_for(lambda: status(env, 100)['conflicts'][0]['resolved'], 'older conflict acknowledgement')
    assert all(not item['resolved'] for item in status(env)['conflicts'])
    for folder in ['portable', 'local']:
        for variant in ['portable', 'local']:
            assert (root / folder / older[variant]).read_text() == variant
    session.observe('jobs-resolved', ['Page 2', 'Previous page'])
    click_word(session, 'jobs-resolved', 'Previous', tree=True)
    session.observe('jobs-returned', ['Page 1', 'Next page', 'keep variants'])


def exercise_backup_progress(session, root):
    env = session.env
    session.observe('initial', ['Portable test drive', 'portable', 'local'])
    initial = status(env)
    config = initial['config'] | {'backup_directory': str(root / 'backups')}
    completed(env, request(env, {'Configure': {'config': config}}))
    dismiss_completion_notice(session, 'backup-configured', 'Drive configuration reloaded')
    backup_request = {'Backup': {
        'drive': initial['drives'][0]['id'], 'kind': 'Files', 'restore_mounted': False,
    }}
    completed(env, request(env, backup_request))
    dismiss_completion_notice(session, 'previous-backup', 'Back up files')
    previous, = status(env)['backups']
    previous_path = Path(previous['path'])
    current = previous_path.parent / 'current-files.json'
    original = (previous_path / 'readme.txt').read_bytes()
    previous_jobs = {job['id'] for job in status(env)['operations']}
    portable = root / 'portable'
    updated = b'changed before cancelling the second backup\n'
    (portable / 'readme.txt').write_bytes(updated)
    (portable / 'z-hold.txt').write_bytes(b'staged file awaiting cancellation\n')
    confirmed_bytes = len(updated) + (portable / 'many/hidden.txt').stat().st_size

    drive_menu(session, 'held-backup-menu')
    click_word(session, 'held-backup-menu', 'Back', tree=True)
    session.observe('held-backup-actions', ['As files', 'As partition image'], preserve_pointer=True)
    click_word(session, 'held-backup-actions', 'As')
    session.observe('held-backup-review', ['Review partition backup', 'Start backup'])
    click_word(session, 'held-backup-review', 'Start')
    active = {}

    def confirm_progress():
        for job in status(env)['operations']:
            stage = job.get('backup_staging') or {}
            if (job['id'] not in previous_jobs and job['title'] == 'Back up files'
                    and job['finished'] is None and stage.get('confirmed_files_and_links') == 2):
                active.update(job)
                return True
        return False

    wait_for(confirm_progress, 'two confirmed writes before the held backup file')
    stage = active['backup_staging']
    assert stage['inventory_complete'] and stage['bytes_written'] == confirmed_bytes, active
    assert json.loads(current.read_text())['id'] == previous['id']
    assert (Path(stage['path']) / 'readme.txt').read_bytes() == updated

    open_drive_jobs(session, 'held-backup-jobs-ready')
    confirmed = ['2 files and links confirmed', f'{confirmed_bytes} bytes written']
    session.observe('held-backup-progress', [
        'Back up files', 'Source inventory', f"{stage['inventory_entries']} entries",
        'File backup staged at', *confirmed, 'Cancel remaining work',
    ])
    click_word(session, 'held-backup-progress', 'Cancel')
    result = completed(env, {'Accepted': active['id']}, 'cancelled')
    wait_for(lambda: 'released its held write after cancellation'
             in (session.output / 'drive-fixture.log').read_text(), 'cancellation released the held write')
    assert result['backup_staging'] == stage, result
    assert not result.get('backup_publication'), result
    assert [item['id'] for item in status(env)['backups']] == [previous['id']]
    assert json.loads(current.read_text())['id'] == previous['id']
    assert (previous_path / 'readme.txt').read_bytes() == original
    assert (Path(stage['path']) / 'readme.txt').read_bytes() == updated
    assert not (Path(stage['path']) / 'z-hold.txt').exists(), 'cancelled file installed in staging'
    session.observe('held-backup-cancelled', ['Back up files', 'cancelled', 'Finished', *confirmed])
    session.key('Escape')

    retry = completed(env, request(env, backup_request))
    version = retry['backup_publication']
    assert version['id'] != previous['id']
    assert json.loads(current.read_text())['id'] == version['id']
    assert (Path(version['path']) / 'readme.txt').read_bytes() == updated
    assert (Path(version['path']) / 'z-hold.txt').read_bytes() == (portable / 'z-hold.txt').read_bytes()
    assert (previous_path / 'readme.txt').read_bytes() == original
    session.observe('held-backup-retried', ['Back up files'])


def exercise_image_progress(session, root):
    env = session.env
    source = Path(env['LITTLE_CLIP_DRIVE_TEST_DEVICE'])
    session.observe('image-initial', ['Portable test drive'])
    drive, = status(env)['drives']
    assert drive['device'] == str(source) and drive['mount']
    assert stat.S_ISBLK(source.stat().st_mode)
    capacity = int(env['LITTLE_CLIP_DRIVE_TEST_CAPACITY'])
    assert drive['capacity'] == capacity

    choose_partition_backup(session, 'live-image')
    review = 'live-image-review'
    session.observe(review, [
        'Full independent image estimate', 'Mount again after imaging', 'Start backup',
    ])
    click_word(session, review, 'Mount')
    session.observe('live-image-restore', ['Mount again after imaging', 'Start backup'])
    click_word(session, 'live-image-restore', 'Start')
    active = {}

    def copy_reached():
        for job in status(env)['operations']:
            partition = job.get('partition') or {}
            if job['finished'] is None and partition.get('phase') == 'CopyingImage' and job['bytes']:
                active.update(job)
                return True
        return False

    wait_for(copy_reached, 'nonzero progress from the held image copy')
    assert active['partition']['unmounted_by_job'] and active['partition']['restore_mounted'], active
    assert 0 < active['bytes'] < capacity, active
    assert not status(env)['backups']

    open_drive_jobs(session, 'live-image-jobs-ready')
    session.observe('live-image-progress', [
        'Back up partition image', 'Copying partition bytes',
        f"Copied {active['bytes']} of {capacity} partition bytes", 'Cancel remaining work',
    ])
    click_word(session, 'live-image-progress', 'Cancel')
    result = completed(env, {'Accepted': active['id']}, 'cancelled')
    assert not result.get('backup_publication'), result
    partition = result['partition']
    restored_text = []
    if partition['phase'] == 'MountRestoreFailed':
        # Some UDisks setups route exFAT to mount.exfat-fuse. The job must
        # retain the cancellation and disclose the changed mounted view.
        assert env['LITTLE_CLIP_DRIVE_TEST_FILESYSTEM'] == 'exfat', result
        assert 'Expected exfat at filesystem root /' in partition['restore_error'], result
        assert 'Found fuseblk at filesystem root /' in partition['restore_error'], result
        restored_text.append('Mounted view differs from the original')
    else:
        assert partition['phase'] == 'MountRestored' and partition['restore_error'] is None, result
    wait_for(lambda: status(env)['drives'][0]['mount'], 'present guest mount after cancellation')
    wait_for(lambda: 'released its held write after cancellation'
             in (session.output / 'drive-fixture.log').read_text(), 'cancellation released the image write')
    bucket = root / 'backups' / drive['part_uuid']
    pointer = bucket / 'current-image.json'
    assert not pointer.exists() and not list(bucket.glob('*.img'))
    assert not list(bucket.glob('.incomplete-image-*'))
    session.observe('live-image-cancelled', ['Back up partition image', 'cancelled', 'Finished', *restored_text])

    retry = completed(env, request(env, {'Backup': {
        'drive': drive['id'], 'kind': 'Image', 'restore_mounted': False,
    }}), timeout_seconds=60)
    digest = verify_image_publication(retry, bucket, capacity)
    wait_for(lambda: status(env)['drives'][0]['mount'] is None, 'unmounted partition after retry')
    with source.open('rb') as original:
        assert hashlib.file_digest(original, 'sha256').hexdigest() == digest
    session.observe('live-image-retried', ['Back up partition image'])


def verify_image_refusal(env, job, bucket):
    result = completed(env, {'Accepted': job['id']}, 'failed')
    assert 'org.freedesktop.UDisks2.Error.NotAuthorized' in result['message'], result
    assert result['partition']['phase'] == 'MountRestored', result
    assert not list(bucket.glob('*.img')) and not (bucket / 'current-image.json').exists()


def verify_image_publication(operation, bucket, capacity):
    version = operation['backup_publication']
    image = Path(version['path'])
    current = json.loads((bucket / 'current-image.json').read_text())
    assert image.parent == bucket and image.stat().st_size == capacity
    assert current['id'] == version['id'] and current['path'] == str(image)
    with image.open('rb') as saved:
        assert hashlib.file_digest(saved, 'sha256').hexdigest() == current['sha256']
    return current['sha256']


def authorize_with_password(session, job, bucket=None, capacity=None):
    env = session.env
    password = Path(env['LITTLE_CLIP_DRIVE_TEST_PASSWORD_FILE']).read_bytes().strip()
    subprocess.run(['wtype', '-'], input=password, env=env, check=True, timeout=5)
    session.key('Return')
    result = completed(env, {'Accepted': job['id']}, timeout_seconds=60)
    if bucket is not None:
        verify_image_publication(result, bucket, capacity)
    return result


def review_image_for_authorization(session, label, *, mount_label=None, restore=False):
    choose_partition_backup(session, label, mount_label=mount_label)
    review = label + '-review'
    session.observe(review, [
        'Full independent image estimate', 'Mount again after imaging', 'Start backup',
    ])
    if restore:
        click_word(session, review, 'Mount')
        session.observe(review, ['Mount again after imaging', 'Start backup'])
    return review


def wait_image_authorization(env, *, phase="OpeningImage"):
    active = {}

    def waiting():
        for item in status(env)['operations']:
            if item['finished'] is None and (item.get('partition') or {}).get('phase') == phase:
                active.update(item)
                return True
        return False

    try:
        wait_for(waiting, f'image job waiting for {phase} authorization')
    except RuntimeError as error:
        raise RuntimeError(f"{error}. Recent drive operations: {status(env)['operations'][:3]!r}") from error
    if phase == 'RestoringMount':
        assert active['bytes'] == active['partition']['drive']['capacity'], active
        assert active['partition']['completed_backup'], active
    else:
        assert active['bytes'] == 0 and not status(env)['backups'], active
    return active


def activate_window(session, process):
    def window():
        windows = private.parse_json(
            private.run_checked([str(session.niri), 'msg', '--json', 'windows'], env=session.env),
            'private compositor windows',
        )
        return next((item for item in windows if item['pid'] == process.pid), None)

    wait_for(window, 'private window mapped')
    private.run_checked(
        [str(session.niri), 'msg', 'action', 'focus-window', '--id', str(window()['id'])],
        env=session.env,
    )
    wait_for(lambda: (window() or {}).get('is_focused'), 'private window focus')


@contextmanager
def authorization_terminal(session, label, daemon):
    env = session.env
    configuration = session.output / 'niri.kdl'
    rule = 'window-rule { match app-id="clip-drive-auth"; open-floating true; }\n'
    if rule not in configuration.read_text():
        with configuration.open('a') as config:
            config.write(rule)
    registration = session.output / (label + '.fifo')
    os.mkfifo(registration, 0o600)
    fd = os.open(registration, os.O_RDONLY | os.O_NONBLOCK)
    try:
        terminal = session.children.start(
            label, ['alacritty', '--title', 'Drive authorization', '--class', 'clip-drive-auth',
                    '-o', 'font.size=15', '-e', '/bin/sh', '-c',
                    'exec 3>"$1"; exec pkttyagent --process "$2" --notify-fd 3',
                    'agent', str(registration), str(daemon.pid)],
            env=env, cwd=session.output, log_path=session.output / (label + '-terminal.log'),
        )
        poll = select.poll()
        poll.register(fd, select.POLLHUP)
        wait_for(lambda: poll.poll(0), 'PolicyKit agent registration')
        activate_window(session, terminal)
    finally:
        os.close(fd)
        registration.unlink(missing_ok=True)

    try:
        yield terminal
    finally:
        private.stop_process(terminal)


def exercise_image_authorization(session, root, daemon):
    env = session.env
    assert os.geteuid() != 0
    drive, = status(env)['drives']
    bucket = root / 'backups' / drive['part_uuid']

    for outcome in ('decline', 'approve'):
        label = 'image-auth-' + outcome
        mount = status(env)['drives'][0]['mount']
        mount_label = Path(mount).name if outcome == 'approve' else None
        review = review_image_for_authorization(
            session, label, mount_label=mount_label, restore=outcome == 'decline',
        )

        with authorization_terminal(session, label, daemon) as terminal:
            activate_window(session, session.process)
            click_word(session, review, 'Start')

            job = wait_image_authorization(env)
            activate_window(session, terminal)
            session.observe(label + '-password', ['Authentication is required', 'Password'])
            if outcome == 'decline':
                session.key('c', 'ctrl')
                verify_image_refusal(env, job, bucket)
            else:
                authorize_with_password(session, job, bucket, drive['capacity'])
        activate_window(session, session.process)
        if outcome == 'decline':
            dismiss_completion_notice(session, label + '-result', 'Back up partition image')
        else:
            session.observe(label + '-result', ['Back up partition image'])


def exercise_read_only_backup(session, root, daemon):
    env = session.env
    assert os.geteuid() != 0
    drive, = status(env)['drives']
    assert stat.S_ISBLK(Path(drive['device']).stat().st_mode)
    original = (Path(drive['mount']) / 'read-only-collection.txt').read_bytes()
    for outcome in ('decline', 'approve'):
        label = 'read-only-' + outcome
        mounted = status(env)['drives'][0]
        choose_partition_backup(session, label, kind='Files', mount_label=Path(mounted['mount']).name)
        review = label + '-review'
        session.observe(review, ['Review partition backup', 'Temporarily mount read-only', 'Start backup'])
        click_word(session, review, 'Temporarily')
        selected = label + '-selected'
        session.observe(selected, ['Close open files', 'original access mode is restored', 'Start backup'])
        with authorization_terminal(session, label, daemon) as terminal:
            activate_window(session, session.process)
            click_word(session, selected, 'Start')
            job = wait_image_authorization(env, phase='Unmounting')
            assert job['title'] == 'Back up files read-only', job
            assert job['partition']['file_mode'] == 'ReadOnly', job
            activate_window(session, terminal)
            session.observe(label + '-password', ['Password'], expected_any=['Authentication is needed', 'Authentication is required'])
            if outcome == 'decline':
                session.key('c', 'ctrl')
                result = completed(env, {'Accepted': job['id']}, 'failed', timeout_seconds=60)
                assert not status(env)['backups'] and not result.get('backup_publication'), result
            else:
                result = authorize_with_password(session, job)
                assert result['partition']['collection_mount'], result
                assert result['partition']['phase'] == 'MountRestored', result
                assert 'verified read-only filesystem collection' in result['message'], result
                saved, = status(env)['backups']
                assert saved['kind'] == 'Files'
                assert (Path(saved['path']) / 'read-only-collection.txt').read_bytes() == original
                with Path(saved['manifest']).open('rb') as manifest:
                    assert hashlib.file_digest(manifest, 'sha256').hexdigest() == saved['manifest_sha256']
                with sqlite3.connect('file:' + saved['manifest'] + '?mode=ro', uri=True) as manifest:
                    consistency, = manifest.execute("SELECT json FROM entities WHERE kind='collection' AND id='consistency'").fetchone()
                    source, = manifest.execute("SELECT json FROM entities WHERE kind='source' AND id='drive'").fetchone()
                assert json.loads(consistency) == 'Read-only filesystem collection; source mount and superblock checked through publication'
                assert json.loads(source)['read_only'] is True
        activate_window(session, session.process)
        wait_for(lambda: bool(status(env)['drives'][0]['mount']), 'restored source access')
        restored = status(env)['drives'][0]
        assert not restored['read_only'], restored
        assert (Path(restored['mount']) / 'read-only-collection.txt').read_bytes() == original
        dismiss_completion_notice(session, label + '-result', 'Back up files read-only')


def exercise_ram_admission(session, root):
    env = session.env
    session.observe('initial', ['Portable test drive', 'portable', 'local'])
    initial = status(env)
    config = initial['config']
    capacity = initial['drives'][0]['drive_capacity']
    assert 0 < capacity < config['ram_capacity_limit']

    def reconfigure(label, **values):
        completed(env, request(env, {'Configure': {'config': config | values}}))
        # Confirm the daemon result in the Files status overlay before testing the menu.
        notice = label + '-settings'
        session.observe(notice, ['Drive configuration reloaded', 'Dismiss'])
        click_word(session, notice, 'Dismiss')

    def check_disabled(label, reason):
        drive_menu(session, label + '-menu')
        action = label + '-action'
        session.observe(action, ['Copy to RAM'], preserve_pointer=True)
        x, y = word_position(session, action, 'RAM', tree=True)
        with session.hover(x + 5, y):
            session.observe(label + '-reason', [reason], preserve_pointer=True, timeout_seconds=60)
        session.click(x + 5, y)
        session.observe(label + '-disabled', ['Copy to RAM'], preserve_pointer=True)
        current = status(env)
        assert not current['ram'], current['ram']
        assert not any(op['title'] == 'Copy to RAM' for op in current['operations'])
        session.click(1050, 210)

    reconfigure('ram-capacity-boundary', ram_capacity_limit=capacity)
    check_disabled('ram-capacity-boundary', 'exceeds the RAM-copy capacity limit')

    reconfigure('ram-memory-limit', ram_capacity_limit=capacity + 1, ram_min_available=1 << 50)
    wait_for(lambda: 'Insufficient available RAM' in (status(env)['ram_unavailable'] or ''),
             'applied low-memory admission')
    check_disabled('ram-memory-limit', 'Insufficient available RAM')

    reconfigure('ram-reenabled', ram_capacity_limit=capacity + 1)
    wait_for(lambda: status(env)['ram_unavailable'] is None, 'restored RAM admission')
    try:
        drive_menu(session, 'ram-reenabled')
        session.observe('ram-reenabled-action', ['Copy to RAM'])
        click_word(session, 'ram-reenabled-action', 'RAM', tree=True)
        wait_for(lambda: any(item['ready'] for item in status(env)['ram']), 'eligible RAM copy')
        ram = status(env)['ram'][0]
        assert (Path(ram['path']) / 'readme.txt').read_bytes() == (
            root / 'portable/readme.txt'
        ).read_bytes()
        session.observe('ram-capacity-copy-complete', ['Copy to RAM'])
    finally:
        for ram in status(env)['ram']:
            completed(env, request(env, {'DiscardRam': {'session': ram['id'], 'confirmed': True}}))


def exercise_ram_pending(session, root, *, restart=None):
    env = session.env
    portable = root / 'portable'
    ram = None
    try:
        drive_menu(session, 'ram-menu')
        session.observe('ram-action', ['Copy to RAM'])
        click_word(session, 'ram-action', 'RAM', tree=True)
        wait_for(lambda: any(item['ready'] for item in status(env)['ram']), 'RAM readiness')
        dismiss_completion_notice(session, 'ram-completion', 'Copy to RAM')
        ram = status(env)['ram'][0]
        ram_path = Path(ram['path'])
        (ram_path / 'readme.txt').write_text('online RAM edit\n')
        wait_for(lambda: (portable / 'readme.txt').read_text() == 'online RAM edit\n', 'online writeback')
        wait_for(lambda: status(env)['ram'][0]['pending'] == {'paths': 0, 'full_check_required': False}, 'acknowledged online edits')
        session.observe('ram-online', ['RAM:', 'pending changes observed'])
        right_click(session, 'ram-online', 'RAM:', tree=True)
        session.observe('ram-online-status', ['Last confirmed drive sync', 'Flush pending changes', 'Save RAM copy elsewhere'], preserve_pointer=True)
        session.click(1050, 210)

        session.address(portable)
        session.observe('ram-source-before-removal', ['readme.txt'])
        portable.rename(root / 'removed-portable')
        wait_for(lambda: not status(env)['ram'][0]['connected'], 'offline status')
        (ram_path / 'readme.txt').write_text('offline RAM edit\n')
        wait_for(lambda: status(env)['ram'][0]['pending']['paths'] >= 1, 'durable observed offline changes')
        before = status(env)['ram'][0]
        session.observe('portable-detached', ['Cannot open'])
        browse_offline_ram(session, ram_path)
        if restart is not None:
            restart(abrupt=True)
            try:
                wait_for(lambda: any(item['id'] == ram['id'] and item['ready']
                                     and item['backing']['mounted']
                                     and os.path.isfile(ram_path / 'readme.txt')
                                     for item in status(env)['ram']), 'recovered offline RAM mount')
            except RuntimeError as error:
                raise RuntimeError(f'{error}: {status(env)["ram"]}') from error
            recovered = status(env)['ram'][0]
            assert not recovered['connected'] and recovered['path'] == str(ram_path), recovered
            assert recovered['last_flushed'] == before['last_flushed'], recovered
            assert recovered['pending']['full_check_required'], recovered
            assert (ram_path / 'readme.txt').read_text() == 'offline RAM edit\n'
            assert not (ram_path / 'lost+found').exists()
            session.key('F5')
            session.observe('ram-recovered-in-files', ['readme.txt', '(offline)', 'full check'])
            assert_address(session, 'ram-recovered-in-files', ram_path)
        session.address(root)
        session.observe('ram-offline', ['offline', 'pending'])
        right_click(session, 'ram-offline', 'RAM:', tree=True)
        session.observe('ram-offline-status', ['Last confirmed drive sync', 'Flush pending changes', 'Save RAM copy elsewhere'], preserve_pointer=True)
        session.click(1050, 210)
        completed(env, request(env, {'SaveRam': {'session': ram['id'], 'destination': str(root / 'saved')}}))
        after = status(env)['ram'][0]
        assert after['last_flushed'] == before['last_flushed']
        assert after['pending']['paths'] >= 1
        assert (Path(after['last_saved']['path']) / 'readme.txt').read_text() == 'offline RAM edit\n'
        dismiss_completion_notice(session, 'ram-export-completion', 'Save RAM copy')
        session.observe('ram-exported-offline', ['offline', 'pending'])
        right_click(session, 'ram-exported-offline', 'RAM:', tree=True)
        session.observe('ram-exported-status', ['Last confirmed drive sync', 'Save RAM copy elsewhere'], preserve_pointer=True)
        session.click(1050, 210)

        (root / 'removed-portable').rename(portable)
        wait_for(lambda: (portable / 'readme.txt').read_text() == 'offline RAM edit\n', 'reconnected writeback')
        wait_for(lambda: status(env)['ram'][0]['pending'] == {'paths': 0, 'full_check_required': False}, 'reconnected acknowledgement')
        assert status(env)['ram'][0]['last_flushed'] >= before['last_flushed']
        session.observe('ram-reconnected', ['pending changes observed'])
        right_click(session, 'ram-reconnected', 'RAM:', tree=True)
        session.observe('ram-reconnected-status', ['Last confirmed drive sync', 'Flush pending changes'], preserve_pointer=True)
        session.click(1050, 210)
    finally:
        if ram:
            completed(env, request(env, {'DiscardRam': {'session': ram['id'], 'confirmed': True}}))


def exercise(session, root):
    env = session.env
    session.ocr_regions = [
        ('drive-confirm-ocr.png', (105, 270, 225, 325)),
        ('drive-dialog-buttons-ocr.png', (105, 230, 305, 380)),
        ('drive-catalog-menu-ocr.png', (305, 670, 475, 770)),
        ('drive-status-ocr.png', (675, 560, 1184, 736)),
    ]
    portable, local, backups = root / 'portable', root / 'local', root / 'backups'
    try:
        initial = session.observe('initial', ['Portable test drive', 'portable', 'local'])
        assert 'Choose backup directory' not in initial
        assert status(env)['backup_directory'] is None
        drive_menu(session, 'drive-menu')
        session.observe('ram-action', ['Copy to RAM'])
        click_word(session, 'ram-action', 'RAM', tree=True)
        wait_for(lambda: any(item['ready'] for item in status(env)['ram']), 'RAM mirror readiness')
        dismiss_completion_notice(session, 'ram-completion-notice', 'Copy to RAM')
        ram = next(item for item in status(env)['ram'] if item['ready'])
        ram_path = Path(ram['path'])
        assert (ram_path / 'readme.txt').read_text() == 'original portable contents\n'
        (ram_path / 'readme.txt').write_text('online RAM edit\n')
        wait_for(lambda: (portable / 'readme.txt').read_text() == 'online RAM edit\n', 'prompt RAM writeback')

        session.address(local)
        session.observe('local-folder', ['local-only.txt'])
        drive_menu(session, 'sync-menu')
        click_word(session, 'sync-menu', 'Keep', tree=True)
        session.observe('sync-actions', ['Pair with a folder'], preserve_pointer=True)
        click_word(session, 'sync-actions', 'Pair')
        session.observe('sync-dialog', ['Both folders', 'Use current folder'])
        click_word(session, 'sync-dialog', 'Use')
        session.observe('sync-destination', ['Use current folder'])
        click_word(session, 'sync-destination', 'Continue')
        wait_for(lambda: (portable / 'local-only.txt').exists() and (local / 'readme.txt').exists(), 'initial union through UI enrollment')
        wait_for(lambda: all(pair['last_success'] is not None for pair in status(env)['pairs']), 'completed initial reconciliation')
        dismiss_completion_notice(session, 'sync-completion-notice', 'Enroll folder sync')
        session.observe('union-complete', ['local-only.txt', 'readme.txt', 'many'])

        saved = backup_review(session, backups)
        assert (Path(saved['path']) / 'readme.txt').read_text() == 'online RAM edit\n'

        session.address(portable)
        session.observe('portable-folder', ['many', 'readme.txt'])
        right_click(session, 'portable-folder', 'many')
        session.observe('folder-menu', ['Catalog / indexing'], preserve_pointer=True)
        click_word(session, 'folder-menu', 'Catalog')
        session.observe('folder-policy', ['Include metadata', 'Allow explicitly configured'])
        click_word(session, 'folder-policy', 'Include')
        click_word(session, 'folder-policy', 'Allow')
        click_word(session, 'folder-policy', 'Save')
        wait_for(lambda: any(rule['relative'] == 'many' and not rule['catalog'] and not rule['index'] for rule in status(env)['rules']), 'independent subtree policy')
        dismiss_completion_notice(session, 'policy-completion-notice', 'Drive settings')
        drive_menu(session, 'catalog-menu')
        click_word(session, 'catalog-menu', 'Contents', tree=True)
        session.observe('catalog-actions', ['Save / update'], preserve_pointer=True)
        click_word(session, 'catalog-actions', 'update')
        session.observe('catalog-review', ['Review contents catalog', 'Maximum entries', 'Start catalog'])
        click_word(session, 'catalog-review', 'Start')
        wait_for(lambda: bool(status(env)['catalogs']), 'saved contents catalog')
        catalog = status(env)['catalogs'][0]
        with sqlite3.connect(Path(env['LITTLE_CLIP_DRIVE_STATE_DIR']) / 'catalogs' / (catalog['id'] + '.sqlite')) as db:
            paths = [bytes(row[0]) for row in db.execute("SELECT path FROM entries WHERE scan='catalog'")]
        assert b'many' in paths and not any(path.startswith(b'many/') for path in paths)
        assert (Path(saved['path']) / 'many/hidden.txt').exists(), 'No-index must not omit backup payloads'

        portable.rename(root / 'removed-portable')
        wait_for(lambda: not status(env)['drives'], 'removal observation')
        assert ram_path.is_dir()
        (ram_path / 'readme.txt').write_text('offline RAM edit\n')
        session.observe('portable-detached', ['Cannot open'])
        browse_offline_ram(session, ram_path)

        completed(env, request(env, {'MountCatalog': {'catalog': catalog['id']}}))
        catalog = next(item for item in status(env)['catalogs'] if item['id'] == catalog['id'])
        mount = Path(catalog['mount'])
        assert (mount / 'readme.txt').read_text() == 'online RAM edit\n'
        session.address(mount)
        # Expanded previews can put these entries in different visible portions.
        session.observe('offline-catalog', ['many', 'Catalog', 'Not catalogued'])
        session.scroll_to_visible('offline-catalog-readable-file', ['readme.txt'],
                                  attempts=8, position=(1050, 400))
        session.address(mount / 'many')
        session.observe('excluded-catalog-folder', ['Cannot open', 'Not catalogued', 'excluded from the saved catalog'])
        session.address(mount)
        session.scroll_to_visible('catalog-after-excluded-navigation', ['many', 'Not catalogued'],
                                  step=-150, attempts=8, position=(1050, 400))
        session.scroll_to_visible('catalog-after-excluded-readable-file', ['readme.txt'],
                                  attempts=8, position=(1050, 400))

        (root / 'removed-portable/readme.txt').write_text('offline portable edit\n')
        (root / 'removed-portable').rename(portable)
        def preservation_complete():
            conflicts = [item for item in status(env)['conflicts'] if item['pair'] == ram['id']]
            return bool(conflicts) and all(item['complete'] for item in conflicts)
        wait_for(preservation_complete, 'completed RAM reconnection conflict preservation')
        conflicts = [item for item in status(env)['conflicts'] if item['pair'] == ram['id']]
        for conflict in conflicts:
            for folder in [portable, ram_path]:
                assert (folder / conflict['portable']).read_text() == 'offline portable edit\n'
                assert (folder / conflict['local']).read_text() == 'offline RAM edit\n'
        dismiss_completion_notice(session, 'reconnected', 'Drive sync conflict')
        open_drive_jobs(session, 'conflict-jobs')
        session.observe('conflict-review', ['Drive operations and conflicts', 'Conflict', 'preserved'])
        session.key('Escape')
        assert not (Path(env['XDG_DATA_HOME']) / 'little-screen-clip/search/index.sqlite').exists()
    finally:
        try:
            snapshot = status(env)
            (session.output / 'drive-status.json').write_text(json.dumps(snapshot, indent=2))
            for item in snapshot['catalogs']:
                if item['mount']:
                    completed(env, request(env, {'UnmountCatalog': {'catalog': item['id']}}))
            for item in snapshot['ram']:
                completed(env, request(env, {'DiscardRam': {'session': item['id'], 'confirmed': True}}))
        except Exception as error:
            (session.output / 'drive-cleanup-error.txt').write_text(str(error))


def mount_catalog_offline(env, root, catalog):
    (root / 'portable').rename(root / 'removed-portable')
    wait_for(lambda: not status(env)['drives'], 'offline catalog source')
    completed(env, request(env, {'MountCatalog': {'catalog': catalog['id']}}))
    current = next(item for item in status(env)['catalogs'] if item['id'] == catalog['id'])
    return Path(current['mount'])


def exercise_catalog_boundary(session, root):
    """Verify exclusion presentation without repeating unrelated storage workflows."""
    env = session.env
    drive = status(env)['drives'][0]['id']
    completed(env, request(env, {'Rule': {'drive': drive, 'relative': 'many', 'catalog': False, 'index': False}}))
    completed(env, request(env, {'Catalog': {'drive': drive}}))
    catalog = status(env)['catalogs'][0]
    mount = mount_catalog_offline(env, root, catalog)
    try:
        session.address(mount)
        text = session.observe('offline-catalog', ['readme.txt', 'many', 'empty', 'Not catalogued'])
        assert 'File changed since enumeration' not in text
        assert list((mount / 'empty').iterdir()) == []
        session.address(mount / 'many')
        session.observe('excluded-catalog-folder', ['Cannot open', 'Not catalogued', 'excluded from the saved catalog'])
        session.address(mount)
        session.observe('catalog-after-excluded-navigation', ['readme.txt', 'many', 'Not catalogued'])
    finally:
        completed(env, request(env, {'UnmountCatalog': {'catalog': catalog['id']}}))


def exercise_catalog_coverage(session, root):
    """An incomplete offline folder must disclose its coverage instead of emptiness."""
    env = session.env
    drive = status(env)['drives'][0]['id']
    config = status(env)['config']
    config['catalog_max_depth'] = 1
    completed(env, request(env, {'Configure': {'config': config}}))
    completed(env, request(env, {'Catalog': {'drive': drive}}))
    catalog = status(env)['catalogs'][0]
    assert not catalog['complete']
    assert catalog['details']['directory']['listing_complete']
    mount = mount_catalog_offline(env, root, catalog)
    try:
        session.address(mount)
        session.observe('partial-catalog-root', ['readme.txt', 'many', 'Partial catalog'])
        session.address(mount / 'many')
        session.observe('incomplete-catalog-folder', ['Cannot open', 'Partial catalog', 'not fully inventoried'])
        click_status_action(session, 'incomplete-catalog-folder', 'Retry')
        session.observe('incomplete-catalog-retry', ['Cannot open', 'Partial catalog'])
        click_status_action(session, 'incomplete-catalog-retry', 'Dismiss')
        session.observe('incomplete-catalog-dismissed', ['readme.txt', 'many', 'Partial catalog'])
        session.address(mount)
        session.observe('partial-catalog-return', ['readme.txt', 'many', 'Partial catalog'])
    finally:
        completed(env, request(env, {'UnmountCatalog': {'catalog': catalog['id']}}))


def exercise_catalog_types(session, root):
    """Saved special files stay inert and visible after the source is removed."""
    env = session.env
    drive = status(env)['drives'][0]['id']
    completed(env, request(env, {'Catalog': {'drive': drive}}))
    catalog = status(env)['catalogs'][0]
    assert catalog['complete'], catalog['coverage']
    mount = mount_catalog_offline(env, root, catalog)
    try:
        session.address(mount)
        text = session.observe('catalog-inert-file-types', ['pipe.ts', 'socket', 'FIFO metadata', 'Socket metadata', 'readme.txt'])
        assert 'Partial catalog' not in text
        session.address(mount / 'root-link')
        session.observe('catalog-root-link', ['pipe.ts', 'socket', 'FIFO metadata', 'Socket metadata'])
        session.address(mount / 'pipe.ts')
        session.observe('catalog-pipe-navigation-refused', ['Cannot open', 'pipe.ts', 'FIFO metadata'])
        session.address(mount)
        session.observe('catalog-types-return', ['pipe.ts', 'socket', 'FIFO metadata', 'Socket metadata'])
    finally:
        completed(env, request(env, {'UnmountCatalog': {'catalog': catalog['id']}}))


def catalog_context_menu(session, name, expected, *, mounted=True):
    # Status notices and ancestor inventories move Mounts after navigation.
    # Refresh and retry only this read-only menu opening if the row moved.
    target = name + '-target'
    def visible():
        text = session.capture_text(name, session.output / (name + '.png'), [])
        action = 'opensavedcatalog' if mounted else 'mountsavedcatalog'
        normalized = ''.join(text.lower().split())
        if action not in normalized or (not mounted and 'unmountsavedcatalog' in normalized):
            return False
        session.observe(name, expected, preserve_pointer=True)
        return True
    def opened():
        if visible():
            return True
        session.observe(target, ['Catalog: Portable test drive'])
        right_click(session, target, 'Catalog:', tree=True)
        return visible()
    wait_for(opened, 'catalog context menu after sidebar movement')


def seed_old_policy_rules(env):
    observed = status(env)['drives'][0]
    drive = observed['id']
    cli = Path(__file__).resolve().parent.parent / 'target/debug/clipctl'
    for relative, catalog, index in [('', False, True), ('many//', True, False)]:
        arguments = [str(cli), 'drives', 'policy', observed['device']]
        if relative:
            arguments.append(relative)
        arguments += ['--catalog', str(catalog).lower(), '--index', str(index).lower()]
        completed(env, json.loads(private.run_checked(arguments, env=env)))
        saved = request(env, {'GetRule': {'drive': drive, 'relative': relative}})['Rule']
        assert saved['drive'] == drive and saved['relative'] == relative.rstrip('/'), saved
        assert (saved['catalog'], saved['index']) == (catalog, index), saved
    for number in range(105):
        completed(env, request(env, {'Rule': {'drive': drive, 'relative': f'old-policy-{number}', 'catalog': True, 'index': True}}))
    assert all(rule['relative'] not in ['', 'many'] for rule in status(env)['rules'])


def save_policy_unchanged(session, name, relative, expected):
    env = session.env
    before = {operation['id'] for operation in status(env)['operations']}
    click_word(session, name, 'Save')
    def saved():
        finished = [operation for operation in status(env)['operations'] if operation['id'] not in before and operation['finished'] is not None]
        if not finished:
            return False
        assert all(operation['state'] == 'complete' for operation in finished), finished
        return True
    wait_for(saved, 'unchanged policy save from the actual editor')
    drive = status(env)['drives'][0]['id']
    rule = request(env, {'GetRule': {'drive': drive, 'relative': relative}})['Rule']
    assert (rule['catalog'], rule['index']) == expected, rule
    session.observe(name + '-notice', ['Drive settings'])
    dismiss_completion_notice(session, name + '-notice', 'Drive settings')


def exercise_policy_editor(session, root):
    """Open saved policies older than the first status page and preserve both flags."""
    session.address(root / 'portable')
    session.observe('policy-editor-source', ['many', 'readme.txt'])
    drive_menu(session, 'policy-drive-menu')
    click_word(session, 'policy-drive-menu', 'Contents', tree=True)
    session.observe('policy-catalog-menu', ['indexing settings'])
    click_word(session, 'policy-catalog-menu', 'settings')
    session.observe('policy-old-root', ['Catalog and indexing policy', 'Include metadata', 'Allow explicitly configured'])
    save_policy_unchanged(session, 'policy-old-root', '', (False, True))
    session.observe('policy-folder-source', ['many', 'readme.txt'])
    right_click(session, 'policy-folder-source', 'many')
    session.observe('policy-folder-actions', ['Catalog / indexing'], preserve_pointer=True)
    click_word(session, 'policy-folder-actions', 'Catalog')
    session.observe('policy-old-folder', ['Catalog and indexing policy', 'Include metadata', 'Allow explicitly configured'])
    save_policy_unchanged(session, 'policy-old-folder', 'many', (True, False))


def exercise_catalog_redaction(session, root):
    """Keep a real FUSE snapshot open while excluding and compacting its metadata."""
    # Exclude the popup border and surrounding list from paragraph OCR.
    session.ocr_regions = [('catalog-menu-interior-ocr.png', (126, 415, 530, 640))]
    env = session.env
    drive = status(env)['drives'][0]['id']
    completed(env, request(env, {'BackupDirectory': {'path': str(root / 'backups')}}))
    completed(env, request(env, {'Backup': {'drive': drive, 'kind': 'Files', 'restore_mounted': False}}))
    backup = status(env)['backups'][0]
    completed(env, request(env, {'Catalog': {'drive': drive}}))
    catalog = status(env)['catalogs'][0]
    completed(env, request(env, {'MountCatalog': {'catalog': catalog['id']}}))
    mount = Path(next(item for item in status(env)['catalogs'] if item['id'] == catalog['id'])['mount'])
    held = (mount / 'many/hidden.txt').open('rb')
    try:
        session.address(root / 'portable')
        session.observe('catalog-source', ['many', 'readme.txt'])
        right_click(session, 'catalog-source', 'many')
        session.observe('catalog-folder-actions', ['Catalog / indexing'], preserve_pointer=True)
        click_word(session, 'catalog-folder-actions', 'Catalog')
        session.observe('catalog-redaction-policy', ['Include metadata', 'removes saved descendant catalog records', 'redaction date'])
        click_word(session, 'catalog-redaction-policy', 'Include')
        click_word(session, 'catalog-redaction-policy', 'Allow')
        click_word(session, 'catalog-redaction-policy', 'Save')
        wait_for(lambda: any(item['pending_redactions'] for item in status(env)['catalogs']), 'durable pending redaction')
        session.observe('catalog-policy-notice', ['Catalog exclusion saved'])
        assert (mount / 'many/hidden.txt').stat().st_size > 0
        catalog_context_menu(session, 'catalog-pending-menu', ['Captured', 'Metadata cleanup pending', 'Unmount saved catalog'])
        click_word(session, 'catalog-pending-menu', 'Open', tree=True)
        session.address(root / 'portable')
        session.observe('catalog-before-release', ['many', 'readme.txt'])
        # A still-open FUSE file keeps the old snapshot busy, without losing its bytes.
        completed(env, request(env, {'UnmountCatalog': {'catalog': catalog['id']}}), expected_state='failed')
        assert held.read() == (root / 'portable/many/hidden.txt').read_bytes()
        assert next(item for item in status(env)['catalogs'] if item['id'] == catalog['id'])['pending_redactions'] > 0
        held.close()
        completed(env, request(env, {'UnmountCatalog': {'catalog': catalog['id']}}))
        wait_for(lambda: any(item['id'] == catalog['id'] and item['pending_redactions'] == 0 and item['redacted'] is not None for item in status(env)['catalogs']), 'redaction after snapshot release')
        updated = next(item for item in status(env)['catalogs'] if item['id'] == catalog['id'])
        assert updated['captured'] == catalog['captured']
        with sqlite3.connect(Path(env['LITTLE_CLIP_DRIVE_STATE_DIR']) / 'catalogs' / (catalog['id'] + '.sqlite')) as db:
            assert db.execute("SELECT count(*) FROM entries WHERE scan='catalog' AND path=?", (b'many/hidden.txt',)).fetchone()[0] == 0
        assert (root / 'portable/many/hidden.txt').is_file()
        assert (Path(backup['path']) / 'many/hidden.txt').is_file()
        completed(env, request(env, {'MountCatalog': {'catalog': catalog['id']}}))
        session.address(mount)
        session.observe('catalog-redacted-view', ['many', 'Not catalogued', 'readme.txt'])
        session.address(root / 'portable')
        session.observe('catalog-redacted-source', ['many', 'readme.txt', 'Catalog: Portable test drive'])
        catalog_context_menu(session, 'catalog-redacted-menu', ['Captured', 'Redacted', 'descendant records removed'])
        click_word(session, 'catalog-redacted-menu', 'Open', tree=True)
    finally:
        held.close()
        session.address(root / 'portable')
        session.observe('catalog-cleanup-source', ['many', 'readme.txt'])
        if any(item['id'] == catalog['id'] and item['mount'] for item in status(env)['catalogs']):
            completed(env, request(env, {'UnmountCatalog': {'catalog': catalog['id']}}))
    exercise_catalog_alias_pending(session, root, catalog)


def exercise_catalog_alias_pending(session, root, catalog):
    """Unknown offline spellings retain their rows and disclose why cleanup waits."""
    env = session.env
    source = root / 'portable'
    offline = root / 'offline-portable'
    source.rename(offline)
    try:
        session.address(root)
        wait_for(lambda: not status(env)['drives'], 'offline source for uncertain catalog alias')
        before = next(item for item in status(env)['catalogs'] if item['id'] == catalog['id'])
        completed(env, request(env, {'Rule': {'drive': catalog['drive'], 'relative': 'MANY', 'catalog': False, 'index': True}}))
        def failed_cleanup():
            current = next(item for item in status(env)['catalogs'] if item['id'] == catalog['id'])
            return current['pending_redactions'] > 0 and 'cleanup remains pending' in (current['redaction_error'] or '')
        wait_for(failed_cleanup, 'explicit uncertain-alias cleanup error')
        current = next(item for item in status(env)['catalogs'] if item['id'] == catalog['id'])
        assert current['entries'] == before['entries'] and current['captured'] == catalog['captured'], current
        catalog_context_menu(session, 'catalog-alias-pending', ['Metadata cleanup pending', 'original source is unavailable or changed'], mounted=False)
        text = (session.output / 'catalog-alias-pending.txt').read_text().lower()
        assert 'unmount this catalog' not in text, text
        session.key('Escape')
        completed(env, request(env, {'Rule': {'drive': catalog['drive'], 'relative': '', 'catalog': False, 'index': True}}))
        wait_for(lambda: any(item['id'] == catalog['id'] and item['root_excluded'] and item['pending_redactions'] == 0 for item in status(env)['catalogs']), 'explicit offline root cleanup including uncertain intents')
        current = next(item for item in status(env)['catalogs'] if item['id'] == catalog['id'])
        assert current['entries'] == 0 and current['captured'] == catalog['captured'], current
        catalog_context_menu(session, 'catalog-alias-cleared', ['0 entries', 'Redacted'], mounted=False)
        text = (session.output / 'catalog-alias-cleared.txt').read_text().lower()
        assert 'metadata cleanup pending' not in text, text
        session.key('Escape')
        assert (offline / 'many/hidden.txt').read_text() == 'Back up and sync this; exclude catalog/index traversal.\n'
    finally:
        offline.rename(source)
        session.address(source)
        session.observe('catalog-alias-source-restored', ['many', 'readme.txt'])


def exercise_storage(session, root):
    """Measure required sync metadata through Jobs with catalogs/indexing excluded."""
    env = session.env
    initial = session.observe('storage-initial', ['Portable test drive', 'Jobs'])
    assert 'Choose backup directory' not in initial
    assert not any(item['title'] == 'Measure local metadata' for item in status(env)['operations'])
    completed(env, request(env, {'Rule': {'drive': 'part:portable-test', 'relative': '', 'catalog': False, 'index': False}}))
    dismiss_completion_notice(session, 'storage-policy-notice', 'Drive settings')
    completed(env, request(env, {'Pair': {'drive': 'part:portable-test', 'relative': '', 'local': str(root / 'local')}}))
    dismiss_completion_notice(session, 'storage-pair-notice', 'Enroll folder sync')
    assert (root / 'local/many/hidden.txt').read_bytes() == (root / 'portable/many/hidden.txt').read_bytes()
    assert not status(env)['catalogs']
    session.observe('storage-jobs-ready', ['Jobs'])
    click_word(session, 'storage-jobs-ready', 'Jobs', tree=True)
    session.observe('storage-before-measure', ['Drive operations and conflicts', 'Measure local metadata', 'operational metadata'])
    assert not any(item['title'] == 'Measure local metadata' for item in status(env)['operations'])
    click_word(session, 'storage-before-measure', 'Measure')
    result = {}
    def measured():
        for item in status(env)['operations']:
            if item['title'] == 'Measure local metadata' and item['finished'] is not None:
                result.update(item)
                return True
        return False
    wait_for(measured, 'explicit local metadata measurement')
    assert result['state'] == 'complete', result
    assert 'Sync baselines: 4 paths' in result['message'], result
    assert 'Saved catalogs (optional): 0 snapshots' in result['message'], result
    session.observe('storage-report', ['Sync baselines', 'Saved catalogs', 'Finished', 'Registry'])
    assert status(env)['backup_directory'] is None
    assert not (Path(env['XDG_DATA_HOME']) / 'little-screen-clip/search/index.sqlite').exists()
    session.key('Escape')

    cli = Path(__file__).resolve().parent.parent / 'target/debug/clipctl'
    reply = json.loads(private.run_checked([str(cli), 'drives', 'storage'], env=env))
    cli_result = completed(env, reply)
    assert cli_result['id'] != result['id']
    assert 'Sync baselines: 4 paths' in cli_result['message'], cli_result


def exercise_catalog_limits(session, root):
    """Review, cancel, reset and explicitly expand this run's bounded capture."""
    env = session.env
    config = status(env)['config']
    config.update(catalog_max_entries=2, catalog_max_bytes=1024 * 1024,
                  catalog_max_depth=8, catalog_timeout_seconds=60, catalog_workers=3)
    completed(env, request(env, {'Configure': {'config': config}}))

    dismiss_completion_notice(session, 'catalog-limits-setup-notice', 'Drive settings')

    def review(name):
        for attempt in range(3):
            # Existing catalog descriptions make this submenu taller and can
            # reposition it above its parent. Retry only opening the review;
            # no capture is submitted until the separately verified Start action.
            if attempt:
                session.click(650, 73)
            drive_menu(session, name + '-menu')
            click_word(session, name + '-menu', 'Contents', tree=True)
            session.observe(name + '-actions', ['Save / update'], preserve_pointer=True)
            # "saved" in the separate mount action can be OCR'd as "Save".
            # The update token identifies only the intended review action.
            click_word(session, name + '-actions', 'update')
            text = session.capture_text(name, session.output / (name + '.png'), ['Review contents catalog'])
            if 'reviewcontentscatalog' in ''.join(text.lower().split()):
                session.observe(name, ['Review contents catalog', 'Maximum entries', 'Database bytes',
                                       'Maximum depth', 'Time limit', '3 independent catalog', 'Start catalog'])
                return
        raise RuntimeError('Could not open the verified catalog review')

    review('catalog-limits-cancel')
    click_word(session, 'catalog-limits-cancel', 'larger')
    session.observe('catalog-limits-expanded-cancel', ['capture only', 'Start catalog'])
    cancel_review(session, 'catalog-limits-expanded-cancel')
    assert not status(env)['catalogs']
    assert status(env)['config'] == config

    review('catalog-limits-reset')
    click_word(session, 'catalog-limits-reset', 'larger')
    session.observe('catalog-limits-reset-expanded', ['Use configured limits'])
    click_word(session, 'catalog-limits-reset-expanded', 'configured')
    session.observe('catalog-limits-reset-ready', ['Start catalog'])
    click_word(session, 'catalog-limits-reset-ready', 'Start')
    wait_for(lambda: bool(status(env)['catalogs']), 'limited capture after resetting review')
    limited = status(env)['catalogs'][0]
    assert not limited['complete'] and limited['entries'] <= 2, limited
    assert limited['limits'] == dict(entries=2, bytes=1024 * 1024, depth=8, timeout_seconds=60)
    dismiss_completion_notice(session, 'catalog-limits-limited-notice', 'Save contents catalog')

    review('catalog-limits-start')
    click_word(session, 'catalog-limits-start', 'larger')
    session.observe('catalog-limits-expanded-ready', ['Start catalog'])
    click_word(session, 'catalog-limits-expanded-ready', 'Start')
    wait_for(lambda: len(status(env)['catalogs']) == 2, 'explicit larger metadata capture')
    expanded = next(item for item in status(env)['catalogs'] if item['id'] != limited['id'])
    assert expanded['complete'], expanded
    assert expanded['limits'] == dict(entries=8, bytes=4 * 1024 * 1024, depth=16, timeout_seconds=180)
    assert status(env)['config'] == config
    assert all(item['mount'] is None for item in status(env)['catalogs'])
    assert (root / 'portable/many/hidden.txt').is_file()
    session.observe('catalog-limits-completed', ['Catalog:', 'Portable test drive'])


def exercise_search_policy(session, root, indexed=False):
    """An active search drops an excluded result and resumes when the rule clears."""
    env = session.env
    source = root / 'portable'
    paths = {
        source / 'anchor.txt': 'Violet lighthouse guides the anchored ships.\n',
        source / 'many/beacon.txt': 'Violet lighthouse illuminates the hidden beacon.\n',
    }
    for path, content in paths.items():
        path.write_text(content)
    session.address(source)
    session.observe('search-policy-source', ['anchor.txt', 'many'])
    if indexed:
        session.click(993, 118)  # Index in the fixed private desktop toolbar.
        session.key('Escape')
        index = Path(env['XDG_DATA_HOME']) / 'little-screen-clip/search/index.sqlite'
        _, indexed_paths, vectors = inventory(index)
        assert set(indexed_paths) == {str(path) for path in paths} and vectors >= 2
    operator = 'emb' if indexed else 'content'
    evidence = ['Semantic candidates', 'Keyword match'] if indexed else ['Content match']
    submit(session, f':{operator}:"violet lighthouse";scope:recursive')
    session.observe('search-policy-before', ['anchor.txt', 'beacon.txt', '2 matching entries', *evidence])

    def set_indexing(enabled):
        completed(env, request(env, {'Rule': {
            'drive': 'part:portable-test', 'relative': 'many',
            'catalog': True, 'index': enabled,
        }}))

    set_indexing(False)
    observed = session.observe('search-policy-excluded', ['anchor.txt', '1 matching entries', *evidence])
    assert 'beacon.txt' not in ''.join(observed.lower().split()), observed
    assert 'hidden beacon' not in observed.lower(), observed
    set_indexing(True)
    session.observe('search-policy-restored', ['anchor.txt', 'beacon.txt', '2 matching entries', *evidence])
    assert all(path.read_text() == content for path, content in paths.items())


def main():
    repository = Path(__file__).resolve().parent.parent
    fixture = {}
    scenarios = {
        'backup-review-only': (exercise_backup_review,
            'Backup review: lazy selection, cancellation, file backup publication and image review'),
        'backup-recovery-only': (lambda session, root: exercise_backup_recovery(session, root, fixture['restart']),
            'Retained backup publication and automatic recovery across abrupt restarts'),
        'job-pages-only': (exercise_job_pages,
            'Review and acknowledge an older conflict without affecting current conflicts'),
        'backup-progress-only': (exercise_backup_progress,
            'Live file-backup progress, cancellation with retained staging, and verified retry'),
        'image-progress-only': (exercise_image_progress,
            'Live partition imaging in the disposable VM, cancellation with remount, and byte-verified retry'),
        'read-only-backup-only': (lambda session, root: exercise_read_only_backup(session, root, fixture['process']),
            'Reviewed read-only file collection with PAM dismissal, approval, manifest proof and restored writable access'),
        'image-authorization-only': (lambda session, root: exercise_image_authorization(session, root, fixture['process']),
            'PolicyKit password dismissal and approval from the Files partition-image workflow'),
        'fallback-identity-only': (lambda session, root: exercise_fallback_identity(session, root, fixture['restart']),
            'Filesystem UUID fallback disclosure, explicit pairing, lazy backup, exact backup browsing and persistent restart identity'),
        'catalog-boundary-only': (exercise_catalog_boundary,
            'Offline catalog exclusion labels, empty folders and navigation errors'),
        'catalog-coverage-only': (exercise_catalog_coverage,
            'Offline partial catalog labels, typed directory coverage and incomplete-folder navigation errors'),
        'catalog-types-only': (exercise_catalog_types,
            'Offline special-file metadata labels, inert FIFO/socket entries and internal symlinks'),
        'catalog-redaction-only': (exercise_catalog_redaction,
            'Catalog reader retention, redaction dates, offline alias errors and explicit whole-drive cleanup'),
        'policy-editor-only': (exercise_policy_editor,
            'Whole-drive and folder policy lookup beyond status pagination without resetting saved flags'),
        'ram-admission-only': (exercise_ram_admission,
            'Disabled RAM-copy explanations at the capacity and memory limits, followed by a successful eligible copy'),
        'ram-pending-only': (exercise_ram_pending,
            'RAM pending changes and confirmed drive sync across removal, export and reconnect'),
        'ram-recovery-only': (lambda session, root: exercise_ram_pending(session, root, restart=fixture['restart']),
            'Offline RAM browsing, pending edits and confirmed writeback after abrupt daemon restart'),
        'catalog-limits-only': (exercise_catalog_limits,
            'Per-run catalog review, cancellation, configured-limit reset and explicit larger capture without changing defaults'),
        'storage-only': (exercise_storage,
            'Explicit Jobs measurement separates sync baselines from optional catalogs without enabling indexing'),
        'search-policy-only': (exercise_search_policy,
            'Active search refresh after adding and removing a drive indexing exclusion'),
        'indexed-search-policy-only': (lambda session, root: exercise_search_policy(session, root, indexed=True),
            'Active semantic search refresh after adding and removing a drive indexing exclusion'),
    }

    def configure(parser):
        parser.add_argument('--drive-build-dir', type=Path, default=repository / 'target/debug',
                            help='Build directory containing clip-drive-mount and examples/drive_fixture')
        group = parser.add_mutually_exclusive_group()
        for name in scenarios:
            group.add_argument('--' + name, dest='scenario', action='store_const', const=name)
    args = application_arguments(__doc__, repository / 'target/debug/clip-file-manager', configure=configure)
    indexed = args.scenario == 'indexed-search-policy-only'
    authorize_partition = args.scenario in {'image-authorization-only', 'read-only-backup-only'}
    native_partition = args.scenario == 'image-progress-only' or authorize_partition
    if native_partition:
        local_boot = Path('/proc/sys/kernel/random/boot_id').read_text().strip()
        if (os.environ.get('LITTLE_CLIP_DRIVE_VM') != '1'
                or not Path('/work/.owned-vm-fixture').is_file()
                or local_boot == os.environ['LITTLE_CLIP_HOST_BOOT_ID']):
            raise RuntimeError('The native partition scenario requires the disposable drive guest')
    output, root = media_fixture_directory(args)
    for name in ['portable', 'local', 'backups']:
        (root / name).mkdir()
    (root / 'portable/many').mkdir()
    if not indexed:
        (root / 'portable/readme.txt').write_text('original portable contents\n')
        (root / 'portable/many/hidden.txt').write_text('Back up and sync this; exclude catalog/index traversal.\n')
    if args.scenario == 'catalog-boundary-only':
        (root / 'portable/empty').mkdir()
    if args.scenario == 'catalog-types-only':
        os.mkfifo(root / 'portable/pipe.ts')
        with socket.socket(socket.AF_UNIX) as listener:
            listener.bind(str(root / 'portable/socket'))
        (root / 'portable/root-link').symlink_to('.')
    (root / 'local/local-only.txt').write_text('Union merge keeps this file.\n')
    fixture_args = [str(root / 'portable')]
    if args.scenario == 'fallback-identity-only':
        fixture_args.append('--filesystem-identity')
    elif args.scenario == 'backup-progress-only':
        bucket = root / 'backups/portable-test'
        bucket.mkdir()
        fixture_args.extend(['--hold-backup', str(bucket), 'z-hold.txt'])
    elif authorize_partition:
        fixture_args = ['--native-image', str(root / 'backups')]
    elif native_partition:
        bucket = root / 'backups' / os.environ['LITTLE_CLIP_DRIVE_TEST_PARTUUID']
        bucket.mkdir()
        fixture_args = ['--hold-image', str(bucket)]

    def prepare(env, children):
        state = output / 'drive-state'
        env['LITTLE_CLIP_DRIVE_STATE_DIR'] = str(state)
        drive_build = args.drive_build_dir.resolve()
        env['LITTLE_CLIP_DRIVE_MOUNT_HELPER'] = str(drive_build / 'clip-drive-mount')
        if indexed:
            link_installed_inference(Path(env['XDG_DATA_HOME']) / 'little-screen-clip/search/index.sqlite')
        arguments = [str(drive_build / 'examples/drive_fixture'), str(state), *fixture_args]
        fixture['process'] = children.start('drive-fixture', arguments, env=env, cwd=output, log_path=output / 'drive-fixture.log')
        def restart(*, abrupt=False):
            old = fixture['process']
            if abrupt:
                old.kill()
                assert old.wait(timeout=20) == -signal.SIGKILL
            else:
                old.terminate()
                assert old.wait(timeout=20) == 0
            endpoint = Path(env['XDG_RUNTIME_DIR']) / 'little-screen-clip.sock'
            endpoint.unlink(missing_ok=True)
            fixture['process'] = children.start('drive-fixture', arguments, env=env, cwd=output, log_path=output / 'drive-fixture-restarted.log')
            wait_for(endpoint.exists, 'restarted owned drive fixture IPC')
        fixture['restart'] = restart
        wait_for(lambda: (Path(env['XDG_RUNTIME_DIR']) / 'little-screen-clip.sock').exists(), 'owned drive fixture IPC')
        if args.scenario == 'policy-editor-only':
            seed_old_policy_rules(env)
    scenario, scope = scenarios.get(args.scenario, (exercise,
        'Drive context menus, RAM writeback, union enrollment, lazy backups, subtree exclusions, offline FUSE and preserved conflicts'))
    return run_application_acceptance(args, output, root, scenario, scope, prepare_environment=prepare)


if __name__ == '__main__':
    raise SystemExit(main())
