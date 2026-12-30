#!/usr/bin/env python3
"""Build/package the isolated media worker and its minimal rebuildable workspace."""
import argparse
from contextlib import nullcontext
import json
from pathlib import Path
import shutil
import subprocess
import tomllib

import build_media_preview
from cargo_cache import cargo_layout, lock_cargo_cache
from helper_package import dependency_tables, manifest_text, package_directory, retain_standalone_lockfile


def build(output=None, skip_build=False, profile='release', layout=None):
    repo = Path(__file__).resolve().parents[1]
    lock = nullcontext(layout) if layout is not None else lock_cargo_cache(cargo_layout(cwd=repo))
    with lock as layout:
        package(output, skip_build, profile, layout)


def vendor_sources(repo, source):
    vendor = source / 'vendor'
    arguments = ['--locked', '--versioned-dirs', '--manifest-path', source / 'Cargo.toml', vendor]
    command = ['cargo', 'vendor']
    try:
        settings = subprocess.check_output([*command, '--offline', *arguments], cwd=repo, text=True)
    except subprocess.CalledProcessError:
        settings = subprocess.check_output([*command, *arguments], cwd=repo, text=True)
    config = source / '.cargo/config.toml'
    config.parent.mkdir()
    # Cargo emits an absolute staging path. Keep the delivered bundle movable.
    config.write_text(settings.replace(str(vendor), 'vendor'))


def package(output, skip_build, profile, layout):
    repo = Path(__file__).resolve().parents[1]
    target = layout.target
    if not skip_build:
        command = ['cargo', 'build', '-p', 'clip-media-worker']
        if profile == 'release':
            command.append('--release')
        subprocess.run(command, cwd=repo, env=layout.environment(), check=True, pass_fds=layout.lock_fds)
    binary = target / profile / 'clip-media-worker'
    output = output or binary.parent / 'media-helper'
    workspace = tomllib.loads((repo / 'Cargo.toml').read_text())['workspace']
    crates = ['clip-media-worker', 'clip-media-protocol']
    with package_directory(output) as stage:
        shutil.copy2(binary, stage / 'clip-media-worker')
        source = stage / 'source'
        for name in crates:
            shutil.copytree(repo / 'crates' / name, source / 'crates' / name)
        # Executable tests share canonical fixtures owned by core, not core code.
        fixtures = Path('crates/little-clip-core/tests/fixtures/video')
        shutil.copytree(repo / fixtures, source / fixtures)
        dependencies = set()
        for name in crates:
            manifest = tomllib.loads((source / 'crates' / name / 'Cargo.toml').read_text())
            for table in dependency_tables(manifest):
                dependencies.update(
                    key for key, value in table.items()
                    if isinstance(value, dict) and value.get('workspace')
                )
        manifest = {
            'workspace': {
                'resolver': '2',
                'members': ['crates/' + name for name in crates],
                'package': workspace['package'],
                'lints': workspace['lints'],
                'dependencies': {key: workspace['dependencies'][key] for key in sorted(dependencies)},
            },
            'profile': {'dev': {'debug': 'line-tables-only', 'incremental': False}},
        }
        (source / 'Cargo.toml').write_text(manifest_text(manifest))
        shutil.copyfile(repo / 'Cargo.lock', source / 'Cargo.lock')
        retain_standalone_lockfile(repo, source / 'Cargo.toml')
        vendor_sources(repo, source)
        for relative in ['scripts/timelens-GPL-2.0.txt', 'docs/audio/media_backend_migration-dev.md', 'docs/audio/embedded_video_playback-dev.md']:
            destination = source / relative
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(repo / relative, destination)
        shutil.copyfile(repo / 'scripts/timelens-GPL-2.0.txt', stage / 'COPYING')
        readme = (repo / 'crates/clip-media-worker/README.md').read_text()
        readme = readme.replace('../../scripts/timelens-GPL-2.0.txt', 'COPYING')
        readme = readme.replace('../../docs/audio/media_backend_migration-dev.md', 'source/docs/audio/media_backend_migration-dev.md')
        (stage / 'README.md').write_text(readme)
        details = {
            'implementation': 'rust-ffmpeg-next-gstreamer', 'license': 'GPL-2.0-or-later',
            'profile': profile, 'native_libraries': 'FFmpeg 9 and GStreamer 1.24+ shared libraries/plugins required',
            'source_build': 'cd source && cargo build --release --locked --offline -p clip-media-worker',
        }
        if profile == 'release' and build_media_preview.package(
                stage, target / 'media-preview-source', layout.lock_fds):
            details['preview'] = {
                'executable': build_media_preview.BINARY,
                'source': build_media_preview.ARCHIVE,
                'sha256': build_media_preview.SHA256,
                'source_build': 'python3 source/build_media_preview.py',
            }
        (stage / 'build.json').write_text(json.dumps(details, indent=2) + '\n')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output-dir', type=Path)
    parser.add_argument('--profile', choices=['debug', 'release'], default='release')
    parser.add_argument('--skip-build', action='store_true')
    args = parser.parse_args()
    build(args.output_dir.resolve() if args.output_dir else None, args.skip_build, args.profile)


if __name__ == '__main__':
    main()
