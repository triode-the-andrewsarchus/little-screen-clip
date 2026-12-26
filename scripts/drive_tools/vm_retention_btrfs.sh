#!/bin/sh
# Run retirement recovery and reader checks as an ordinary owner on private Btrfs.
set -eu
test "${LITTLE_CLIP_DRIVE_VM:-}" = 1
test -f /work/.owned-vm-fixture
test "$(cat /proc/sys/kernel/random/boot_id)" != "$LITTLE_CLIP_HOST_BOOT_ID"
test "$#" -eq 3
build=$1
test_binary=$2
case $3 in
    active) selected=backup::retention::tests::in_flight_publication_or_image_control_protects_its_referenced_version ;;
    recovery) selected=backup::retention::tests::retirement_reopens_after_each_durable_filesystem_boundary ;;
    fallback) selected=backup::retention::tests::real_btrfs_retention_falls_back_to_owned_vfs_removal_without_elevation ;;
    readers) selected=catalog::tests::provider_tests::retention::real_fuse_provider_lease_survives_missing_catalog_status ;;
    prune) selected=service::tests::maintenance::real_prune_keeps_controls_and_an_independent_pair_live_until_cleanup_completes ;;
    startup) selected=service::tests::maintenance::real_startup_retirement_recovery_runs_while_controls_and_an_independent_pair_progress ;;
    *) exit 2 ;;
esac
. scripts/drive_tools/vm_authority.sh
. scripts/drive_tools/vm_btrfs_destination.sh
mkdir -p /work/image-backups/work
chmod 1777 /work/image-backups/work
chown 65534:65534 "$LITTLE_CLIP_DRIVE_TEST_BACKUP_DIR"
export TMPDIR=/work/image-backups/work
export LITTLE_CLIP_DRIVE_RETENTION_DESTINATION=$LITTLE_CLIP_DRIVE_TEST_BACKUP_DIR
export LITTLE_CLIP_DRIVE_MOUNT_HELPER="$build/clip-drive-mount"
export LITTLE_CLIP_RAM_FS_HELPER="$PWD/target/debug/drive-tools/fuse2fs"
set -- "$test_binary" --exact "$selected" --nocapture
# The journal recovery and active-version checks are ordinary unit tests.
case $selected in
    *retirement_reopens_after_each_durable_filesystem_boundary|*in_flight_publication_or_image_control_protects_its_referenced_version) ;;
    *) set -- "$@" --ignored ;;
esac
/usr/bin/setpriv --reuid=65534 --regid=65534 --clear-groups "$@"
