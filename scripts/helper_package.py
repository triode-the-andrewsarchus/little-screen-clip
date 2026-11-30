"""Stage generated companion bundles before replacing an existing build artifact."""
from contextlib import contextmanager
import json
from pathlib import Path
import shutil
import tempfile
import subprocess


@contextmanager
def package_directory(output):
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='clip-helper-', dir=output.parent) as temporary:
        stage = Path(temporary) / 'helper'
        stage.mkdir()
        yield stage
        if output.exists():
            shutil.rmtree(output)
        stage.rename(output)


def toml_value(value):
    """Serialize manifest values without depending on their original spelling."""
    if isinstance(value, dict):
        return "{ " + ", ".join(
            f"{json.dumps(key)} = {toml_value(item)}" for key, item in value.items()
        ) + " }"
    if isinstance(value, list):
        return "[" + ", ".join(map(toml_value, value)) + "]"
    return json.dumps(value, ensure_ascii=False)


def manifest_text(tables):
    lines = [f"{json.dumps(key)} = {toml_value(value)}"
             for key, value in tables.items() if not isinstance(value, dict)]
    for table, items in tables.items():
        if isinstance(items, dict):
            lines += [f"[{json.dumps(table)}]"]
            lines += [f"{json.dumps(key)} = {toml_value(value)}" for key, value in items.items()]
            lines.append("")
    return "\n".join(lines)


def dependency_tables(manifest):
    """Yield Cargo's normal, build and development dependencies, including target conditions."""
    for owner in [manifest, *manifest.get("target", {}).values()]:
        for table in ("dependencies", "dev-dependencies", "build-dependencies"):
            yield owner.get(table, {})



def retain_standalone_lockfile(repo, manifest):
    # Resolve the reduced graph while keeping the workspace's locked versions.
    # Prefer the local registry, with a network fallback for uncached targets.
    options = ['--format-version', '1', '--manifest-path', str(manifest)]
    for flags in (['--offline'], []):
        result = subprocess.run(
            ['cargo', 'metadata', *flags, *options],
            cwd=repo, stdout=subprocess.DEVNULL,
        )
        if result.returncode == 0:
            return
    result.check_returncode()
