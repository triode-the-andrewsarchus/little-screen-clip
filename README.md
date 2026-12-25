# Little Screen Clip

## Development setup

Run the commands for your distribution, then build from the repository root.
Use a current stable Rust toolchain, Go 1.25+ and a JDK with `javac` 11+.

### Arch Linux

```sh
sudo pacman -Syu --needed base-devel git python cmake pkgconf clang rust go jdk-openjdk \
  openssl libusb systemd-libs wayland libxkbcommon libx11 fontconfig freetype2 lcms2 \
  libheif alsa-lib libpipewire pipewire ffmpeg gstreamer gst-plugins-base \
  gst-plugins-good gst-plugins-bad gst-plugins-ugly gst-libav \
  poppler qpdf ghostscript wl-clipboard wtype xclip
```

If you already use rustup, omit `rust` from the command and run `rustup update stable`.

### Ubuntu 26.04 LTS

Enable the Ubuntu Universe repository if needed. The launch script installs
the remaining ALSA, HEIF, FFmpeg and GStreamer development packages.

```sh
sudo apt update
sudo apt install build-essential git python3 cmake pkg-config clang libclang-dev \
  rustup golang-go default-jdk libssl-dev libusb-1.0-0-dev libudev-dev \
  libwayland-dev libxkbcommon-dev libx11-dev libfontconfig1-dev libfreetype-dev \
  liblcms2-dev libbz2-dev liblzma-dev zlib1g-dev libpipewire-0.3-dev pipewire-bin \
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
