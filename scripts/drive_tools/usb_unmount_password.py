"""Real PAM approval, dismissal and prompt-time USB removal in the owned guest."""
from contextlib import ExitStack
import hashlib
import os
from pathlib import Path
import pty
import select
import subprocess
import sys
import time
sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from portable_drive_acceptance import request, status, completed, verify_image_publication
from drive_tools.usb_unmount_authority import checked, mount_id, fixture
from file_manager_acceptance import wait_for
from ui_acceptance_capture import stop_process

USER = ['setpriv', '--reuid=1337', '--regid=1337', '--clear-groups']
ROOT = Path('/work/auth')
MOUNT = Path('/work/media')

def expect_text(master, child, text):
    data = b''
    deadline = time.monotonic() + 20
    while text not in data:
        if child.poll() is not None or time.monotonic() >= deadline:
            raise RuntimeError(f'Agent waiting for {text!r}: {data!r}')
        if select.select([master], [], [], 0.1)[0]:
            data += os.read(master, 8192)
    print(data.decode(errors='replace').strip())

def exercise_password(stack):
    assert os.environ['LITTLE_CLIP_DRIVE_VM'] == '1'
    assert Path('/work/.owned-vm-fixture').is_file()
    assert Path('/proc/sys/kernel/random/boot_id').read_text().strip() != os.environ['LITTLE_CLIP_HOST_BOOT_ID']
    build = Path(sys.argv[1])
    assert sys.argv[2] in ('approve', 'decline', 'hotplug')
    runtime = ROOT / 'runtime'
    backups = ROOT / 'backups'
    for item in (runtime, backups):
        item.mkdir(mode=0o700)
        os.chown(item, 1337, 1337)
    env = dict(os.environ, XDG_RUNTIME_DIR=str(runtime), HOME=str(ROOT), TERM='dumb', LITTLE_CLIP_DRIVE_MOUNT_HELPER=str(build / 'clip-drive-mount'))
    daemon = stack.enter_context(fixture(build, env, ROOT, user=USER))
    drive, = status(env)['drives']
    print('original', drive)
    device = Path(drive['device'])
    sequence = checked('blockdev', '--getdiskseq', str(device))
    old_mount = mount_id()
    master, slave = pty.openpty()
    stack.callback(os.close, master)
    stack.callback(os.close, slave)
    ready, notify = os.pipe()
    try:
        agent = subprocess.Popen(['setsid', '--ctty', *USER, 'pkttyagent', '--process', str(daemon.pid),
                                  '--notify-fd', str(notify)], stdin=slave, stdout=slave, stderr=slave,
                                 env=env, pass_fds=(notify,))
    finally:
        os.close(notify)
    stack.callback(stop_process, agent)
    try:
        assert select.select([ready], [], [], 10)[0] and os.read(ready, 1) == b''
        assert agent.poll() is None
    finally:
        os.close(ready)
    reply = request(env, {'Backup': {'drive': drive['id'], 'kind': 'Image', 'restore_mounted': False}})
    try:
        expect_text(master, agent, b"Password:")
    except Exception:
        print(status(env))
        print((ROOT / "fixture.log").read_text())
        raise
    pending, = status(env)['operations']
    assert pending['id'] == reply['Accepted'] and pending['finished'] is None
    assert pending['partition']['phase'] == 'Unmounting' and pending['bytes'] == 0, pending
    assert mount_id() == old_mount
    outcome = sys.argv[2]
    if outcome == 'decline':
        os.write(master, b'\x03')
        result = completed(env, reply, expected_state='failed')
        assert result['bytes'] == 0 and not status(env)['backups']
        assert mount_id() == old_mount
        print('Dismissed real password prompt with source mount intact')
        return
    replacement = None
    if outcome == 'hotplug':
        print('LITTLE_CLIP_USB_UNPLUG=1', flush=True)
        sysfs = Path('/sys/class/block') / device.name
        wait_for(lambda: not sysfs.exists(), 'USB partition removal')
        checked('umount', '--lazy', str(MOUNT))
        checked('udevadm', 'settle', '--timeout=10')
        print('LITTLE_CLIP_USB_REPLUG=1', flush=True)
        wait_for(device.exists, 'same USB partition path after return')
        checked('udevadm', 'settle', '--timeout=10')
        new_sequence = checked('blockdev', '--getdiskseq', str(device))
        assert new_sequence != sequence
        assert checked('lsblk', '-dnro', 'PARTUUID', str(device)) == drive['part_uuid']
        checked('mount', '--internal-only', '-t', os.environ['LITTLE_CLIP_DRIVE_TEST_FILESYSTEM'], str(device), str(MOUNT))
        replacement = mount_id()
        assert replacement != old_mount
        print('returned', sequence, new_sequence, old_mount, replacement)
        assert status(env)['operations'][0]['finished'] is None
    password = Path(env['LITTLE_CLIP_DRIVE_TEST_PASSWORD_FILE']).read_bytes().strip()
    os.write(master, password + b'\n')
    if outcome == 'hotplug':
        result = completed(env, reply, expected_state='failed')
        assert 'Partition mount changed' in result['message'], result
        assert result['bytes'] == 0 and not status(env)['backups']
        assert mount_id() == replacement, 'returned mount was disturbed'
        print('Password approval rejected the retired mount and preserved the returned mount')
    else:
        result = completed(env, reply, timeout_seconds=30)
        digest = verify_image_publication(result, backups / drive['part_uuid'], drive['capacity'])
        with device.open('rb') as source:
            assert hashlib.file_digest(source, 'sha256').hexdigest() == digest
        print('Real password approval produced a byte-verified partition image')

if __name__ == '__main__':
    with ExitStack() as stack:
        exercise_password(stack)
