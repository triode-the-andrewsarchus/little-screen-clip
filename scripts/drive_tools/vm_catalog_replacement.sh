#!/bin/sh
# Replace only owned catalog mounts while a native unmount helper is pending.
set -eu
test "${LITTLE_CLIP_DRIVE_VM:-}" = 1
test -f /work/.owned-vm-fixture
test "$(cat /proc/sys/kernel/random/boot_id)" != "$LITTLE_CLIP_HOST_BOOT_ID"
test "$#" -eq 2
. scripts/drive_tools/vm_authority.sh
mkdir -p /work/catalog-replacement
chmod 1777 /work/catalog-replacement
export TMPDIR=/work/catalog-replacement
export LITTLE_CLIP_DRIVE_MOUNT_HELPER="$1/clip-drive-mount"
exec /usr/bin/setpriv --reuid=65534 --regid=65534 --clear-groups "$2" \
 --exact service::tests::catalog_controls::catalog_unmount_keeps_a_replacement_mounted_after_helper_admission \
 --ignored --nocapture
