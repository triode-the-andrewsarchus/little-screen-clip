#!/bin/sh
set -eu
test "${LITTLE_CLIP_DRIVE_VM:-}" = 1
test -f /work/.owned-vm-fixture
test "$(cat /proc/sys/kernel/random/boot_id)" != "$LITTLE_CLIP_HOST_BOOT_ID"
if [ "${1:-}" != --case ]; then
    test "$#" -eq 3
    exec /bin/sh scripts/drive_tools/vm_usb_writeback.sh --filesystem "$2" --partitioned \
        /bin/sh /guest-test --case "$1" "$3"
fi
shift
case "$2" in
    mount-*) export LITTLE_CLIP_DRIVE_TEST_UNMOUNT_AUTH=mount ;;
    *) export LITTLE_CLIP_DRIVE_TEST_UNMOUNT_AUTH=1 ;;
esac
. scripts/drive_tools/vm_authority_prompt.sh
/usr/bin/python3 -u scripts/drive_tools/usb_unmount_password.py "$@"
