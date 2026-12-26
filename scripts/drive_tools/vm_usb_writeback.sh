#!/bin/sh
# Native application I/O only against the runner's owned emulated USB artifact.
set -eu
test "${LITTLE_CLIP_DRIVE_VM:-}" = 1
test -f /work/.owned-vm-fixture
test "$(cat /proc/sys/kernel/random/boot_id)" != "$LITTLE_CLIP_HOST_BOOT_ID"
filesystem=vfat
if [ "${1:-}" = --filesystem ]; then
    filesystem=$2
    shift 2
fi
partitioned=0
if [ "${1:-}" = --partitioned ]; then
    partitioned=1
    shift
fi
btrfs_destination=0
if [ "${1:-}" = --btrfs-destination ]; then
    btrfs_destination=1
    shift
fi
test "$#" -gt 0
for attempt in $(/usr/bin/seq 1 200); do
    if [ -b /dev/sda ]; then break; fi
    /usr/bin/sleep 0.05
done
test -b /dev/sda
test "$(cat /sys/class/block/sda/removable)" = 1
media=/dev/sda
if [ "$partitioned" = 1 ]; then
    . scripts/drive_tools/vm_authority.sh
    printf 'label: gpt\nstart=2048, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7\n' |
        /usr/bin/sfdisk "$media"
    media=/dev/sda1
    /usr/bin/udevadm settle --timeout=10
    test -b "$media"
    export LITTLE_CLIP_DRIVE_TEST_AUTHORITY=1
fi
if [ "$btrfs_destination" = 1 ]; then
    . scripts/drive_tools/vm_btrfs_destination.sh
fi
case $filesystem in
    vfat) /usr/bin/mkfs.fat -F 32 "$media" ;;
    exfat) /usr/bin/mkfs.exfat "$media" ;;
    ntfs3)
        formatter=$(command -v mkntfs)
        LD_LIBRARY_PATH=/opt/drive-tools/lib "$formatter" --force --quick "$media"
        ;;
    *) exit 2 ;;
esac
mkdir -p /work/media
/usr/bin/mount --internal-only -t "$filesystem" "$media" /work/media
export LITTLE_CLIP_DRIVE_TEST_SOURCE_DIR=/work/media
export LITTLE_CLIP_DRIVE_TEST_DEVICE="$media"
export LITTLE_CLIP_DRIVE_TEST_FILESYSTEM=$filesystem
export LITTLE_CLIP_DRIVE_TEST_CAPACITY=$(/usr/bin/blockdev --getsize64 "$media")
export LITTLE_CLIP_DRIVE_TEST_UUID=$(/usr/bin/blkid -p -s UUID -o value "$media")
export LITTLE_CLIP_DRIVE_TEST_DISK_SEQUENCE=$(/usr/bin/blockdev --getdiskseq "$media")
# Production discovery reads udev properties through lsblk. Populate the
# guest's private database and keep its listener live through replug.
if [ "$partitioned" = 0 ]; then
    mkdir -p /run/udev
    /usr/lib/systemd/systemd-udevd --daemon > /work/usb-udev.log 2>&1
fi
/usr/bin/udevadm trigger --action=change "/sys/class/block/${media##*/}"
/usr/bin/udevadm settle --timeout=10
test "$(/usr/bin/lsblk -dnro UUID "$media")" = "$LITTLE_CLIP_DRIVE_TEST_UUID"
export LITTLE_CLIP_DRIVE_TEST_PARTUUID=$(/usr/bin/lsblk -dnro PARTUUID "$media")
if "$@"; then result=0; else result=$?; fi
if /usr/bin/findmnt -rn -M /work/media; then /usr/bin/umount --lazy /work/media; fi
echo "USB_WRITEBACK_RESULT=$result"
exit "$result"
