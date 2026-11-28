#!/usr/bin/env python3
"""Exercise image authorization with an installed user unit and a login-session agent."""
from functools import partial
from pathlib import Path
import hashlib
import os
import shutil

import ui_acceptance_capture as private
from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance, wait_for,
)
from portable_drive_acceptance import (
    authorize_image_with_password, click_word, completed, dismiss_completion_notice,
    review_image_for_authorization, status, verify_image_publication, verify_image_refusal, wait_image_authorization,
)

REPOSITORY = Path(__file__).resolve().parent.parent
PROJECT = Path('/work/auth/project')
USER_UNIT = 'little-screen-clip.service'


def prepare(env, children, *, output, root, build_directory):
    project = PROJECT
    login_runtime = Path('/run/user') / str(os.getuid())
    profile = project/'target/debug'
    profile.mkdir(parents=True)
    for name in ('launch.sh', USER_UNIT):
        shutil.copy2(REPOSITORY / name, project / name)
    for name in ('little-clipd', 'clipctl', 'clip-workbench', 'clip-drive-mount', 'clip-media-worker'):
        binary = build_directory / name
        (profile / name).symlink_to(binary)
        assert os.access(profile / name, os.X_OK), binary
    backups = root / 'backups'
    (project / 'config.toml').write_text(
        f'[drives]\nbackup_directory = "{backups}"\n[audio]\nrolling_capture_enabled = false\n'
    )

    manager_env = env | {'HOME': '/work/auth', 'XDG_RUNTIME_DIR': str(login_runtime)}
    manager_env.pop('XDG_CONFIG_HOME', None)
    private.run_checked(['systemctl', '--user', 'start', 'dbus.socket'], env=manager_env, timeout=20)
    manager_env['DBUS_SESSION_BUS_ADDRESS'] = f'unix:path={login_runtime / "bus"}'
    display = private.run_checked(
        ['loginctl', 'show-user', str(os.getuid()), '-p', 'Display', '--value'], env=env,
    ).strip()
    assert display and display == os.environ['XDG_SESSION_ID'], (display, os.environ.get('XDG_SESSION_ID'))
    assert f'session-{display}.scope' in Path('/proc/self/cgroup').read_text()
    print('GUEST_LOGIN_SESSION', display, flush=True)

    dropin = Path('/work/auth/.config/systemd/user/little-screen-clip.service.d')
    dropin.mkdir(parents=True)
    service_env = {
        'XDG_RUNTIME_DIR': env['XDG_RUNTIME_DIR'],
        'WAYLAND_DISPLAY': env['WAYLAND_DISPLAY'],
        'RUST_LOG': 'warn',
        'LITTLE_CLIP_DRIVE_STATE_DIR': str(output / 'daemon-state'),
        'LITTLE_CLIP_RAM_FS_HELPER': str(REPOSITORY / 'target/debug/drive-tools/fuse2fs'),
        'DBUS_SESSION_BUS_ADDRESS': manager_env['DBUS_SESSION_BUS_ADDRESS'],
    }
    (dropin / 'private-fixture.conf').write_text('[Service]\n' + ''.join(
        f'Environment="{key}={value}"\n' for key,value in service_env.items()
    ))
    private.run_checked(['bash', str(project / 'launch.sh'), 'install-service'], env=manager_env, timeout=25)
    private.run_checked(['systemctl', '--user', 'start', USER_UNIT], env=manager_env, timeout=30)
    daemon_pid = private.run_checked(
        ['systemctl', '--user', 'show', USER_UNIT, '-p', 'MainPID', '--value'],
        env=manager_env,
    ).strip()
    cgroup = Path(f'/proc/{daemon_pid}/cgroup').read_text()
    assert cgroup.rstrip().endswith(f'/app.slice/{USER_UNIT}'), cgroup
    assert f'session-{display}.scope' not in cgroup
    (project.parent / 'unit-proof.txt').write_text(f'session={display}\nservice_pid={daemon_pid}\n{cgroup}')
    print('GUEST_INSTALLED_DRIVE_DAEMON', daemon_pid, cgroup.rstrip(), flush=True)
    agent = children.start(
        'session-agent', ['/usr/lib/polkit-kde-authentication-agent-1'],
        env=env | {
            'QT_QPA_PLATFORM': 'wayland',
            'DBUS_SESSION_BUS_ADDRESS': manager_env['DBUS_SESSION_BUS_ADDRESS'],
        },
        cwd=output, log_path=output / 'agent.log',
    )
    trace = Path('/work/authority/agent-register.log')

    def registered_for_login():
        calls = trace.read_text()
        return 'string "unix-session"' in calls and f'string "{display}"' in calls

    wait_for(registered_for_login, 'PolicyKit agent registration for the Wayland login session')
    assert agent.poll() is None


def verify_unmount_refusal(env, job, bucket, drive):
    result = completed(env, {'Accepted': job['id']}, 'failed')
    assert 'Partition unmount authorization failed' in result['message'], result
    assert result['bytes'] == 0 and result['partition']['phase'] == 'Unmounting'
    current = next(d for d in status(env)['drives'] if d['part_uuid'] == drive['part_uuid'])
    assert current['mount'] == drive['mount']
    assert not list(bucket.glob('*.img')) and not (bucket / 'current-image.json').exists()


def exercise_restoration(session, bucket, drive):
    env = session.env
    session.ocr_regions = getattr(session, 'ocr_regions', []) + [
        ('strip-title-authorization.png', (320, 305, 960, 333)),
    ]
    first = None
    for option in ('approve', 'decline'):
        label = 'systemd-mount-' + option
        review = review_image_for_authorization(session, label, mount_label=drive['label'], restore=True)
        click_word(session, review, 'Start')
        job = wait_image_authorization(env, phase='RestoringMount')
        prompt = label + '-password'
        session.observe(prompt, ['Authentication Required', 'Cancel'])
        if option == 'decline':
            click_word(session, prompt, 'Cancel')
            result = completed(env, {'Accepted': job['id']}, 'complete_with_warning')
            assert result['partition']['phase'] == 'MountRestoreFailed', result
            assert 'Partition mount authorization failed' in result['partition']['restore_error'], result
        else:
            authorize_image_with_password(session, job, bucket, drive['capacity'])
            result = completed(env, {'Accepted': job['id']})
            assert result['partition']['phase'] == 'MountRestored', result
            current = next(d for d in status(env)['drives'] if d['id'] == drive['id'])
            marker = Path(current['mount']) / 'restoration.txt'
            assert private.run_checked(['cat', str(marker)], env=env).strip() == 'Retain mounted access for the requesting user'
        digest = verify_image_publication(result, bucket, drive['capacity'])
        if first is None:
            first = (Path(result['backup_publication']['path']), digest)
        with first[0].open('rb') as saved:
            assert hashlib.file_digest(saved, 'sha256').hexdigest() == first[1]
        dismiss_completion_notice(session, label + '-result', 'Back up partition image')
    assert len(list(bucket.glob('*.img'))) == 2


def exercise(session, root):
    env = session.env
    uuid = os.environ['LITTLE_CLIP_DRIVE_TEST_PARTUUID']
    wait_for(lambda: any(drive['part_uuid'] == uuid for drive in status(env)['drives']), 'real drive inventory')
    drive = next(d for d in status(env)['drives'] if d['part_uuid'] == uuid)
    assert drive['label'] == 'DRIVEAUTH' and drive['mount'], drive
    bucket = root / 'backups' / uuid
    if os.environ.get('LITTLE_CLIP_DRIVE_TEST_UNMOUNT_AUTH') == 'mount':
        exercise_restoration(session, bucket, drive)
        return
    unmount_auth = os.environ.get('LITTLE_CLIP_DRIVE_TEST_UNMOUNT_AUTH') == '1'
    for option in ('decline', 'approve'):
        label = 'systemd-' + option
        review = review_image_for_authorization(
            session, label, mount_label=drive['label'], restore=option == 'decline',
        )
        click_word(session, review, 'Start')
        phase = 'Unmounting' if unmount_auth else 'OpeningImage'
        job = wait_image_authorization(env, phase=phase)
        prompt = label + '-password'
        try:
            session.observe(prompt, ['Authentication Required', 'Cancel'] if unmount_auth else
                            ['Authentication Required', 'to open', 'for reading', 'Cancel'])
        except RuntimeError as error:
            raise RuntimeError(f"{error}. Recent drive operations: {status(env)['operations'][:3]!r}") from error
        if option == 'decline':
            click_word(session, prompt, 'Cancel')
            if unmount_auth:
                verify_unmount_refusal(env, job, bucket, drive)
            else:
                verify_image_refusal(env, job, bucket)
            dismiss_completion_notice(session, label + '-result', 'Back up partition image')
        else:
            authorize_image_with_password(session, job, bucket, drive['capacity'])
            session.observe(label + '-result', ['Back up partition image'])


def main():
    assert os.environ.get('LITTLE_CLIP_DRIVE_VM') == '1' and os.getuid() == 1337
    assert Path('/work/.owned-vm-fixture').is_file()
    guest_boot = Path('/proc/sys/kernel/random/boot_id').read_text().strip()
    assert guest_boot != os.environ['LITTLE_CLIP_HOST_BOOT_ID']

    def configure(parser):
        parser.add_argument('--drive-build-dir', required=True, type=Path)

    args = application_arguments(__doc__, REPOSITORY / 'target/debug/clip-file-manager', configure=configure)
    output, root = media_fixture_directory(args)
    (root / 'backups').mkdir()
    return run_application_acceptance(
        args, output, root, exercise,
        'Installed user service discovers the real Wayland login session authentication agent',
        prepare_environment=partial(prepare, output=output, root=root, build_directory=args.drive_build_dir),
    )


if __name__ == '__main__':
    raise SystemExit(main())
