#!/bin/sh
# Configure a disposable unprivileged account and a real PAM password challenge.
set -eu
test "${LITTLE_CLIP_DRIVE_VM:-}" = 1
test -f /work/.owned-vm-fixture
test "$(cat /proc/sys/kernel/random/boot_id)" != "$LITTLE_CLIP_HOST_BOOT_ID"
mkdir -p /etc/pam.d /run/polkit /work/auth/tmp
if /usr/bin/getent passwd drivefixture >/dev/null; then
    test "$(id -u drivefixture):$(id -g drivefixture)" = 1337:1337
else
    echo 'drivefixture:x:1337:1337:Owned Drive Fixture:/work/auth:/bin/sh' >>/etc/passwd
    echo 'drivefixture:x:1337:' >>/etc/group
fi
chmod 0700 /work/auth
chown 1337:1337 /work/auth /work/auth/tmp
export TMPDIR=/work/auth/tmp
chmod 1777 /tmp
password=$(/usr/bin/python3 -c 'import secrets; print(secrets.token_hex(12))')
hash=$(printf '%s\n' "$password" | /usr/bin/openssl passwd -6 -stdin)
(umask 077; printf 'root:!:19000:0:99999:7:::\ndrivefixture:%s:19000:0:99999:7:::\n' "$hash" >/etc/shadow)
(umask 077; printf '%s\n' "$password" >/work/auth/password)
chown 1337:1337 /work/auth/password
unset password hash
export LITTLE_CLIP_DRIVE_TEST_PASSWORD_FILE=/work/auth/password
printf 'auth required pam_unix.so\naccount required pam_unix.so\nsession required pam_permit.so\n' >/etc/pam.d/polkit-1
cat >/etc/polkit-1/rules.d/00-drive-prompt.rules <<'JS'
polkit.addRule(function(action, subject) {
    if (subject.user !== "drivefixture") {
        return;
    }
    if (action.id.indexOf("org.freedesktop.udisks2.open-device") === 0) {
        return polkit.Result.AUTH_SELF;
    }
    if (action.id.indexOf("org.freedesktop.udisks2.filesystem-mount") === 0 ||
        action.id === "org.freedesktop.udisks2.filesystem-unmount-others") {
        return polkit.Result.YES;
    }
});
JS
/usr/bin/systemd-socket-activate --accept --inetd --listen=/run/polkit/agent-helper.socket \
    /usr/lib/polkit-1/polkit-agent-helper-1 --socket-activated >/work/auth-helper.log 2>&1 &
for attempt in $(seq 1 40); do
    if [ -S /run/polkit/agent-helper.socket ]; then break; fi
    sleep 0.1
done
chmod 0666 /run/polkit/agent-helper.socket
mkdir -p /dev/pts
if ! /usr/bin/mountpoint -q /dev/pts; then
    /usr/bin/mount -t devpts -o mode=0620,ptmxmode=0666 devpts /dev/pts
fi
# Keep the sidebar label readable for the FAT32 desktop fixture.
if [ "$LITTLE_CLIP_DRIVE_TEST_FILESYSTEM" = vfat ]; then
    /usr/bin/umount /work/media
    /usr/bin/fatlabel "$LITTLE_CLIP_DRIVE_TEST_DEVICE" DRIVEAUTH
    /usr/bin/udevadm trigger --action=change "/sys/class/block/${LITTLE_CLIP_DRIVE_TEST_DEVICE##*/}"
    /usr/bin/udevadm settle --timeout=10
    /usr/bin/mount --internal-only -t vfat "$LITTLE_CLIP_DRIVE_TEST_DEVICE" /work/media
fi

    if [ "${LITTLE_CLIP_DRIVE_TEST_UNMOUNT_AUTH:-0}" != 0 ]; then
        cat >/etc/polkit-1/rules.d/00-drive-prompt.rules <<'JS'
polkit.addRule(function(action, subject) {
    if (subject.user !== "drivefixture") return;
    if (action.id === "org.freedesktop.policykit.exec" ||
        action.id === "org.freedesktop.udisks2.filesystem-unmount-others")
        return polkit.Result.AUTH_SELF;
    if (action.id.indexOf("org.freedesktop.udisks2.open-device") === 0 ||
        action.id.indexOf("org.freedesktop.udisks2.filesystem-mount") === 0)
        return polkit.Result.YES;
});
JS
    fi
    if [ "${LITTLE_CLIP_DRIVE_TEST_UNMOUNT_AUTH:-0}" = mount ]; then
        cat >/etc/polkit-1/rules.d/00-before-restore.rules <<'JS'
polkit.addRule(function(action, subject) {
    if (subject.user !== "drivefixture") return;
    if (action.id.indexOf("org.freedesktop.udisks2.filesystem-mount") === 0)
        return polkit.Result.AUTH_SELF;
    if (action.id === "org.freedesktop.udisks2.filesystem-unmount-others")
        return polkit.Result.YES;
});
JS
    fi
