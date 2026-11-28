#!/bin/bash
# Run the installed Little Screen Clip user service and a real login-session agent.
set -euo pipefail
test "${LITTLE_CLIP_DRIVE_VM:-}" = 1
test -f /work/.owned-vm-fixture
test "$(cat /proc/sys/kernel/random/boot_id)" != "$LITTLE_CLIP_HOST_BOOT_ID"

capture_results() {
    local result=$?
    /usr/bin/journalctl --no-pager -t polkitd >/work/evidence/polkit-journal.log
    /usr/bin/journalctl --no-pager _SYSTEMD_USER_UNIT=little-screen-clip.service >/work/evidence/manager.log
    for file in /work/auth/ui/{report.json,*password.png,*result.png,files.log,agent.log,failure-state.png} \
        /work/authority/{polkit.log,udisks.log,agent-register.log,agent-events.log} /work/auth/project/little-clipd.log /work/auth/unit-proof.txt; do
        if [ -f "$file" ]; then cp "$file" /work/evidence/; fi
    done
    /usr/bin/tar -C /work/evidence -cf /work/evidence.tar .
    test "$(/usr/bin/stat -c %s /work/evidence.tar)" -le "$(/usr/bin/blockdev --getsize64 /dev/vda)"
    /usr/bin/dd if=/work/evidence.tar of=/dev/vda conv=fsync status=none
    echo "LITTLE_CLIP_VM_RESULT=$result" >/dev/console
    systemctl --force --force poweroff
}

run_suite() {
    test "$(cat /proc/1/comm)" = systemd
    test -b /dev/vda
    mkdir -p /work/evidence /work/authority /etc/fonts
    trap capture_results EXIT
    export PATH=/opt/drive-tools/bin:/usr/bin:/bin
    export LITTLE_CLIP_DRIVE_TEST_SYSTEMD=1
    printf '%s\n' '<fontconfig><dir>/usr/share/fonts</dir><cachedir>/tmp/clip-guest-fonts</cachedir></fontconfig>' >/etc/fonts/fonts.conf
    /usr/bin/dbus-monitor --system \
        "type='method_call',interface='org.freedesktop.PolicyKit1.Authority',member='RegisterAuthenticationAgent'" \
        "type='method_call',interface='org.freedesktop.PolicyKit1.Authority',member='RegisterAuthenticationAgentWithOptions'" \
        "type='method_call',interface='org.freedesktop.PolicyKit1.Authority',member='CheckAuthorization'" \
        "type='method_call',interface='org.freedesktop.UDisks2.Block',member='OpenForBackup'" \
        >/work/authority/agent-register.log 2>&1 &
    /usr/bin/dbus-monitor --system --profile \
        "interface='org.freedesktop.PolicyKit1.AuthenticationAgent'" \
        >/work/authority/agent-events.log 2>&1 &
    /bin/sh scripts/drive_tools/vm_images.sh /bin/bash /guest-test --case "$@"
}

run_case() {
    if [ "$LITTLE_CLIP_DRIVE_TEST_FILESYSTEM" != vfat ]; then
        echo "GUEST_LOGIN_AUTH_SKIPPED=$LITTLE_CLIP_DRIVE_TEST_FILESYSTEM"
        return
    fi
    . scripts/drive_tools/vm_authority_prompt.sh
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
        printf 'Retain mounted access for the requesting user\n' >/work/media/restoration.txt
    fi
    local build=$1 tessdata=$2 appearance=$3
    systemd-run --no-ask-password --wait --pipe --unit=owned-drive-login --uid=1337 --gid=1337 \
        --working-directory="$PWD" --property=PAMName=drive-fixture \
        --setenv=XDG_SESSION_TYPE=wayland --setenv=XDG_SESSION_CLASS=user --setenv=XDG_SESSION_DESKTOP=niri \
        --setenv=FONTCONFIG_FILE=/etc/fonts/fonts.conf --setenv=OMP_THREAD_LIMIT=1 \
        --setenv=TMPDIR="$TMPDIR" --setenv=TESSDATA_PREFIX="$tessdata" \
        --setenv=LITTLE_CLIP_DRIVE_VM=1 --setenv=LITTLE_CLIP_HOST_BOOT_ID="$LITTLE_CLIP_HOST_BOOT_ID" \
        --setenv=LITTLE_CLIP_DRIVE_TEST_PARTUUID="$LITTLE_CLIP_DRIVE_TEST_PARTUUID" \
        --setenv=LITTLE_CLIP_DRIVE_TEST_UNMOUNT_AUTH="${LITTLE_CLIP_DRIVE_TEST_UNMOUNT_AUTH:-0}" \
        --setenv=LITTLE_CLIP_DRIVE_TEST_PASSWORD_FILE="$LITTLE_CLIP_DRIVE_TEST_PASSWORD_FILE" \
        /usr/bin/python3 -u scripts/portable_drive_systemd_acceptance.py \
        --appearance "$appearance" --output-dir /work/auth/ui --binary "$build/clip-file-manager" \
        --drive-build-dir "$build"
}

boot_systemd() {
    test "$$" -eq 1
    test "$#" -eq 3
    mkdir -p /run /var /etc/systemd/system /etc/pam.d /work/auth
    ln -s /run /var/run
    ln -s /usr/bin/bash /bin/bash
    ln -s /usr/lib/os-release /etc/os-release
    /usr/bin/dbus-uuidgen --ensure=/etc/machine-id
    cat >/etc/passwd <<'ACCOUNTS'
root:x:0:0:root:/root:/bin/sh
drivefixture:x:1337:1337:Owned Drive Fixture:/work/auth:/bin/sh
dbus:x:81:81:System Message Bus:/:/bin/sh
nobody:x:65534:65534:Fixture denial:/:/bin/sh
polkitd:x:102:102:PolicyKit:/:/bin/sh
ACCOUNTS
    cat >/etc/group <<'GROUPS'
root:x:0:
drivefixture:x:1337:
dbus:x:81:
nobody:x:65534:
polkitd:x:102:
GROUPS
    chown 1337:1337 /work/auth
    printf 'account required pam_permit.so\nsession required pam_systemd.so\n' >/etc/pam.d/drive-fixture
    cp /etc/pam.d/drive-fixture /etc/pam.d/systemd-user
    cat >/etc/systemd/system/clip-guest.target <<'UNIT'
[Unit]
Description=Owned drive test target
Requires=clip-drive-test.service
UNIT
    cat >/etc/systemd/system/clip-drive-test.service <<'UNIT'
[Unit]
Description=Drive image authorization through a real logind session
Wants=systemd-logind.service
After=systemd-logind.service
[Service]
Type=oneshot
ExecStart=/bin/bash /work/clip-drive-test
StandardOutput=journal+console
StandardError=journal+console
UNIT
    {
        printf 'cd %q\n' "$PWD"
        printf 'export LITTLE_CLIP_DRIVE_VM=1 LITTLE_CLIP_HOST_BOOT_ID=%q\n' "$LITTLE_CLIP_HOST_BOOT_ID"
        printf 'exec /bin/bash /guest-test --suite '
        printf '%q ' "$@"
        printf '\n'
    } >/work/clip-drive-test
    exec /usr/lib/systemd/systemd --unit=clip-guest.target
}

case "${1:-}" in
    --suite) shift; run_suite "$@" ;;
    --case) shift; run_case "$@" ;;
    *) boot_systemd "$@" ;;
esac
