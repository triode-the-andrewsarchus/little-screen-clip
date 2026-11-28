#!/usr/bin/env python3
"""Run owned drive fixtures in a guest with read-only host code/tools and no network.

Requires QEMU, KVM (or explicit --accel tcg), a kernel with matching installed
modules, and a static BusyBox including mount/insmod. This never mounts a host
filesystem or attaches host block devices. Writable media normally live in guest
RAM; an explicitly supplied owned regular disk file can retain reboot fixtures.
"""
import argparse
import contextlib
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import stat
import tempfile
from drive_tools.hotplug import UsbHotplug

MODULES = (
    'virtio_pci', 'virtio_blk', '9pnet_virtio', '9p', 'loop', 'vfat',
    'exfat', 'ntfs3', 'nls_cp437', 'nls_iso8859_1', 'nls_utf8', 'fuse',
)
APPLETS = ('sh', 'mount', 'mkdir', 'insmod', 'cat', 'poweroff')


def copy_modules(root, release, selected_modules=MODULES):
    """Copy ordered module dependencies without loading anything on the host."""
    copied = set()
    names = []
    for module in selected_modules:
        result = subprocess.run(
            ['modprobe', '--show-depends', '--set-version', release, module],
            check=True, capture_output=True, text=True,
        )
        for line in result.stdout.splitlines():
            if not line.startswith('insmod '):
                continue
            source = Path(line.split()[1])
            if source in copied:
                continue
            copied.add(source)
            name = source.name.removesuffix('.zst')
            target = root / 'modules' / name
            with target.open('wb') as output:
                subprocess.run(['zstd', '-d', '-c', str(source)], stdout=output, check=True)
            names.append('/modules/' + name)
    return names


def make_initrd(output, args, repo):
    root = output / 'root'
    for directory in ('bin', 'dev', 'proc', 'sys', 'tmp', 'modules', 'usr',
                      'opt/drive-tools', 'etc', 'work', str(repo).lstrip('/')):
        (root / directory).mkdir(parents=True, exist_ok=True)
    shutil.copy2(args.busybox, root / 'bin/busybox')
    for applet in APPLETS:
        (root / 'bin' / applet).symlink_to('busybox')
    # fusermount3 invokes this absolute path with util-linux-only options.
    (root / 'bin/umount').symlink_to('/usr/bin/umount')
    (root / 'lib').symlink_to('usr/lib')
    (root / 'lib64').symlink_to('usr/lib64')
    (root / 'etc/mtab').symlink_to('/proc/mounts')
    shutil.copyfile(args.guest_script, root / 'guest-test')
    selected_modules = MODULES + (('btrfs',) if args.btrfs else ())
    if ('--vfat-name-profile', 'cp932') in zip(args.guest_args, args.guest_args[1:]):
        selected_modules += ('nls_cp932',)
    if args.kernel_ntfs:
        selected_modules += ('ntfs',)
    if args.removable_disk:
        selected_modules += ('xhci_pci', 'usb_storage', 'sd_mod')
    modules = copy_modules(root, args.kernel_release or args.kernel.parent.name, selected_modules)
    host_boot = Path('/proc/sys/kernel/random/boot_id').read_text().strip()
    init = [
        '#!/bin/sh', '/bin/mount -t devtmpfs devtmpfs /dev',
        'exec </dev/console >/dev/console 2>&1', 'set -eu', 'export PATH=/bin',
        "trap 'result=$?; echo LITTLE_CLIP_VM_RESULT=$result; /bin/poweroff -f' EXIT",
        'mount -t proc proc /proc', 'mount -t sysfs sysfs /sys',
        *['insmod ' + shlex.quote(module) for module in modules],
        'mount -t 9p -o trans=virtio,version=9p2000.L,ro host_usr /usr',
        'mount -t 9p -o trans=virtio,version=9p2000.L,ro host_repo ' + shlex.quote(str(repo)),
    ]
    if args.tools:
        init.append('mount -t 9p -o trans=virtio,version=9p2000.L,ro host_tools /opt/drive-tools')
    init.extend([
        'export PATH=/opt/drive-tools/bin:/usr/bin:/bin', 'export LC_ALL=C',
        'mount -t tmpfs tmpfs /work',
        'mkdir -p /work/tmp /work/run /work/data /work/state',
        'export TMPDIR=/work/tmp XDG_RUNTIME_DIR=/work/run XDG_DATA_HOME=/work/data',
        'export LITTLE_CLIP_DRIVE_STATE_DIR=/work/state LITTLE_CLIP_DRIVE_VM=1',
        'export LITTLE_CLIP_HOST_BOOT_ID=' + shlex.quote(host_boot),
        'touch /work/.owned-vm-fixture', 'cd ' + shlex.quote(str(repo)),
        args.guest_launcher + ' /guest-test ' + shlex.join(args.guest_args),
    ])
    (root / 'init').write_text('\n'.join(init) + '\n')
    (root / 'init').chmod(0o755)
    archive = output / 'initramfs.cpio'
    listing = subprocess.Popen(['find', '.', '-print0'], cwd=root, stdout=subprocess.PIPE)
    try:
        with archive.open('wb') as destination:
            subprocess.run(['cpio', '--null', '--create', '--format=newc'], cwd=root,
                           stdin=listing.stdout, stdout=destination, stderr=subprocess.PIPE, check=True)
    finally:
        listing.stdout.close()
        listing.wait()
    return archive


def share(name, path):
    # QEMU's key/value parser escapes a literal comma by doubling it.
    path = str(path).replace(',', ',,')
    return ['-fsdev', f'local,id={name},path={path},security_model=none,readonly=on',
            '-device', f'virtio-9p-pci,fsdev={name},mount_tag=host_{name}']


def owned_state_disk(path):
    """Pin a bounded owned regular artifact before permitting writable QEMU I/O."""
    pin = os.open(path, os.O_PATH | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        metadata = os.fstat(pin)
        if (not stat.S_ISREG(metadata.st_mode) or metadata.st_uid != os.getuid()
                or metadata.st_nlink != 1 or not 64 * 1024**2 <= metadata.st_size <= 8 * 1024**3):
            raise ValueError('State disk must be an owned, unaliased 64 MiB–8 GiB regular fixture file')
        return os.open(f'/proc/self/fd/{pin}', os.O_RDWR | os.O_CLOEXEC)
    finally:
        os.close(pin)


def attach_disks(args, resources, command, log_path):
    """Keep distinct regular-file pins and private control paths until VM exit."""
    handles = {}
    identities = set()
    for name, path in [('state', args.state_disk), ('usb', args.removable_disk)]:
        if path is not None:
            descriptor = owned_state_disk(path)
            resources.callback(os.close, descriptor)
            metadata = os.fstat(descriptor)
            identity = (metadata.st_dev, metadata.st_ino)
            if identity in identities:
                raise ValueError('State and removable fixtures must be distinct files')
            identities.add(identity)
            handles[name] = descriptor
    if 'state' in handles:
        command.extend(['-drive', f'file=/proc/self/fd/{handles["state"]},format=raw,if=virtio'])
    usb = None
    if 'usb' in handles:
        # Keep the Unix address short and independent of a long/custom TMPDIR.
        directory = resources.enter_context(tempfile.TemporaryDirectory(prefix='little-clip-qmp-', dir='/tmp'))
        usb = resources.enter_context(UsbHotplug(Path(directory) / 'control.sock', log_path))
        command.extend(usb.arguments(handles['usb']))
    return tuple(handles.values()), usb


def execute_guest(args, command, log_path, pass_fds, usb):
    """Retire the process before returning its actual exit or timeout outcome."""
    with log_path.open('w') as log:
        if usb is not None:
            return usb.run(command, log, args.timeout, pass_fds)
        try:
            result = subprocess.run(command, stdout=log, stderr=subprocess.STDOUT,
                                    timeout=args.timeout, pass_fds=pass_fds)
            return result.returncode, False
        except subprocess.TimeoutExpired:
            return None, True


def run_guest(args):
    repo = Path(__file__).resolve().parent.parent
    args.output_dir.mkdir(parents=True, exist_ok=False)
    archive = make_initrd(args.output_dir, args, repo)
    command = [
        args.qemu, '-machine', 'q35,accel=' + args.accel, '-cpu',
        'host' if args.accel == 'kvm' else 'max', '-m', str(args.memory_mib),
        '-nodefaults', '-nic', 'none', '-display', 'none', '-monitor', 'none',
        '-serial', 'stdio', '-no-reboot', '-kernel', str(args.kernel),
        '-initrd', str(archive), '-append', 'console=ttyS0 rdinit=/init panic=1',
        *share('usr', Path('/usr')), *share('repo', repo),
    ]
    if args.tools:
        command.extend(share('tools', args.tools))
    if args.firmware:
        command.extend(['-L', str(args.firmware)])
    log_path = args.output_dir / 'guest.log'
    with contextlib.ExitStack() as resources:
        pass_fds, usb = attach_disks(args, resources, command, log_path)
        (args.output_dir / 'command.json').write_text(json.dumps(command, indent=2) + '\n')
        return_code, timed_out = execute_guest(args, command, log_path, pass_fds, usb)
    log = log_path.read_text(errors='replace')
    markers = [line.strip() for line in log.splitlines() if line.startswith('LITTLE_CLIP_VM_RESULT=')]
    control = usb.report() if usb is not None else dict(enabled=False, complete=True, actions=[], error=None)
    success = not timed_out and return_code == 0 and markers == ['LITTLE_CLIP_VM_RESULT=0'] and control['complete']
    report = dict(success=success, timed_out=timed_out, qemu_return_code=return_code,
                  guest_results=markers, log=str(log_path), guest_script=str(args.guest_script),
                  guest_args=args.guest_args, state_disk=str(args.state_disk) if args.state_disk else None,
                  removable_disk=str(args.removable_disk) if args.removable_disk else None, usb_control=control)
    (args.output_dir / 'report.json').write_text(json.dumps(report, indent=2) + '\n')
    print(json.dumps(report, indent=2))
    return 0 if success else 1


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--qemu', default='qemu-system-x86_64')
    parser.add_argument('--kernel', type=Path, required=True)
    parser.add_argument('--kernel-release')
    parser.add_argument('--busybox', type=Path, required=True,
                        help='Static BusyBox including mount, insmod and poweroff')
    parser.add_argument('--firmware', type=Path)
    parser.add_argument('--tools', type=Path, help='Additional read-only usr tree for guest formatters')
    parser.add_argument('--btrfs', action='store_true', help='Include Btrfs for owned guest backup destinations')
    parser.add_argument('--systemd', dest='guest_launcher', action='store_const',
                        const='exec /usr/bin/bash', default='/bin/sh',
                        help='Let the guest script run as init and start systemd')
    parser.add_argument('--kernel-ntfs', action='store_true', help='Load the kernel ntfs driver for guest fixtures')
    parser.add_argument('--state-disk', type=Path, help='Owned regular fixture disk retained across guest boots')
    parser.add_argument('--removable-disk', type=Path, help='Owned regular fixture exposed only as emulated USB storage; enables explicit guest unplug/replug markers')
    parser.add_argument('--guest-script', type=Path, required=True)
    parser.add_argument('--output-dir', type=Path, required=True)
    parser.add_argument('--accel', choices=['kvm', 'tcg'], default='kvm')
    parser.add_argument('--memory-mib', type=int, default=2048)
    parser.add_argument('--timeout', type=int, default=120)
    parser.add_argument('guest_args', nargs=argparse.REMAINDER)
    args = parser.parse_args()
    if args.guest_args[:1] == ['--']:
        args.guest_args.pop(0)
    for name in ('kernel', 'busybox', 'guest_script'):
        path = getattr(args, name).resolve(strict=True)
        setattr(args, name, path)
    args.output_dir = args.output_dir.absolute()
    if args.tools:
        args.tools = args.tools.resolve(strict=True)
    if args.memory_mib < 256 or args.timeout <= 0:
        parser.error('Guest memory must be at least 256 MiB and timeout must be positive')
    applets = subprocess.check_output([str(args.busybox), '--list'], text=True).splitlines()
    if not set(APPLETS).issubset(applets):
        parser.error('BusyBox is missing a required guest applet')
    return run_guest(args)


if __name__ == '__main__':
    raise SystemExit(main())
