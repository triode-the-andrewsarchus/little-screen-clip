#!/usr/bin/env python3
"""Build/package the separate native LGPL NKI reader with replaceable source."""
import argparse
from contextlib import nullcontext
import json
import shutil
import subprocess
import tomllib
from pathlib import Path

from cargo_cache import cargo_layout, lock_cargo_cache
from helper_package import dependency_tables, manifest_text, package_directory, retain_standalone_lockfile


def build(output=None, skip_build=False, layout=None):
    repo = Path(__file__).resolve().parents[1]
    lock = nullcontext(layout) if layout is not None else lock_cargo_cache(cargo_layout(cwd=repo))
    with lock as layout:
        package(output, skip_build, layout)


def package(output, skip_build, layout):
    repo = Path(__file__).resolve().parents[1]
    source = repo / 'crates/little-clip-nki'
    target = layout.target
    if not skip_build:
        subprocess.run(['cargo', 'build', '--release', '-p', 'little-clip-nki'],
                       cwd=repo, env=layout.environment(), check=True, pass_fds=layout.lock_fds)
    binary = target / 'release/little-clip-nki'
    output = output or binary.parent / 'nki-helper'
    with package_directory(output) as stage:
        shutil.copy2(binary, stage / 'little-clip-nki')
        shutil.copytree(source, stage / 'source')
        # Resolve workspace inheritance so the delivered source builds on its own.
        manifest = tomllib.loads((source / 'Cargo.toml').read_text())
        workspace = tomllib.loads((repo / 'Cargo.toml').read_text())['workspace']
        for key, value in manifest['package'].items():
            if isinstance(value, dict) and value.get('workspace'):
                manifest['package'][key] = workspace['package'][key]
        for dependencies in dependency_tables(manifest):
            for key, value in dependencies.items():
                if isinstance(value, dict) and value.get('workspace'):
                    base = workspace['dependencies'][key]
                    overrides = {field: item for field, item in value.items() if field != 'workspace'}
                    if overrides:
                        base = {'version': base} if isinstance(base, str) else base.copy()
                        if 'features' in overrides:
                            overrides['features'] = list(dict.fromkeys(
                                base.get('features', []) + overrides['features']
                            ))
                        base.update(overrides)
                    dependencies[key] = base
        manifest['workspace'] = {'lints': workspace['lints']}
        manifest['profile'] = {'dev': {'debug': 'line-tables-only', 'incremental': False}}
        (stage / 'source/Cargo.toml').write_text(manifest_text(manifest))
        shutil.copyfile(repo / 'Cargo.lock', stage / 'source/Cargo.lock')
        retain_standalone_lockfile(repo, stage / 'source/Cargo.toml')
        for name in ['README.md', 'COPYING', 'COPYING.LESSER', 'THIRD_PARTY_NOTICES']:
            shutil.copyfile(source / name, stage / name)
        (stage / 'build.json').write_text(json.dumps({'implementation': 'native-rust', 'license': 'LGPL-3.0-only'}, indent=2) + '\n')



def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output-dir', type=Path, help='Defaults to nki-helper beside the release executable')
    parser.add_argument('--skip-build', action='store_true', help='Package a successful existing workspace build')
    args = parser.parse_args()
    build(args.output_dir.resolve() if args.output_dir else None, args.skip_build)


if __name__ == '__main__':
    main()
