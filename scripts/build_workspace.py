#!/usr/bin/env python3
"""Build the workspace and discard release artifacts outside its current graph.

Use Cargo's JSON messages, including fresh artifacts, rather than access times or
a disk quota. Only a successful, complete build may authorize cleanup. Build
and sweep entry points hold the same locks through cleanup and packaging.
"""
import filecmp
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

from cargo_cache import cargo_layout, lock_cargo_cache


def artifact_hash(path):
    match = re.search(r"-([0-9a-f]{16})(?:\.|$)", path.name)
    return match[1] if match else None


def retain_path(path, retained, layout):
    """Identify Cargo's hashed unit, including build-script output directories."""
    path = Path(path).resolve()
    if path.parent.name == "release" and path.is_relative_to(layout.target):
        profile = layout.build / path.parent.relative_to(layout.target)
        # Cargo exports final binaries and libraries from its intermediate
        # directory. Separating filesystems can turn hard links into copies.
        candidates = [
            candidate for candidate in (profile / "deps").glob(path.stem.replace("-", "_") + "-*")
            if candidate.is_file() and candidate.suffix == path.suffix
        ]
        matches = [candidate for candidate in candidates if candidate.samefile(path)]
        if not matches:
            matches = [
                candidate for candidate in candidates
                if filecmp.cmp(candidate, path, shallow=False)
            ]
        if not matches:
            raise ValueError(f"No hashed Cargo artifact for {path}")
        for candidate in matches:
            retain_path(candidate, retained, layout)
        return
    if path.parent.name in ("deps", "examples"):
        profile, unit = path.parent.parent, path
    elif path.parent.parent.name == "build":
        profile, unit = path.parents[2], path.parent
    else:
        raise ValueError(f"Unrecognized Cargo output layout: {path}")
    digest = artifact_hash(unit)
    if (profile.name != "release" or not profile.is_relative_to(layout.build)
            or not digest or not (profile / ".fingerprint").is_dir()):
        raise ValueError(f"Unrecognized Cargo unit: {path}")
    retained.setdefault(profile, set()).add(digest)


def prune_artifacts(retained):
    """Remove only hashed Cargo outputs; preserve binaries and bundled helpers."""
    # Validate every profile before deleting anything. Changed Cargo layouts fail
    # closed rather than treating an incomplete inventory as a cleanup plan.
    for profile, hashes in retained.items():
        known = {artifact_hash(p) for p in (profile / ".fingerprint").iterdir()}
        if not hashes or not hashes <= known:
            raise ValueError(f"Incomplete Cargo fingerprint inventory in {profile}")
    removed = 0
    for profile, hashes in retained.items():
        for directory in ("deps", "build", ".fingerprint", "examples"):
            root = profile / directory
            if not root.is_dir() or root.is_symlink():
                continue
            for path in root.iterdir():
                digest = artifact_hash(path)
                if digest is None or digest in hashes or path.is_symlink():
                    continue
                if path.is_dir():
                    shutil.rmtree(path)
                else:
                    path.unlink()
                removed += 1
    print(f"Release cache: removed {removed} obsolete artifact entries; kept current build graph.")


def build_full_workspace(layout):
    retained = {}
    complete = False
    inventory_error = None
    with subprocess.Popen(
        ["cargo", "build", "--release", "--message-format=json-render-diagnostics"],
        stdout=subprocess.PIPE, text=True, pass_fds=layout.lock_fds,
    ) as cargo:
        for line in cargo.stdout:
            try:
                message = json.loads(line)
            except json.JSONDecodeError:
                print(line, end="")
                inventory_error = "Unexpected non-JSON Cargo output"
                continue
            reason = message.get("reason")
            if reason == "compiler-message":
                print(message["message"].get("rendered", ""), end="", file=sys.stderr)
            elif reason == "build-finished":
                complete = message["success"]
            elif reason in ("compiler-artifact", "build-script-executed"):
                paths = (message["filenames"] if reason == "compiler-artifact"
                         else [message["out_dir"]])
                for path in paths:
                    try:
                        retain_path(path, retained, layout)
                    except (OSError, ValueError) as error:
                        inventory_error = str(error)
        result = cargo.wait()
    if result:
        return result
    try:
        if not complete or not retained or inventory_error:
            raise ValueError(inventory_error or "Cargo did not report a complete artifact graph")
        prune_artifacts(retained)
    except (OSError, ValueError) as error:
        print(f"Skipping release cache cleanup: {error}", file=sys.stderr)
    return 0


def build_workspace(arguments=(), *, package=False):
    layout = cargo_layout(arguments)
    with lock_cargo_cache(layout) as layout:
        if arguments:
            result = subprocess.run(
                ["cargo", "build", "--release", *arguments], pass_fds=layout.lock_fds,
            ).returncode
        else:
            result = build_full_workspace(layout)
        if result == 0 and package:
            from build_multisample_helper import build as package_multisample_helper
            from build_media_helper import build as package_media_helper
            package_multisample_helper(skip_build=not arguments, layout=layout)
            package_media_helper(skip_build=not arguments, layout=layout)
            from build_drive_tools import build as package_drive_tools
            package_drive_tools(layout.target / "release" / "drive-tools", layout.target / "drive-tools-source")
    return result


def prune_incremental(directory, keep):
    removed = 0
    freed = 0
    for root in directory.glob("**/incremental"):
        if root.is_symlink() or not root.is_dir():
            continue
        for crate in root.iterdir():
            if not crate.is_dir() or crate.is_symlink():
                continue
            sessions = [path for path in crate.glob("s-*") if path.is_dir() and not path.is_symlink()]
            sessions.sort(key=lambda path: path.stat().st_mtime, reverse=True)
            for path in sessions[keep:]:
                freed += sum(file.stat().st_size for file in path.rglob("*") if file.is_file())
                shutil.rmtree(path)
                # The lock name omits the final working-directory hash.
                path.with_name(path.name.rsplit("-", 1)[0] + ".lock").unlink(missing_ok=True)
                removed += 1
    return removed, freed


def sweep_workspace(keep):
    if not keep.isascii() or not keep.isdigit():
        raise ValueError("Incremental retention must be a non-negative integer")
    layout = cargo_layout()
    with lock_cargo_cache(layout) as layout:
        if shutil.which("cargo-sweep"):
            env = layout.environment()
            env["CARGO_TARGET_DIR"] = str(layout.build)
            maxsize = os.environ.get("LITTLE_CLIP_TARGET_MAXSIZE", "20GB")
            # Installed-toolchain inspection touches fingerprints. Apply the
            # size limit first so that inspection cannot influence its ordering.
            subprocess.run(["cargo", "sweep", "--maxsize", maxsize], env=env, check=True, pass_fds=layout.lock_fds)
            subprocess.run(["cargo", "sweep", "--installed"], env=env, check=True, pass_fds=layout.lock_fds)
        else:
            print("cargo-sweep unavailable; clearing debug artifacts with cargo clean --profile dev.")
            subprocess.run(["cargo", "clean", "--profile", "dev"], check=True, pass_fds=layout.lock_fds)
        removed, freed = prune_incremental(layout.build, int(keep))
        print(f"Pruned {removed} stale incremental sessions, freeing {freed / (1024**3):.2f} GB.")
    return 0


if __name__ == "__main__":
    try:
        if len(sys.argv) == 3 and sys.argv[1] == "--sweep":
            sys.exit(sweep_workspace(sys.argv[2]))
        sys.exit(build_workspace(sys.argv[1:], package=True))
    except (OSError, ValueError, StopIteration, subprocess.CalledProcessError) as error:
        print(f"Workspace build or cleanup failed: {error}", file=sys.stderr)
        sys.exit(1)
