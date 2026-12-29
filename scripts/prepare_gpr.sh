#!/bin/sh
# Optional VC-5 to DNG converter for explicit GoPro RAW development.
set -eu
cd "$(dirname "$0")/.."
out="${CARGO_TARGET_DIR:-target}/gpr-tools"
mkdir -p "$out"
tmp=$(mktemp -d "$out/build.XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
revision=446c736a38fb14f51343605c0780d347dc602f89
digest=ddb09f4910f07f43e7d93dbda41d20a6af572be5ac7032052f2fa24b33aeeb0c
curl -fLsS --retry 2 --max-time 180 "https://codeload.github.com/gopro/gpr/tar.gz/$revision" -o "$tmp/gpr.tar.gz"
printf '%s  %s\n' "$digest" "$tmp/gpr.tar.gz" | sha256sum -c -
tar -xzf "$tmp/gpr.tar.gz" -C "$tmp"
src="$tmp/gpr-$revision"
cmake -S "$src" -B "$tmp/build" -DCMAKE_BUILD_TYPE=Release -DCMAKE_POLICY_VERSION_MINIMUM=3.5
cmake --build "$tmp/build" --target gpr_tools --parallel "${CMAKE_BUILD_PARALLEL_LEVEL:-4}"
install -m 644 "$src/LICENSE-MIT" "$out/LICENSE-MIT"
mv -f "$tmp/build/source/app/gpr_tools/gpr_tools" "$out/gpr_tools"
