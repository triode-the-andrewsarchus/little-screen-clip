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
. scripts/drive_tools/vm_authority_prompt.sh
cat >/etc/polkit-1/rules.d/00-drive-prompt.rules <<'JS'
polkit.addRule(function(action, subject) {
    if (subject.user !== "drivefixture") return;
    if (action.id === "org.freedesktop.policykit.exec")
        return polkit.Result.AUTH_SELF;
    if (action.id === "org.freedesktop.udisks2.filesystem-unmount-others")
        return polkit.Result.AUTH_SELF;
    if (action.id.indexOf("org.freedesktop.udisks2.open-device") === 0)
        return polkit.Result.YES;
});
JS
case "$2" in
    mount-*)
        sed -i 's/if (action.id === "org.freedesktop.udisks2.filesystem-unmount-others")/if (action.id.indexOf("org.freedesktop.udisks2.filesystem-mount") === 0)/' /etc/polkit-1/rules.d/00-drive-prompt.rules
        cat >/etc/polkit-1/rules.d/00-before-mount.rules <<'JS'
polkit.addRule(function(action, subject) {
    if (subject.user === "drivefixture" &&
        action.id === "org.freedesktop.udisks2.filesystem-unmount-others")
        return polkit.Result.YES;
});
JS
        ;;
esac
/usr/bin/python3 -u scripts/drive_tools/usb_unmount_password.py "$@"
