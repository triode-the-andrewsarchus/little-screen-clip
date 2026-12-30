#!/usr/bin/env python3
"""Build the optional strip worker from the same source as clip-media-worker."""
import hashlib
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.request

BINARY = 'clip-media-preview'
VERSION = '9.1'
ARCHIVE = f'ffmpeg-{VERSION}.tar.xz'
# Verified the release tarball with FFmpeg's detached signature and release key
# FCF986EA15E6E293A5644F10B4322F04D67658D8. Keep the archive with the binary.
SHA256 = '1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433'
PACKAGES = ['dav1d', 'libopenmpt', 'opus', 'vorbis', 'zlib', 'liblzma']
# Keep the complete native decoder and demuxer tables, including IFF for DSD.
# All input comes from StreamIo. Only still-image encoders and the filters
# used by video.rs, video/preview.rs and video/timeline.rs are needed.
OPTIONS = [
    '--enable-static', '--disable-shared', '--enable-pic', '--enable-gpl',
    '--disable-programs', '--disable-doc', '--disable-debug', '--disable-autodetect',
    '--disable-network', '--disable-protocols', '--disable-avdevice', '--disable-iconv',
    '--disable-muxers', '--disable-encoders', '--enable-encoder=png,mjpeg',
    '--disable-filters', '--enable-filter=transpose,hflip,vflip,rotate,scale,tpad,fps,tile,trim,setpts,format',
    '--enable-bzlib', '--enable-lzma', '--enable-zlib', '--enable-libdav1d',
    '--enable-libopenmpt', '--enable-libopus', '--enable-libvorbis',
    '--extra-cflags=-fstack-protector-strong -ffunction-sections -fdata-sections -D_FORTIFY_SOURCE=2',
]


def verify(archive):
    with archive.open('rb') as stream:
        digest = hashlib.file_digest(stream, 'sha256').hexdigest()
    if digest != SHA256:
        raise ValueError(f'FFmpeg source checksum mismatch in {archive}')


def download(cache):
    archive = cache / ARCHIVE
    if not archive.is_file():
        if os.environ.get('CARGO_NET_OFFLINE', '').lower() in ('true', '1'):
            raise FileNotFoundError(f'Offline build needs {archive}')
        with tempfile.TemporaryDirectory(dir=cache) as work:
            temporary = Path(work) / ARCHIVE
            with urllib.request.urlopen('https://ffmpeg.org/releases/' + ARCHIVE, timeout=45) as response:
                temporary.write_bytes(response.read(20 << 20))
            verify(temporary)
            temporary.replace(archive)
    else:
        verify(archive)
    return archive


def native_libraries(archive, cache, lock_fds):
    versions = subprocess.check_output(['pkg-config', '--modversion', *PACKAGES])
    flags = [os.environ.get(name, '') for name in ('CC', 'CFLAGS', 'CPPFLAGS', 'LDFLAGS')]
    key = repr((SHA256, OPTIONS, platform.machine(), versions, flags, str(cache))).encode()
    prefix = cache / ('ffmpeg-' + hashlib.sha256(key).hexdigest()[:16])
    ready = prefix / '.complete'
    if ready.is_file():
        return prefix
    print('Building FFmpeg for media previews…', flush=True)
    jobs = min(12, os.cpu_count() or 2)
    with tempfile.TemporaryDirectory(dir=cache) as work:
        with tarfile.open(archive) as bundle:
            bundle.extractall(work, filter='data')
        tree = Path(work) / ARCHIVE.removesuffix('.tar.xz')
        commands = [
            ['./configure', f'--prefix={prefix}', *OPTIONS],
            ['make', f'-j{jobs}'],
            ['make', 'install'],
        ]
        for command in commands:
            subprocess.run(command, cwd=tree, check=True, pass_fds=lock_fds)
    ready.touch()
    return prefix


def compile_worker(source, archive, cache, lock_fds=()):
    prefix = native_libraries(archive, cache, lock_fds)
    # Never replace the general worker or put private FFmpeg libraries on the
    # application's loader path. An independent Cargo target keeps builds apart.
    env = os.environ.copy()
    env.pop('FFMPEG_DIR', None)
    target = cache / 'worker'
    env['CARGO_BUILD_BUILD_DIR'] = str(target)
    env['PKG_CONFIG_PATH'] = os.pathsep.join(filter(None, [
        str(prefix / 'lib/pkgconfig'), env.get('PKG_CONFIG_PATH'),
    ]))
    subprocess.run([
        'cargo', 'build', '--locked', '--offline', '--release', '--target-dir', target,
        '-p', 'clip-media-worker', '--no-default-features', '--features', 'ffmpeg-next/static',
    ], cwd=source, env=env, pass_fds=lock_fds, check=True)
    executable = target / 'release/clip-media-worker'
    dynamic = subprocess.check_output(['readelf', '-d', executable])
    if any(name in dynamic for name in (b'[libav', b'[libswscale', b'[libswresample', b'[libgst')):
        raise ValueError('Unexpected shared media libraries in the preview worker')
    return executable


def check_host_version():
    # Point releases can share the same library ABI number. Don't replace
    # a newer distribution decoder based only on pkg-config --modversion.
    include = subprocess.check_output(
        ['pkg-config', '--variable=includedir', 'libavutil'], text=True).strip()
    header = (Path(include) / 'libavutil/ffversion.h').read_text().splitlines()
    if not any(f'#define FFMPEG_VERSION "{tag}{VERSION}"' in header for tag in ('', 'n')):
        raise ValueError(f'Installed FFmpeg differs from the {VERSION} preview build')


def package(stage, cache, lock_fds):
    """Build inside the staged, vendored companion workspace. Never require a network at runtime."""
    mode = os.environ.get('LITTLE_CLIP_MEDIA_PREVIEW', 'auto')
    if mode == '0':
        return False
    if mode not in ('auto', '1'):
        raise ValueError('LITTLE_CLIP_MEDIA_PREVIEW must be auto, 1 or 0')
    source = stage / 'source'
    try:
        if mode == 'auto':
            check_host_version()
        subprocess.run(['pkg-config', '--exists', *PACKAGES], check=True)
        cache.mkdir(parents=True, exist_ok=True)
        archive = download(cache)
        binary = compile_worker(source, archive, cache, lock_fds)
    except (OSError, ValueError, subprocess.CalledProcessError, tarfile.TarError) as error:
        if mode == '1':
            raise
        print(f'Using the full media worker for previews. {error}', file=sys.stderr)
        return False
    shutil.copyfile(archive, source / ARCHIVE)
    shutil.copyfile(__file__, source / 'build_media_preview.py')
    shutil.copy2(binary, stage / BINARY)
    return True


if __name__ == '__main__':
    # Offline rebuild from a delivered media-helper/source directory.
    root = Path(__file__).resolve().parent
    cache = root / 'target/preview'
    cache.mkdir(parents=True, exist_ok=True)
    verify(root / ARCHIVE)
    worker = compile_worker(root, root / ARCHIVE, cache)
    shutil.copy2(worker, root / 'target' / BINARY)
    print(root / 'target' / BINARY)
