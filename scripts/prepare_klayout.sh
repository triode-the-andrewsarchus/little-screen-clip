#!/bin/sh
# Optional standalone KLayout bindings for the isolated chip layout reader.
# Pin the manylinux wheels (x86_64 / aarch64, CPython 3.10–3.15).
set -eu
cd "$(dirname "$0")/.."
out="${CARGO_TARGET_DIR:-target}/klayout-tools"
mkdir -p "$out"
tmp=$(mktemp -d "$out/build.XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
TMPDIR="$(cd "$tmp" && pwd)" /usr/bin/python3 -m pip download \
    --no-cache-dir --no-deps --dest "$tmp" --only-binary=:all: \
    --require-hashes -r /dev/stdin <<'WHEELS'
klayout==0.30.14 \
    --hash=sha256:110bd7f4c707580bc0942a1334f148b38e8aca4fe7aa0fc172860c7950268347 \
    --hash=sha256:7e9b3590d29cd001fbe527ba8dbd81dd070fcba10abde4173a6d118635812246 \
    --hash=sha256:e5b1f90c8298e3e2c44d6ad1bd5372cb76fa06b8db16f3b6c63f639d1fc79d38 \
    --hash=sha256:82286493aee53583dc25a34425407fb2282c72af5be20d35316e5cb9f668bc94 \
    --hash=sha256:3bd3312596429e0ec8ee4be1f9b29d02e6664220cd19f87799720d23809ce595 \
    --hash=sha256:430cf0e11aaa8ba1a6fb2767b5100727ff61e015c0fba88f52051a452bce1f60 \
    --hash=sha256:b39d765b9ee054d2bf5355b4d102af44d6980ab5591531266b30a6a1c6864c86 \
    --hash=sha256:af194b9b15dcedf7613f073d6fc25e65ee0e5fba5d101b8b8f338f53086cc3b4 \
    --hash=sha256:bc0fdfee87519dba0fb9ae5b6b52a14c65abdb06cabc291629145b1562517a41 \
    --hash=sha256:5573a1f7925bccce07f1af727b2c20a634b87d5c231e51249dc74e1d8adce2ea \
    --hash=sha256:de419b1fd7e914203830be62595f38b839fd60f5c3c1f3de6889a1e8d1e6bc5b \
    --hash=sha256:122e1297fe54cdc3e8445ad0d4b95a1ad96b53b9fe2d40bb43a1de06680cd7d4
WHEELS
/usr/bin/python3 -IB -m zipfile -e "$tmp"/klayout-*.whl "$tmp/site"
/usr/bin/python3 -IB -c 'import sys; sys.path.insert(0, sys.argv[1]); import klayout.db' "$tmp/site"
for dir in klayout klayout.libs klayout-0.30.14.dist-info; do
    if [ -e "$out/$dir" ]; then mv "$out/$dir" "$tmp/"; fi
    mv "$tmp/site/$dir" "$out/"
done
