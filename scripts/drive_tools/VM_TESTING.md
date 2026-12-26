# Disposable removable-filesystem fixtures

`../portable_drive_vm.py` boots a disposable Linux guest for drive tests. Host code
and `/usr` are exported read-only; the guest has no network or host block devices.
By default, writable images, loop devices, mounts and daemon state live in guest RAM. The runner
uses no host mount or elevation operations.

Provide QEMU, a static BusyBox with mount/insmod/poweroff, and an installed kernel
with matching modules. The current module collector uses the host's `modprobe`
dependency inventory and zstd-compressed modules. KVM is the default; `--accel tcg`
selects software emulation explicitly. `--kernel-release` selects the module inventory
when the kernel image is outside its installed release directory. BusyBox from the
minimal mkinitcpio package omits mount and insmod; use a full static build.

The guest uses host `/usr` read-only for filesystem utilities. An optional `--tools`
path supplies another read-only **usr tree**, such as locally extracted, verified
`ntfsprogs`. A locally extracted QEMU can use its existing `LD_LIBRARY_PATH` and
`QEMU_MODULE_DIR`; `--firmware` supplies its firmware directory. These tools need not
be installed system-wide.

From the repository root:

```bash
python3 scripts/portable_drive_vm.py \
  --kernel /path/to/matching/vmlinuz \
  --busybox /path/to/static/busybox \
  --guest-script scripts/drive_tools/vm_filesystems.sh \
  --output-dir /tmp/portable-drive-filesystem-run
```

`vm_filesystems.sh` creates FAT32, exFAT and NTFS images, verifies a file across a
real unmount/remount, and detaches each loop device. NTFS uses the kernel `ntfs3`
driver. Required formatters are `mkfs.fat`, `mkfs.exfat` and `mkntfs`; the latter may
come from `--tools`. The script refuses ordinary host execution and checks that its
boot identity differs from the host observation captured by the runner.

Append `-- /absolute/path/to/test-binary ARGS...` to invoke a command for each
mounted filesystem. The repository is available read-only at its host absolute path.
Each invocation receives:

- `LITTLE_CLIP_DRIVE_TEST_SOURCE_DIR=/work/media`
- `LITTLE_CLIP_DRIVE_TEST_DEVICE` identifying the guest loop device
- `LITTLE_CLIP_DRIVE_TEST_FILESYSTEM` (`vfat`, `exfat`, or `ntfs3`)
- `LITTLE_CLIP_DRIVE_TEST_CAPACITY` and `LITTLE_CLIP_DRIVE_TEST_UUID`, observed from
  the owned guest block device
- Private XDG, temporary and drive-service state directories on the guest's
  `/work` tmpfs, which supplies filesystem identities for backup publication.

Each command status is recorded as `GUEST_FILESYSTEM_RESULT`; a failing command
marks the overall run failed while remaining filesystem cases still run. Mount or
format failures abort an unsafe fixture setup. Application tests must opt into these
inputs and preserve their ordinary fixture ownership checks. The bootstrap/remount probe alone does not verify backup, sync,
catalog, device authorization or filesystem-name handling in the application.

The runner's `--kernel-ntfs` option loads the separate Linux kernel `ntfs`
driver. With an installed kernel that provides it, pass `--kernel-ntfs default`
after the runner's `--` to make `vm_filesystems.sh` test only that driver.
The script disables external mount helpers and checks the real filesystem in
the application fixtures. The default matrix still uses `ntfs3` for NTFS.
For a kernel that implements `streams_interface=windows`, pass
`--kernel-ntfs windows` and select
`sync_edge_tests::native_fs::native_ntfs_stream_addresses_cannot_modify_a_base_file`.
The test checks that sync leaves an existing named stream intact. The
installed CachyOS 7.3.6 kernel rejects that mount option. The default
profile accepts a literal colon filename on that kernel.

For Btrfs source restoration, enable `--btrfs` in the runner and
use `--guest-script scripts/drive_tools/vm_images.sh` with `--btrfs-source`
after the runner's `--`. Select
`service::tests::native_images::restore_view::native_btrfs_backup_restores_the_selected_subvolume`
with `--exact --ignored --nocapture`. The guest creates a selected subvolume
with a comma in its name and a different default subvolume. The test checks
authorized imaging, read-only file collection and restoration of the selected
writable tree.

The output directory must be new. It retains the initramfs, exact QEMU command,
console log and JSON result. A zero QEMU exit alone is insufficient: the guest must
publish exactly one successful completion marker. Failed commands and deadlines
produce a failed report; a timed-out QEMU process is killed and reaped by its owner.
The default deadline is 120 seconds, configurable with `--timeout`.

Verified on this host:

- All three native format/write/unmount/remount probes passed:
  `/tmp/portable-drive-vm-harness-smoke/report.json`.
- An injected `/usr/bin/false` produced a failed report despite QEMU exiting zero:
  `/tmp/portable-drive-vm-harness-refusal/report.json`.
- An injected sleeping command reached the first mounted filesystem and exceeded
  its three-second deadline; the report retained the timeout and no success marker:
  `/tmp/portable-drive-vm-harness-timeout/report.json`.
- Shell syntax, Python compilation, and refusal before host fixture creation passed.

These establish a usable isolated test environment. The application-level removable
filesystem matrix remains a separate acceptance gate.

## Owned virtual USB removal

`--removable-disk /path/to/new-owned.raw` exposes a dedicated regular fixture file
through an emulated USB mass-storage device. The runner reuses the owned-file
pinning checks: one link, current owner, ordinary file, 64 MiB–8 GiB, no symlink.
State and removable disks must be distinct inodes. QEMU receives the retained
descriptor, so replacing the pathname cannot redirect writes. A short private
Unix socket carries QMP control; no host USB device or block node is attached.

Create a fresh 256 MiB image for the probe below. The probe formats it as FAT32.

```bash
python3 - <<'PY'
import os
disk = os.open('/tmp/portable-drive-owned-usb.raw', os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
try:
    os.ftruncate(disk, 256 * 1024**2)
finally:
    os.close(disk)
PY
python3 scripts/portable_drive_vm.py \
  --kernel /path/to/matching/vmlinuz \
  --busybox /path/to/static/busybox \
  --removable-disk /tmp/portable-drive-owned-usb.raw \
  --guest-script scripts/drive_tools/vm_usb_probe.sh \
  --output-dir /tmp/new-owned-usb-probe
```

The guest can emit the exact lines `LITTLE_CLIP_USB_UNPLUG=1` and
`LITTLE_CLIP_USB_REPLUG=1`. They control only this emulated device. Each replug
gets a new frontend identity while retaining the original block backend. The
controller matches replies and requires the owned device's deletion event;
an acknowledgement alone is insufficient. Message/event budgets, command
timeouts and the VM deadline retain failed attempts and actual process exit.
Reports include `usb_control.enabled`, `complete`, `actions` and `error`; a failed
or unconfirmed control cannot become successful VM evidence.

Setup follows QEMU's [QMP specification](https://www.qemu.org/docs/master/interop/qmp-spec.html)
and [USB device guide](https://www.qemu.org/docs/master/system/devices/usb.html).
The installed QEMU's `usb-storage,help` also supplies the actual device properties.

The probe performs two clean unmount/unplug/replug cycles. It requires kernel
block-node disappearance, a new disk sequence, unchanged capacity/UUID and
matching retained payload bytes. Check both the guest evidence and all four
completed controls. It deliberately unmounts before removal and does not prove
RAM-writeback interruption safety. Append `-- duplicate` for the negative control:
a repeated unplug must fail the report. Protocol, failed-controller/process and
owned-file admission tests run without a VM via `test_drive_hotplug.py` and
`test_portable_drive_vm.py`.

## Directory-bind durability regression control

`bind_durability.sh` needs no application binary, FUSE helper, D-Bus or PolicyKit.
It uses only ordinary guest utilities: bind a tmpfs directory over an empty media
directory, unmount/remove that directory, write and timestamp a new file, flush
its filesystem, unmount it, and compare its contents after a read-only native
kernel remount. It rejects host execution before creating paths. A mismatch
returns failure and prints the observed bytes; it is never treated as an
expected successful result by the VM runner.

Use the runner arguments above with:

```text
--guest-script scripts/drive_tools/vm_filesystems.sh
--output-dir /tmp/new-bind-durability-run
-- /bin/sh scripts/drive_tools/bind_durability.sh
```

Append `--file-fsync` to the final command for an additional file-fsync barrier
before the filesystem-wide flush. Keep each output directory new.

On this host's `7.3.4-1-cachyos` guest, FAT32 and NTFS3 pass but exFAT reads zeros
after remount, including with explicit file fsync. The same standalone probe
passes all three formats with `6.18.60-2-cachyos-lts`. This reduces the observed
failure outside the application and its backup copy. Plain file binds and
ordinary create/delete controls do not trigger it. Evidence:
`/tmp/portable-drive-vm-standalone-bind-final-current/report.json`,
`/tmp/portable-drive-vm-standalone-bind-final-current-fsync/report.json`, and
`/tmp/portable-drive-vm-standalone-bind-final-lts/report.json`.

The application acceptance matrix retains the failing current-kernel evidence
and separately exercises the LTS kernel; switching kernels is not a reason to
claim this current-kernel regression is fixed.

To verify RAM-directory selection without changing any host mount, use:

```text
--guest-script scripts/drive_tools/vm_filesystems.sh --memory-mib 4096 \
  -- /absolute/backend-test-binary \
  ram::tests::directory_tests::guest_default_ram_location_falls_back_from_non_tmpfs_and_read_only_mounts \
  --exact --ignored --test-threads=1 --nocapture
```

Build the packaged RAM filesystem helper first. The test temporarily covers the
guest's `/tmp` with each disposable FAT32/exFAT/NTFS filesystem and owns a bounded
`/dev/shm` tmpfs. Child-only environment settings exercise twelve cases per source
format: fallback order, missing/disk-backed/read-only locations, explicit overrides,
symlink resolution, unavailable candidates and writable-tmpfs `/tmp` preference.
Successful cases format a private 128 MiB sparse image on the selected tmpfs,
mount/write/read it and discard it. No shared process environment is changed.
These check filesystem selection/allocation; resource-pressure admission is separate.

For deterministic initial-population interleavings, select
`service::reconciliation::population_tests:: --ignored --test-threads=1 --nocapture`
with the same filesystem guest and current backend binary. Two parent tests run
on each native source format against real bounded RAM mounts. The existing
per-file progress callback injects edits/failures immediately after the first
durable installation, before the next file, without sleeps or another I/O gate.
A one-pass control misses the injected edit/addition; initialization catches them.
Cancellation, source disappearance and preserved-timestamp source changes retain
the first file and incomplete state, then converge on an explicit verified retry.
These worker/result-publication cases complement the live coordinator's
`service::tests::cancelled_initial_ram_copy_retains_live_backing_and_resumes` and
`service::tests::large_ram_population_keeps_an_existing_ram_session_promptly_writable`
fixtures, which run on the host's owned tmpfs/FUSE storage.

For bounded RAM pressure, use `vm_ram.sh` with 4096 MiB guest memory and a current
backend test binary:

```text
--guest-script scripts/drive_tools/vm_ram.sh --memory-mib 4096 \
  -- /absolute/backend-test-binary service::tests::guest_ram:: --ignored --test-threads=1 --nocapture \
  --skip service::tests::guest_ram::crash_owner_probe
```

This is a guest-script/argument selection for the runner above, alongside its
required QEMU/kernel/BusyBox inputs. Build the normal debug helper first with
`python3 scripts/build_drive_tools.py --profile debug`. The script and Rust fixture
both check the guest marker and distinct boot identity before pressure operations.
Two separate 512 MiB tmpfs mounts bound the image store and memory-pressure file;
the tests do not fill the host's `/tmp` or intentionally provoke the guest OOM killer.

The first case raises the fixture's configured minimum around observed
`MemAvailable`, writes a 256 MiB pressure file and checks refused admission while
an existing dirty RAM view remains writable. After releasing the pressure file it
explicitly restores the fixture's normal minimum and admits another copy.
`MemAvailable` is an estimate with a changing baseline; the test does not assume
freeing a file immediately restores its cold-start value or relax production limits.

The second case fills the backing mount while the RAM image still has over 64 MiB
logical headroom. Writes must report ENOSPC/EIO rather than falsely acknowledge
lost data. After space is released, daemon restart must retain the same image,
acknowledged edits and pending recovery state, then permit successful writeback.
`/tmp/portable-drive-vm-ram-pressure-io-negative/report.json` records the expected
failure against the old helper; `/tmp/portable-drive-vm-ram-pressure-patched/report.json`
records both passing cases with the cache-error propagation fix. These do not
establish unflushed-process-kill or physical power-loss guarantees.

The third case starts an owned test child containing the daemon service. Its parent
writes a new file, overwrites an existing file and writes an 8 MiB file in 4 KiB
chunks, each in a separate session. The parent keeps the external file open without
fsync while killing and reaping only its child. It waits for the retained image's
exclusive lease to retire, restarts against the same state and checks exact contents,
image identity, pending full-check state and successful portable writeback.
The internal `crash_owner_probe` entrypoint is skipped in the module-wide invocation
because the crash test supplies its private fixture and invokes it explicitly.
The original helper loses the new file in
`/tmp/portable-drive-vm-ram-crash-negative/report.json`; the write-acknowledgement
patch passes all three cases in `/tmp/portable-drive-vm-ram-crash-matrix/report.json`.
The fourth case uses the same owned-child lifecycle to independently check 13
namespace-only edits: empty-file creation, mkdir, unlink, rmdir, truncate, chmod,
mtime, hard links, symlinks, rename, chown and xattr addition/removal. The writer keeps
create/truncate descriptors open and performs no later data write or fsync. The
previous helper loses the empty file in
`/tmp/portable-drive-vm-ram-namespace-negative/report.json`.

The fifth case sets the immutable inode flag, requires a held writable descriptor's
truncate to report EPERM, kills the daemon and checks the original bytes and retained
flag. The previous helper falsely returns success for that refused truncate in
`/tmp/portable-drive-vm-ram-truncate-negative/report.json`.
`/tmp/portable-drive-vm-ram-namespace-accepted/report.json` records all five guest tests
passing with synchronous mutation completion and corrected truncate error reporting.
Death during an unacknowledged operation remains a separate check. None of these
tests implies persistence through host reboot or power loss.

The metadata handoff and tmpfs working-directory follow-up passed all three command
invocations in `/tmp/portable-drive-vm-native-bootstrap/report.json`. The updated
failure-continuation probe, `/tmp/portable-drive-vm-native-refusal-all/report.json`,
records failure and completed cleanup for all three filesystems before rejecting the
run. Native permission/link/timestamp probes are retained in
`/tmp/portable-drive-vm-native-capabilities/guest.log`; FAT32/exFAT can acknowledge a
chmod without changing their presented mode, so application fidelity tests must check
observed metadata rather than syscall success alone.


Application acceptance is in `clip-drives`' ignored
`sync_edge_tests::native_fs::` tests. Build with the file-manager/backend feature
graph, then pass the emitted absolute test-binary path and
`sync_edge_tests::native_fs:: --ignored --test-threads=1 --nocapture` after `--`.
The tests require the guest marker, a distinct boot identity, and matching pinned
mount/device/filesystem facts; they create only unique fixture subdirectories.

`/tmp/portable-drive-vm-native-app-final/report.json` records eight passing tests
per filesystem. Common cases cover union/conflicts with restored timestamps,
explicit deletion policy, file-backup versions/manifests/observed timestamps,
metadata-only catalogs and exclusions, case collisions, and a shared table of
literal file/directory names. Driver-specific checks cover NTFS3 alternate-stream
refusal and FAT32 oversized-file refusal. These whole-volume loop fixtures do not
establish partition identity, interactive authentication, ntfs-3g or every mount
option. The guest's default NTFS3 mount is case-sensitive; FAT32 and exFAT fold
ASCII case. A pass does not imply every requested Unix filename is representable:
the invariant is exact-name success or explicit refusal with originals retained.

To select userspace NTFS, pass `--ntfs-3g default` or `--ntfs-3g windows` as the
first guest argument with `vm_filesystems.sh` or `vm_images.sh`. The latter
also accepts it after `--btrfs-destination`. Both profiles run on a fresh NTFS
volume using `/usr/bin/ntfs-3g` from the read-only host tools export. The Windows
profile adds `windows_names,streams_interface=windows`. The backend fixture
expects the pinned mount to report `fuseblk` and saves timestamp precision as
unknown while checking the exact observed times.

Select `native_ntfs_stream_addresses_cannot_modify_a_base_file` to verify that
the default profile syncs a literal colon filename and the Windows profile
refuses a stream address while preserving both original files.


For real device-authority tests, select `vm_images.sh` as the guest script. It
starts private guest D-Bus, udev, UDisks2 and PolicyKit services, then uses GPT
partition fixtures through `vm_filesystems.sh --partitioned`. Guest-only PolicyKit
rules allow root and deny the unprivileged fixture user. `/run`, `/etc` and `/dev`
are created inside the guest; the host bus and host block devices are never shared.
This exercises real service decisions, not the desktop's interactive password UI.
The native authority services must be installed in the read-only `/usr` tool tree.

Additional environment observations are `LITTLE_CLIP_DRIVE_TEST_PARTUUID` (empty
for whole-volume fixtures), `LITTLE_CLIP_DRIVE_TEST_DISK_SEQUENCE`, and, for the
partition/authority wrapper, `LITTLE_CLIP_DRIVE_TEST_AUTHORITY=1`. The wrapper
refreshes udev metadata after formatting so unprivileged inventory can use the
same observed UUIDs. Cleanup finds the source by device even if an application
remounted it at another directory. Failed application cases retain bounded guest
service diagnostics in the console log.

`/tmp/portable-drive-vm-partition-authority-smoke/report.json` proves all three
GPT partition format/mount/remount probes and production-format `lsblk` inventory
with PARTUUID, capacity and disk sequence. It does not by itself prove image
backup or authorized/denied `OpenForBackup` calls.


The `service::tests::native_images::` ignored cases exercise the production
inventory and authority paths. Build the current helper, then the test binary,
serially:

```bash
cargo build -j 2 -p clip-drives --bin clip-drive-mount
cargo test -j 2 -p clip-file-manager -p clip-drives --lib --no-run
```

Select `vm_images.sh`, allow 4096 MiB guest memory for retained image versions,
and append the following command after the runner's `--` (use absolute paths from
the completed build):

```text
/usr/bin/env LITTLE_CLIP_DRIVE_MOUNT_HELPER=/absolute/repo/target/debug/clip-drive-mount /absolute/backend-test-binary service::tests::native_images:: --ignored --test-threads=1 --nocapture
```

The parent test invokes a UID-65534 child with an exact test selector and requires
its explicit denial marker; a zero-test child run cannot pass. Guest root is
allowed by the private PolicyKit fixture, and the unprivileged user is denied.
The test also creates/replaces only an owned alias node in a temporary `/dev`
subdirectory, checking that the same rdev does not authorize a replacement inode.
It verifies a wrong kernel disk sequence against a real authorized descriptor.

`/tmp/portable-drive-vm-authorized-images-final/report.json` passed the initial
full authority/device/image flow for all three source formats: denied access,
busy unmount, exact full-partition hashes and sizes, read-only image mounting,
source mount restoration and preserved prior versions. Catalog-through-image
coverage is a follow-up run requiring the current helper. The source format may
be mounted through a different driver when UDisks restores it (this host selected
exFAT FUSE after an initial kernel exFAT mount); record actual mount facts and do
not infer driver coverage from a volume label.


The expanded run `/tmp/portable-drive-vm-image-catalog-final/report.json` uses the
current helper and verifies live FUSE listing, no-provider ENOMEDIUM, image-backed
payloads, provider retirement, catalog unmounting and image manifest publication.
The runner supplies `/bin/umount` as a symlink to util-linux's `/usr/bin/umount`;
BusyBox does not support the arguments fusermount3 uses.

The test fixes one file's fractional timestamp and another to a whole second.
On this host exFAT FUSE drops the fractional part, so the first entry correctly
returns ESTALE while the whole-second entry opens. FAT32 and NTFS3 provider reads
retain their comparable timestamps. The test reports precision loss explicitly;
a green run covers conservative refusal, not complete cross-driver compatibility.
That limitation remains in the completion audit.

## Btrfs capacity failure during file backup

Use `vm_images.sh` with `--memory-mib 4096`. The guest reserves extents in a
disposable Btrfs volume and applies a per-version quota only to a private staging
subvolume. Pass the following arguments after the runner's `--`.

```text
--btrfs-destination /absolute/backend-test-binary btrfs_late_ --ignored --test-threads=1 --nocapture
```

## Typed catalog and partial-listing fixtures

New catalogs use database version 2 so a version-1 helper cannot silently serve
an unfinished directory as an empty folder. The current helper reads both
versions. Backup manifests remain version 1. The operational registry has
separate image-control and unpublished-sync journals, upgrading it to versions 3
and 4 respectively; it must not be downgraded to run an older daemon.

Build the current `clip-drive-mount` and backend test binary first, then select
only the owned real-FUSE cases with:

```text
LITTLE_CLIP_DRIVE_MOUNT_HELPER=/absolute/current/clip-drive-mount \
  /absolute/backend-test-binary catalog::tests::provider_tests::real_fuse_ \
  --ignored --test-threads=1 --nocapture
```

These check provider retention, typed details, partial EOF/missing-child EIO and
complete-parent ENOENT. The mixed-version refusal case separately requires an
explicitly retained helper built before the version-2 catalog change:

```text
LITTLE_CLIP_DRIVE_LEGACY_MOUNT_HELPER=/absolute/version-1/clip-drive-mount \
  /absolute/backend-test-binary \
  catalog::tests::provider_tests::older_helpers_refuse_typed_catalogs \
  --ignored --test-threads=1 --nocapture
```

The old helper must reject the database before mounting. It is not downloaded or
run against user media. Do not compile over a backend binary while a guest matrix
is invoking that same binary for successive source filesystems.

The private desktop `scripts/portable_drive_acceptance.py --catalog-coverage-only`
scenario exercises partial labels, failure navigation, Retry and Dismiss in either
appearance. `--catalog-boundary-only` separately verifies excluded and genuinely
empty folders. These use private compositor/IPC/configuration and owned FUSE
mounts; the native FAT/exFAT/NTFS driver checks remain in the disposable guest.

## USB removal during native writeback

Use `vm_usb_writeback.sh` with `--removable-disk` and one source selection before
the exact current backend test binary:

```text
--guest-script scripts/drive_tools/vm_usb_writeback.sh \
--removable-disk /absolute/owned-256MiB-fixture.raw \
--memory-mib 6144 --timeout 180 -- \
--filesystem exfat /absolute/current/backend-test-binary \
service::tests::ram_writeback::usb::virtual_usb_removal_retains_ram_and_reconciles_after_return \
--exact --ignored --nocapture
```

Select `vfat`, `exfat` or `ntfs3` independently; this script reformats only the
runner's owned emulated USB artifact. Mounts explicitly use `--internal-only`,
and the Rust fixture verifies the actual kernel filesystem. A host tool tree
may contain `mount.exfat`, whose userspace provider would otherwise hide which
driver is tested and cannot necessarily reconfigure a read-only mount.

The test pauses writeback at a confirmed 1 MiB staging prefix of an 8 MiB edit,
then requests actual frontend removal over the private QMP socket. It requires
native I/O failure, unchanged confirmation, continued RAM access, further edits
to the same RAM file, and a full offline export. It restarts the service across
reconnection, checks the original destination before writing, then requires
successful newer-content union without transferring or retaining the partial
staging file. The alternate partition's rule request must complete while the
write is held. Keep Cargo and sweeps stopped while the guest reads the binaries.

Run the same command with each of these exact test names under
`service::tests::ram_writeback::usb::` to exercise the other interruption points.
Use a separate output directory for each filesystem and test.

- `virtual_usb_cancelled_writeback_retains_ram_and_queued_results`
- `virtual_usb_cancelled_eject_preflush_retains_ram_and_queued_results`
- `virtual_usb_second_removal_during_staging_cleanup_retains_ram_and_recovers`

The last case requires two completed unplug/replug sequences and verifies that
the flushed quarantine file survives the second return. The retry must remove
both recorded temporary names from the two sync trees.

For an ordinary folder pair, select
`service::tests::native_reconnect::usb::ordinary_sync_retains_partial_completion_and_reconciles_after_usb_return`
with the same guest script and an owned USB artifact. This uses the real
udev-backed drive inventory. It requires one durable installation before an
interrupted replacement, checks the persisted result across daemon restart,
and waits for automatic sync when the native mount becomes writable again.
It verifies that the partially written file never reaches the local tree,
that deletion opt-in retains files through the disconnection, and that
same-timestamp edits become a single persistent conflict with both variants.

For an authorized partition image, put `--partitioned` after the filesystem
choice and select
`service::tests::native_images::usb::native_image_usb_replug_preserves_prior_backup`.
This mode creates a GPT partition on the owned USB fixture and starts the
private udev, UDisks and PolicyKit services. Run it once each with `vfat`,
`exfat` and `ntfs3`. It removes the disk during the actual image read and
waits for the same partition UUID with a new disk sequence before resuming the
copy. The test checks that the interrupted job leaves the previous publication
and checksums intact, clears the staged image, declines to restore a mount on
the new device lifetime, and permits a fresh authorized backup.

This is controlled USB transport removal, not an electrical power-loss test.
Unknown persisted lengths or modified staging are deliberately retained and
reported; their safe-refusal cases also have host-side backend tests.

### Permission-required automatic USB unmount

Use `vm_usb_unmount_authority.sh BUILD_DIRECTORY FILESYSTEM` as the guest
script with `portable_drive_vm.py --removable-disk OWNED_IMAGE`. The build
directory must contain the current `examples/drive_fixture` built with
`clip-drives/test-support`. Supported filesystem arguments are `vfat`,
`exfat` and `ntfs3`. The owned image needs enough space for the guest's
partition fixture, for example 320 MiB.

The guest creates a private PolicyKit rule requiring authentication to unmount
the root-owned source as its unprivileged service account. It verifies prompt
refusal, zero published image bytes, actual USB removal and return, preservation
of the returned mount across service restart, stale helper-record refusal, and
a byte-verified image retry through the administrative helper. The final retry
uses a guest-only PolicyKit approval rule for pkexec. All account and policy changes remain in the guest.

### Real password approval during USB unmount

Use `vm_usb_unmount_password.sh BUILD_DIRECTORY FILESYSTEM OUTCOME` with
the same owned removable disk and build directory. The outcomes are
`approve`, `decline` and `hotplug`. The guest creates a temporary account
with a random password and registers a real process-scoped pkttyagent. It
requires PAM authentication for the administrative helper. Approval verifies
the image against the native partition, dismissal preserves the source mount,
and hotplug removes/reinserts the partition while the password prompt is open.
Supplying the password after hotplug must preserve the returned mount and
report a failed job with zero copied bytes. Credentials remain inside the guest.

The password fixture also accepts `mount-approve`, `mount-decline` and
`mount-hotplug`. These allow the initial unmount and image read, then require
PAM authorization to restore the mounted state. The completed image remains
available after dismissal or a changed disk lifetime. Approval checks that
the requesting unprivileged account can read an ordinary file through the
restored mount. The exFAT fixture expects the existing explicit warning when
UDisks selects its FUSE driver instead of the original kernel driver.

The systemd guest entrypoints `vm_unmount_login.sh` and `vm_mount_login.sh`
accept the same build-directory, tessdata-directory and appearance arguments as
`vm_image_login.sh`. They install and run the real user unit outside the login
session, register the KDE desktop agent for that session, and exercise the
administrative unmount or restoration prompt respectively. The restoration
scenario approves one backup and dismisses the next restoration request. Both
images must retain their checksums, and successful restoration must be readable
by the normal user. Its screenshot checks include a focused OCR region for the
password dialog title, which full-window segmentation can omit.

### USB removal during image verification and Btrfs delta collection

The USB guest accepts `--btrfs-destination` after `--partitioned` to place
backups on its private loop-backed Btrfs subvolume. It shares the same
Btrfs destination setup as `vm_images.sh` and sets
LITTLE_CLIP_DRIVE_TEST_BACKUP_DIR for the native image test.

Run `service::tests::native_images::usb::native_image_usb_replug_preserves_prior_backup`
for the copying boundary or
`service::tests::native_images::usb::native_image_usb_replug_during_verification_preserves_prior_backup`
for the verification boundary. Both require the partitioned authority guest,
the runner's owned removable disk and explicit `--ignored --nocapture --exact`.
The gate pauses after at least 1 MiB of the selected pass, while normal jobs
retain their progress and actual worker ownership. The verifier also checks
that the staged image already matches the entire source before removal.

Each case retains a prior image and manifest, physically removes and reinserts
the USB partition, verifies failed-stage cleanup and an unchanged current
reference, then restarts the service and compares the persisted failure. Retry
must publish a new version while preserving the previous image's checksum.
On Btrfs, retry must report delta collection and write less than one eighth of
the partition capacity. The removable source still uses FAT32, exFAT or NTFS3.

### Unprivileged Btrfs retirement recovery

Use `vm_retention_btrfs.sh BUILD_DIRECTORY TEST_BINARY SCENARIO` as the guest
entrypoint. It mounts a private loop-backed Btrfs destination and runs the
selected check as UID 65534. Both temporary test data and completed backup
versions live on that Btrfs filesystem.

- `recovery` checks abrupt exit after withdrawal, lost rename acknowledgement,
  quarantine, read-only flag clearing, partial deletion, payload removal and
  manifest removal. Recovery runs twice and the current version stays sealed.
- `fallback` prunes two older sealed subvolumes using the existing owner-level
  fallback and preserves the current version and outside symlink target.
- `readers` keeps an actual FUSE provider readable after removing its catalog
  status record. Pruning must remain busy until the reader and helper close.
- `active` protects versions referenced by publication/image-control journals
  and retains a staged payload through pruning.
- `prune` and `startup` use 10,000-file versions while Configure and an
  independent pair's sync complete during actual cleanup. They exercise explicit
  cancellation/retry and automatic recovery across shutdown/restart respectively.

### Cold NTFS3 case-alias regression control

The policy editor's native test also edits rules while the partition is absent,
remounts the volume at another directory, and verifies policy publication and
live alias consolidation after service restart. Its filter remains
`native_policy_editor_resolves`. It waits for startup policy publication before
opening a folder directly, so an exact-name lookup cannot hide a cold-cache
failure.

For a standalone driver control, use the same runner and `vm_filesystems.sh`,
with these arguments after `--`:

```bash
/bin/sh "$PWD/scripts/drive_tools/vm_ntfs3_case_lookup.sh"
```

This script additionally requires guest `/usr/bin/python3`. It skips other
filesystems, selects `ntfs3 -o nocase` on the owned loop volume, creates one
mixed-case directory, unmounts/remounts it, and performs only two alternate-name
`O_PATH` lookups. It then checks another ordinary remount. It runs no daemon or
application library, never forces a dirty volume, and reports a failure if either
lookup or the restoration mount fails.

On this host's 6.18.65 and 7.3.6 CachyOS kernels, both cold alternate-name lookups
return ENOENT and NTFS3 marks the volume dirty, making the next mount fail. A
control that first stats the exact stored spelling can mask the failure. The
native policy regression exposes it too; this `nocase` configuration is not a
passing acceptance case. Default NTFS3 and the separate kernel `ntfs` driver
are tested independently. Preserve the failure evidence when changing the
kernel or these tests; priming names, forcing mounts or dropping restoration
assertions would invalidate the control.


The control now tries the stored spelling **after a cold probe has failed** and
prints `STORED_SPELLING_AFTER_FAILURE_OK` if it still opens. This diagnostic never
changes the failing result or primes the cold probes. On both 6.18.65 and 7.3.6, alternate
spellings fail, the stored spelling then opens, and the subsequent normal mount
still refuses the dirty volume.

Upstream source gives a concrete explanation consistent with these observations:

- [`cmp_fnames` in index.c](https://github.com/gregkh/linux/blob/v6.18.65/fs/ntfs3/index.c)
  honors `nocase` when finding the directory entry.
- [`dir_search_u` in dir.c](https://github.com/gregkh/linux/blob/v6.18.65/fs/ntfs3/dir.c)
  passes the requested spelling to `ntfs_iget5` after finding that entry.
- [`ntfs_read_mft` in inode.c](https://github.com/gregkh/linux/blob/v6.18.65/fs/ntfs3/inode.c)
  compares that spelling to non-DOS filename attributes with a null upcase table,
  so the comparison is case-sensitive. No match returns ENOENT. `ntfs_iget5`
  marks errors as `NTFS_DIRTY_ERROR`. Already loaded inodes skip this filename
  check, which explains why an earlier exact-spelling lookup masks the failure.
- [`ntfs_cmp_names_cpu` in upcase.c](https://github.com/gregkh/linux/blob/v6.18.65/fs/ntfs3/upcase.c)
  confirms that a null upcase table does not fold case.

This is source-based diagnosis, not an instrumented trace of the installed
CachyOS module. The application cannot make that driver path correct. The tested
NTFS3 `nocase` mode remains a failing compatibility case; default NTFS3 and the
other tested NTFS drivers retain their independent passing results. Do not add
an application name-priming workaround, force/repair a mount, or silently change
the user's mount options. Re-run this cold control when evaluating a corrected
driver before accepting that configuration.


### Reviewed read-only file backup in Files

`vm_image_desktop.sh BUILD_DIRECTORY TESSDATA_DIRECTORY APPEARANCE read-only`
uses the same isolated compositor/evidence-disk runner as the image workflow.
Build current `clip-file-manager`, `clip-drive-mount` and `examples/drive_fixture`
with `clip-drives/test-support`. The fourth argument selects the native FAT32
partition case; exFAT and NTFS3 are explicitly skipped in this UI scenario and
retain their separate backend/native read-only acceptance.

The scenario opens **Back up partition → As files…**, selects **Temporarily mount
read-only for collection**, and exercises real PAM dismissal and approval as the
guest's unprivileged account. Dismissal must publish nothing and preserve the
source. Approval must publish exact file bytes, a matching manifest checksum,
read-only captured source facts and the read-only consistency record, then
restore writable mounted access. Both appearances use the same assertions.
Reports and `read-only-*` screenshots are copied to the caller-owned evidence
disk. No password is copied into those artifacts.

The shared `vm_authority_prompt.sh` now owns the existing
`LITTLE_CLIP_DRIVE_TEST_UNMOUNT_AUTH` policies for these fixtures: `1` requests a
PAM challenge for administrative unmount; `mount` also uses the existing
restoration-challenge override. USB-password and installed-session runners reuse
that owner. With the variable unset/zero, the original image-read authorization
policy remains in effect. Account, password, PAM and PolicyKit changes remain
inside the guarded disposable guest.
