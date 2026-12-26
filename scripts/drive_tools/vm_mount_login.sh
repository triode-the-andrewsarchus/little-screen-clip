#!/bin/bash
# Exercise restoration authorization through the installed service and desktop agent.
set -euo pipefail
test "${LITTLE_CLIP_DRIVE_VM:-}" = 1
export LITTLE_CLIP_DRIVE_TEST_UNMOUNT_AUTH=mount
exec /usr/bin/bash scripts/drive_tools/vm_image_login.sh "$@"
