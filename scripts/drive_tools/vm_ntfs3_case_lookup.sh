#!/bin/sh
# Standalone driver regression control; run only through portable_drive_vm.py.
set -eu
test "${LITTLE_CLIP_DRIVE_VM:-}" = 1
test -f /work/.owned-vm-fixture
test "$(cat /proc/sys/kernel/random/boot_id)" != "$LITTLE_CLIP_HOST_BOOT_ID"
[ "$LITTLE_CLIP_DRIVE_TEST_FILESYSTEM" = ntfs3 ] || exit 0

/usr/bin/umount /work/media
/usr/bin/mount --internal-only -t ntfs3 -o nocase "$LITTLE_CLIP_DRIVE_TEST_DEVICE" /work/media
folder=$(/usr/bin/mktemp -d /work/media/case-lookup.XXXXXX)
mkdir "$folder/Mixed"
relative=${folder#/work/media/}
/usr/bin/umount /work/media
mkdir /work/case-lookup-remount
/usr/bin/mount --internal-only -t ntfs3 -o nocase "$LITTLE_CLIP_DRIVE_TEST_DEVICE" /work/case-lookup-remount

# No daemon, application library or content reads. Do not look up the stored
# spelling first: a warm dentry can mask the cold alternate-spelling failure.
lookup=0
/usr/bin/python3 - "$relative" <<'PY' || lookup=$?
import os
import sys

failed = False
for name in ("MIXED", "MiXED"):
    path = "/work/case-lookup-remount/" + sys.argv[1] + "/" + name
    try:
        fd = os.open(path, os.O_PATH | os.O_CLOEXEC)
    except OSError as error:
        failed = True
        print("CASE_LOOKUP_ERROR", name, repr(error), flush=True)
    else:
        os.close(fd)
        print("CASE_LOOKUP_OK", name, flush=True)
# Diagnose only after the cold probes have failed. Opening the stored spelling
# first would warm the inode and invalidate this regression control.
if failed:
    path = "/work/case-lookup-remount/" + sys.argv[1] + "/Mixed"
    try:
        fd = os.open(path, os.O_PATH | os.O_CLOEXEC)
    except OSError as error:
        print("STORED_SPELLING_AFTER_FAILURE", repr(error), flush=True)
    else:
        os.close(fd)
        print("STORED_SPELLING_AFTER_FAILURE_OK", flush=True)
sys.exit(1 if failed else 0)
PY

/usr/bin/umount /work/case-lookup-remount
# A dirty-volume refusal is a failing result. Never force or repair the volume.
if ! /usr/bin/mount --internal-only -t ntfs3 -o nocase "$LITTLE_CLIP_DRIVE_TEST_DEVICE" /work/media; then
    /usr/bin/dmesg --color=never --level=err,warn
    exit 1
fi
/usr/bin/rm -r "/work/media/$relative"
exit "$lookup"
