#!/bin/sh
# Private loop-backed backup destination shared by the partition-image guests.
test "${LITTLE_CLIP_DRIVE_VM:-}" = 1
test -f /work/.owned-vm-fixture
test "$(cat /proc/sys/kernel/random/boot_id)" != "$LITTLE_CLIP_HOST_BOOT_ID"
/usr/bin/truncate -s 1G /work/image-backups.btrfs
destination=$(/usr/bin/losetup --find --show /work/image-backups.btrfs)
/usr/bin/mkfs.btrfs --force "$destination"
mkdir -p /work/image-backups
mount -t btrfs "$destination" /work/image-backups
/usr/bin/btrfs subvolume create /work/image-backups/versions
export LITTLE_CLIP_DRIVE_TEST_BACKUP_DIR=/work/image-backups/versions
