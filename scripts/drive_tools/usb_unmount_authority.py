"""Exercise retained image jobs when a guest mount requires authorization."""
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from file_manager_acceptance import wait_for
from portable_drive_acceptance import completed, request, status, verify_image_publication
from ui_acceptance_capture import stop_process

ROOT = Path('/work/unmount-authority')
MOUNT = Path('/work/media')
USER = ['setpriv', '--reuid=65534', '--regid=65534', '--clear-groups']


def checked(*args):
    return subprocess.check_output(args, text=True, timeout=10).strip()


def mount_id():
    return checked('findmnt', '--kernel=listmount', '-nro', 'UNIQ-ID', '-M', MOUNT)


@contextmanager
def fixture(build, env, root, *, user=USER):
    endpoint = Path(env['XDG_RUNTIME_DIR']) / 'little-screen-clip.sock'
    with (root / 'fixture.log').open('a') as log:
        proc = subprocess.Popen(
            [*user, build / 'examples/drive_fixture', root / 'state', '--native-image', root / 'backups'],
            env=env, start_new_session=True, stdout=log, stderr=subprocess.STDOUT,
        )
        try:
            wait_for(lambda: endpoint.exists() or proc.poll() is not None, 'native image fixture IPC')
            assert proc.poll() is None, (root / 'fixture.log').read_text()
            yield proc
        finally:
            stop_process(proc)
            endpoint.unlink(missing_ok=True)


def exercise_authorization(build):
    assert os.environ['LITTLE_CLIP_DRIVE_VM'] == '1'
    assert Path('/work/.owned-vm-fixture').is_file()
    assert Path('/proc/sys/kernel/random/boot_id').read_text().strip() != os.environ['LITTLE_CLIP_HOST_BOOT_ID']
    for path in (ROOT, ROOT / 'runtime', ROOT / 'backups'):
        path.mkdir(mode=0o700)
        os.chown(path, 65534, 65534)
    env = dict(os.environ, XDG_RUNTIME_DIR=str(ROOT / 'runtime'), HOME=str(ROOT),
               LITTLE_CLIP_DRIVE_MOUNT_HELPER=str(build / 'clip-drive-mount'))

    with fixture(build, env, ROOT):
        drive, = status(env)['drives']
        device = Path(os.environ['LITTLE_CLIP_DRIVE_TEST_DEVICE'])
        assert drive['device'] == str(device) and drive['mount'] == str(MOUNT)
        original_mount = mount_id()
        for invalid in ('', 'x' * (64 * 1024 + 1)):
            rejected = subprocess.run(
                [build / 'clip-drive-mount', '--unmount-partition'],
                input=invalid, capture_output=True, text=True, timeout=10,
            )
            assert rejected.returncode != 0 and mount_id() == original_mount
        backup = {'Backup': {'drive': drive['id'], 'kind': 'Image', 'restore_mounted': False}}
        reply = request(env, backup)
        refused = completed(env, reply, expected_state='failed')
        assert 'Partition unmount authorization failed' in refused['message'], refused
        assert refused['bytes'] == 0 and refused['partition']['phase'] == 'Unmounting'
        assert refused.get('backup_publication') is None and not status(env)['backups']
        assert mount_id() == original_mount
        print('Automatic unmount refused promptly with the original mount intact')

        print('LITTLE_CLIP_USB_UNPLUG=1')
        sysfs = Path('/sys/class/block') / device.name
        wait_for(lambda: not sysfs.exists(), 'USB partition removal')
        checked('umount', '--lazy', MOUNT)
        checked('udevadm', 'settle', '--timeout=10')
        print('LITTLE_CLIP_USB_REPLUG=1')
        wait_for(device.exists, 'returned USB partition using the same device path')
        checked('udevadm', 'settle', '--timeout=10')
        assert int(checked('blockdev', '--getdiskseq', device)) != drive['disk_sequence']
        assert checked('lsblk', '-dnro', 'PARTUUID', device) == drive['part_uuid']
        checked('mount', '--internal-only', '-t', drive['filesystem'], device, MOUNT)
        replacement = mount_id()
        assert replacement != original_mount

    assert mount_id() == replacement
    with fixture(build, env, ROOT):
        retained = completed(env, reply, expected_state='failed')
        assert retained == refused and not status(env)['backups']
        assert mount_id() == replacement
        print('Returned mount and retained failure verified after restart')

        stale = subprocess.run(
            [build / 'clip-drive-mount', '--unmount-partition'],
            input=json.dumps([drive, int(original_mount)]), capture_output=True, text=True, timeout=10,
        )
        assert stale.returncode != 0 and 'Partition mount changed' in stale.stderr, stale
        assert mount_id() == replacement
        reused_device = subprocess.run(
            [build / 'clip-drive-mount', '--unmount-partition'],
            input=json.dumps([drive, int(replacement)]), capture_output=True, text=True, timeout=10,
        )
        assert reused_device.returncode != 0 and 'Partition lifetime' in reused_device.stderr, reused_device
        assert mount_id() == replacement
        Path('/etc/polkit-1/rules.d/00-exec-test.rules').write_text(
            'polkit.addRule(function(action, subject) {'
            'if (subject.user === "nobody" && action.id === "org.freedesktop.policykit.exec")'
            'return polkit.Result.YES; });'
        )
        # Observe successful policy reload without treating a delayed reload as
        # application failure.
        def allowed():
            probe = subprocess.run(
                [*USER, 'pkexec', '--disable-internal-agent', '/usr/bin/true'],
                capture_output=True, text=True, timeout=5,
            )
            print('Guest authorization probe', probe.returncode, probe.stderr.strip(), flush=True)
            return probe.returncode == 0
        wait_for(allowed, 'guest helper authorization')

        result = completed(env, request(env, backup), timeout_seconds=30)
        image_digest = verify_image_publication(result, ROOT / 'backups' / drive['part_uuid'], drive['capacity'])
        with device.open('rb') as source:
            assert hashlib.file_digest(source, 'sha256').hexdigest() == image_digest
        print('Authorized helper unmounted the current partition and the new image matches')


if __name__ == '__main__':
    exercise_authorization(Path(sys.argv[1]))
