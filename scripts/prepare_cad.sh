#!/bin/sh
# Install optional CAD conversion tools locally. No system packages are changed.
set -eu
cd "$(dirname "$0")/.."
out="${CARGO_TARGET_DIR:-target}/cad-tools"
mkdir -p "$out/packages"
tmp=$(mktemp -d "$out/build.XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT

fetch() {
    curl -fLsS --retry 2 --max-time 180 "$1" -o "$tmp/source"
    printf '%s  %s\n' "$2" "$tmp/source" | sha256sum -c -
    tar -xf "$tmp/source" -C "$tmp"
}

case "${1:-}" in
    dwg)
        version=0.15
        fetch "https://github.com/LibreDWG/libredwg/releases/download/$version/libredwg-$version.tar.xz" \
            fa24ad4798fcb68ac3432bc6658f037a58d094bde764fa2ca32d86a25266b48d
        src="$tmp/libredwg-$version"
        (
            cd "$src"
            CFLAGS='-O1 -g0' ./configure --disable-python --disable-shared --enable-static
            make -j"${JOBS:-3}" -C src
            make -C programs dwg2dxf
        )
        install -m644 "$src/COPYING" "$out/COPYING-LibreDWG"
        mv -f "$tmp/source" "$out/libredwg-$version.tar.xz"
        mv -f "$src/programs/dwg2dxf" "$out/dwg2dxf"
        ;;
    rhino|ifc|dgn|jt)
        # Numpy is shared with the existing scene reader.
        case "$1" in
            rhino) set -- rhino3dm==9.2.0 ;;
            ifc) set -- ifcopenshell==0.9.0.post1 lark==1.3.1 isodate==0.7.2 pyparsing==3.2.5 \
                    python-dateutil==2.9.0.post0 six==1.17.0 typing-extensions==4.15.0 shapely==2.1.2 ;;
            dgn) set -- pyogrio==0.13.0 shapely==2.1.2 packaging==25.0 certifi==2025.11.12 ;;
            jt) set -- cq-jt==0.3.0 ;;
        esac
        /usr/bin/python3 -m pip install --disable-pip-version-check --no-cache-dir \
            --only-binary=:all: --no-deps --upgrade --target "$out/packages" "$@"
        ;;
    parasolid)
        revision=aff3d7869e85960893a16a6e9547f4ee547fe69f
        fetch "https://codeload.github.com/41Opty41/solidcraft-parasolid/tar.gz/$revision" \
            7aa81f2c7176b178d77ca2be7fcbacf4286ace0d67f573ad8af68645d4cac024
        src="$tmp/solidcraft-parasolid-$revision"
        cargo build --locked --release --manifest-path "$src/Cargo.toml" \
            --target-dir "$tmp/target" --package xtopen-cli
        install -m644 "$src/LICENSE-MIT" "$out/LICENSE-xtopen"
        mv -f "$tmp/target/release/xtopen-cli" "$out/xtopen-cli"
        ;;
    solidworks)
        revision=31d3b5a9b115d9cbfc19bbf10906fcc29e8e3c57
        fetch "https://codeload.github.com/XRTC5/sldprt-export/tar.gz/$revision" \
            e737bac833b3ac2c3e858f30fbd56129a6d0fda8303723fc0c7d7787038e8254
        src="$tmp/sldprt-export-$revision"
        install -m644 "$src/LICENSE" "$out/LICENSE-sldprt-export"
        install -Dm644 -t "$out/packages/sldprt" "$src"/src/sldprt/*.py
        ;;
    *)
        echo "Usage: $0 dwg|rhino|solidworks|ifc|dgn|jt|parasolid" >&2
        exit 2
        ;;
esac
