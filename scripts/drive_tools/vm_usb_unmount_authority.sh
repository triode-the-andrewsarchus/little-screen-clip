#!/bin/sh
# Verify an authorization-required automatic unmount in the owned USB guest.
set -eu
test "${LITTLE_CLIP_DRIVE_VM:-}" = 1
test -f /work/.owned-vm-fixture
test "$(cat /proc/sys/kernel/random/boot_id)" != "$LITTLE_CLIP_HOST_BOOT_ID"
if [ "${1:-}" != --case ]; then
    test "$#" -eq 2
    exec /bin/sh scripts/drive_tools/vm_usb_writeback.sh --filesystem "$2" --partitioned \
        /bin/sh /guest-test --case "$1"
fi
shift
mkdir -p /etc/pam.d
printf 'account required pam_permit.so\nsession required pam_permit.so\n' >/etc/pam.d/polkit-1

cat >/etc/polkit-1/rules.d/00-authorization-test.rules <<'JS'
polkit.addRule(function(action, subject) {
    if (subject.user !== "nobody") {
        return;
    }
    if (action.id === "org.freedesktop.udisks2.filesystem-unmount-others") {
        return polkit.Result.AUTH_SELF;
    }
    if (action.id.indexOf("org.freedesktop.udisks2.open-device") === 0) {
        return polkit.Result.YES;
    }
});
JS
/usr/bin/python3 -u scripts/drive_tools/usb_unmount_authority.py "$1"
