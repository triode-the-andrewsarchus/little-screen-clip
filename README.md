# Little Screen Clip

See [Portable drives](docs/File%20Manager/portable-drives-user.md) for RAM copies, backups, folder sync and offline catalogs.

## Development setup

Run the commands for your distribution, then build from the repository root.
Use a current stable Rust toolchain, Go 1.25+ and a JDK with `javac` 11+.

### Arch Linux

```sh
sudo pacman -Syu --needed base-devel git python cmake pkgconf clang rust go jdk-openjdk \
  openssl libusb systemd-libs wayland libxkbcommon libx11 fontconfig freetype2 lcms2 \
  libheif alsa-lib libsoxr libpipewire pipewire ffmpeg gstreamer gst-plugins-base \
  gst-plugins-good gst-plugins-bad gst-plugins-ugly gst-libav \
  fuse3 e2fsprogs util-linux udisks2 btrfs-progs patch \
  poppler qpdf ghostscript wl-clipboard wtype xclip
```

If you already use rustup, omit `rust` from the command and run `rustup update stable`.

### Ubuntu 26.04 LTS

Enable the Ubuntu Universe repository if needed. The launch script installs
the remaining audio, video and portable drive dependencies.

```sh
sudo apt update
sudo apt install build-essential git python3 cmake pkg-config clang libclang-dev \
  rustup golang-go default-jdk libssl-dev libusb-1.0-0-dev libudev-dev \
  libwayland-dev libxkbcommon-dev libx11-dev libfontconfig1-dev libfreetype-dev \
  liblcms2-dev libsoxr-dev libbz2-dev liblzma-dev zlib1g-dev libpipewire-0.3-dev pipewire-bin \
  ffmpeg poppler-utils qpdf ghostscript wl-clipboard wtype xclip
rustup default stable
./launch.sh deps
```

## Build and run

```sh
cargo build --workspace --locked
cargo test -p little-clip-core --lib
```

For a release build with packaged helpers, run `./launch.sh build`. The first
build needs network access. Run build commands one at a time.

From a Wayland or X11 session, use `./launch.sh ui` for the workbench or
`./launch.sh files` for the file manager. The workbench starts the daemon
automatically. Without a USB display it runs in virtual mode.

## Optional file readers

BPG uses FFmpeg with HEVC decoding. JPEG XR and HD Photo use `JxrDecApp`.
Install `bubblewrap ffmpeg jxrlib` on Arch or `bubblewrap ffmpeg libjxr-tools`
on Ubuntu. Rust reads the headers even when the decoders are unavailable.

Type 1 and FontForge previews use Python fontTools inside bubblewrap.
Install `python-fonttools bubblewrap` on Arch or `python3-fonttools bubblewrap`
on Ubuntu. The reader leaves fonts uninstalled.

Camera RAW previews use embedded images. Install ExifTool for EXIF, IPTC
and XMP, and LibRaw tools with bubblewrap for additional cameras and
thumbnail formats. On Arch install `perl-image-exiftool libraw bubblewrap`.
On Ubuntu install `libimage-exiftool-perl libraw-bin bubblewrap`.

For GoPro VC-5 files, run `./scripts/prepare_gpr.sh` once to build the
pinned GoPro decoder under `target/gpr-tools` using curl, CMake and a C++
compiler. Alternatively set `LITTLE_CLIP_GPR_TOOLS` to a trusted absolute
path to `gpr_tools`. Development uses `dcraw_emu` inside bubblewrap.

For [faster audio and video strips](crates/clip-media-worker/README.md#fast-strip-previews),
install `nasm dav1d libopenmpt opus libvorbis` on Arch or
`nasm libdav1d-dev libopenmpt-dev libopus-dev libvorbis-dev` on Ubuntu before
`./launch.sh build`. The optional decoder is packaged automatically with matching
FFmpeg headers. Set `LITTLE_CLIP_MEDIA_PREVIEW=0` to use only system FFmpeg.

Tracker playback needs FFmpeg with libopenmpt.

Files reads STEP edges and simple planar solids directly. Build
`clip-scene-worker` alongside Files and install bubblewrap for small STEP
solids. For other STEP surfaces, IGES, BREP and Parasolid, install Open CASCADE
DRAW (`DRAWEXE` or `occt-draw`, including its resources) and bubblewrap.

Foreign PCB import needs KiCad 10 or later with `/usr/bin/kicad-cli pcb import`.
Install bubblewrap for these conversions. For chip layouts, install pip for
the system Python and run `scripts/prepare_klayout.sh`.

Timeline playback of Audacity pitch edits and built-in effects uses the
[isolated Audacity worker](crates/clip-audacity-worker/native/pitch/README.md).
For a partial build, include `-p clip-audacity-worker -p clip-plugin-worker`
alongside the desktop host. Both workers use bubblewrap.

OpenSCAD previews use bubblewrap and the [NeoSCAD worker](crates/clip-scad-worker/README.md).
The launcher builds it automatically. With Cargo, build `-p clip-scad-worker`
alongside Files. Install `openscad` for system font matching and compatibility
with older scripts. To force a specific OpenSCAD installation, set
`LITTLE_CLIP_OPENSCAD_ROOT` to a trusted absolute prefix containing
`bin/openscad` and any private libraries under `lib`. Local builds also check
`target/openscad/usr`. Source and parameter inspection work without a renderer.

Static scene previews use bubblewrap, Python 3, NumPy and Pillow. For
IFC, COLLADA, 3DS and X3D install the Assimp CLI (`assimp` on Arch or
`assimp-utils` on Ubuntu). VRML 2 uses VTK Python bindings (`vtk` on Arch
or `python3-vtk9` on Ubuntu). USD uses the `pxr` bindings from OpenUSD
or the `usd-core` wheel in the optional module directory below.

For additional CAD readers run `scripts/prepare_cad.sh` with one argument
at a time. Choose `dwg`, `parasolid` (also Siemens NX), `rhino`, `solidworks`,
`jt`, `dgn` or `ifc` (IfcOpenShell fallback). The script installs helpers
under `target/cad-tools`. DWG requires a C toolchain and Make, Parasolid
requires Cargo, and the Python readers need system pip and compatible wheels.

The following external readers run in bubblewrap.

- DjVu uses DjVuLibre (`ddjvu` and `djvused`). XPS and OpenXPS use `xpstopng`.
  DPX uses FFmpeg. HEIF sequences also need ffprobe.
- Visio drawings use LibreOffice Draw and Poppler for paginated previews.
- For ERDAS Imagine, Binary Terrain and Surfer grids, install `gdalinfo`
  and `gdal_translate` under `/usr/bin`. GeoTIFF uses the native reader
  first and can fall back to GDAL. SRTM and Arc ASCII grids work without it.
- Outlook bodies stored only as compressed RTF use `clip-design-worker`.
  The launcher builds it. For a manual build, run
  `cargo build -p clip-file-formats --bin clip-design-worker`.
- WordPerfect, Pages and Keynote use `wpd2raw`, `pages2raw` and `key2raw`.
  On Arch install `libwpd libetonyek`. Offline page layout uses Chromium.
- Python 3 and libarchive handle RAR, 7z, Cabinet, DEB and RPM.
- Type 2 AppImage, DMG, raw disk images, SquashFS and ISO 9660 use
  7-Zip for filesystem inventories. On Arch install `7zip`.
- Clip Studio Paint and the full Pixelmator layer viewer need Python 3.11+
  with SQLite. Pixelmator also uses Pillow for some saved images.
  The launcher builds `clip-design-worker` for Pixelmator strips and
  `clip-lottie-worker` for dotLottie playback.
- Vector imports use Python 3, Inkscape with its extensions, librsvg tools,
  Ghostscript and Poppler tools.

Sketch, IDML, Affinity, Pixlr, Dreams, MSI, Arch package and ZIP application
previews run in Rust. See [reader dependencies](docs/format-readers-dev.md)
for the runtime inventory.

Parquet, Arrow IPC, Feather v2, DuckDB, HDF, NetCDF, MATLAB, Zarr
and GRIB readers use the system Python
inside bubblewrap with user namespaces and `--ro-bind-fd` support. With
`uv` installed, add the readers alongside the local Cargo build.

```sh
uv pip install --python /usr/bin/python3 --target target/table-packages 'duckdb>=2,<3' 'pyarrow>=16' numpy h5py pyhdf netCDF4 scipy numcodecs eccodes 'zarr>=3,<4'
```

For a separate installation, set `LITTLE_CLIP_TABLE_PACKAGES` to the
absolute path of a trusted directory containing those Python packages.

## Preview the user guides

Use the native setup above, rustup and Python with `venv` support.
Install `bubblewrap`, `mesa`, `libglvnd` and `librsvg` on Arch, or
`python3-venv`, `bubblewrap`, `libegl-dev`, `libegl-mesa0`, `libgl1-mesa-dri`
and `librsvg2-bin` on Ubuntu. Screen examples require permission to run
`bwrap` with user namespaces. Office previews also need LibreOffice.
For **Engrave full score**, install `lilypond` and `bubblewrap`. ABC and
MusicXML use LilyPond’s `abc2ly` and `musicxml2ly` converters. The staff
excerpt works without those packages.
Match the `wasm-bindgen-cli` version to `wasm-bindgen` in `Cargo.lock`.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked --bin wasm-bindgen
python3 -m venv target/docs-venv
target/docs-venv/bin/python -m pip install markdown-it-py 'Pillow>=11'
target/docs-venv/bin/python scripts/build_docs.py
python3 scripts/serve_docs.py
```

Open the [screen guide](http://127.0.0.1:8317/screens.html) or the
[strip catalog](http://127.0.0.1:8317/). Click a screen to focus it and
press Esc to return to the page. The local server runs the native controls
with sample inputs. Full screens run without desktop services or hardware.
Static hosting of `target/web-docs` shows the initial frames. Rebuild and
restart after edits.

In a `-user.md` guide, `[Audio](strip:audio)` links to the strip page and
`![Waveform](strip:audio)` embeds the row. The [catalog](docs/File%20Manager/file-strips-user.md)
defines the pages and their example IDs. Embed a screen with
`![Photos](screen:files-masonry)`, `![Image studio](screen:viewer-raster)`
or `![Bit math](screen:tool-bit-math)`. Run `target/docs-venv/bin/python scripts/test_build_docs.py`
to check links and fixtures without a native build.
