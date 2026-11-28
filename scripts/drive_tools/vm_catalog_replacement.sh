#!/bin/sh
# Replace only owned catalog mounts while a native unmount helper is pending.
set -eu
test "${LITTLE_CLIP_DRIVE_VM:-}" = 1
test -f /work/.owned-vm-fixture
test "$(cat /proc/sys/kernel/random/boot_id)" != "$LITTLE_CLIP_HOST_BOOT_ID"
test "$#" -ge 2
test "$#" -le 3
. scripts/drive_tools/vm_authority.sh
mkdir -p /work/catalog-replacement
chmod 1777 /work/catalog-replacement
export TMPDIR=/work/catalog-replacement
mkdir -p /work/catalog-ram
mount -t tmpfs -o size=512m,nr_inodes=8192,mode=1777 owned-catalog-ram /work/catalog-ram
export XDG_RUNTIME_DIR=/work/catalog-ram
export LITTLE_CLIP_DRIVE_MOUNT_HELPER="$1/clip-drive-mount"
export LITTLE_CLIP_RAM_FS_HELPER="$PWD/target/debug/drive-tools/fuse2fs"
uid=65534
case "${3:-replacement}" in
 replacement) selected=catalog_unmount_reserves_its_target_through_actual_helper_exit ;;
 stopped-target) selected=stopped_catalog_mountpoint_keeps_controls_sync_and_actual_shutdown_owned ;;
 legacy) selected=catalog_unmount_refuses_unproven_reservations_until_external_cleanup ;;
 controls-root) uid=0; selected=retained_catalog_mount_commands_keep_controls_and_sync_live ;;
 controls) selected=retained_catalog_mount_commands_keep_controls_and_sync_live ;;
 *) echo 'Expected replacement, controls, controls-root, legacy or stopped-target' >&2; exit 2 ;;
esac
exec /usr/bin/setpriv --reuid="$uid" --regid="$uid" --clear-groups "$2" \
 --exact "service::tests::catalog_controls::$selected" --ignored --nocapture
