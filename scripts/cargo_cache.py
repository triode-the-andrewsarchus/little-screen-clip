"""Coordinate build and cleanup commands that share a Cargo cache."""
from contextlib import ExitStack, contextmanager
from dataclasses import dataclass, field, replace
import fcntl
import json
import os
from pathlib import Path
import subprocess
import sys


@dataclass(frozen=True)
class CargoLayout:
    target: Path
    build: Path
    lock_fds: tuple[int, ...] = field(default=(), compare=False)

    def environment(self):
        return {
            **os.environ,
            "CARGO_TARGET_DIR": str(self.target),
            "CARGO_BUILD_BUILD_DIR": str(self.build),
        }


def cargo_layout(arguments=(), *, cwd=None):
    command = ["cargo", "metadata", "--no-deps", "--format-version", "1"]
    env = os.environ.copy()
    args = iter(arguments)
    for arg in args:
        if arg == "--":
            break
        if arg in ("--config", "--manifest-path"):
            command.extend([arg, next(args)])
        elif arg.startswith(("--config=", "--manifest-path=")):
            command.append(arg)
        elif arg == "--target-dir":
            env["CARGO_TARGET_DIR"] = next(args)
        elif arg.startswith("--target-dir="):
            env["CARGO_TARGET_DIR"] = arg.split("=", 1)[1]
    metadata = json.loads(subprocess.check_output(command, text=True, env=env, cwd=cwd))
    target = Path(metadata["target_directory"]).resolve()
    build = Path(metadata.get("build_directory", target)).resolve()
    return CargoLayout(target, build)


@contextmanager
def lock_cargo_cache(layout):
    # Acquire shared directories in a consistent order. Keep lock files outside
    # Cargo's output trees so cleaning those trees cannot unlink a held lock.
    with ExitStack() as stack:
        descriptors = []
        for directory in sorted({layout.target, layout.build}):
            directory.parent.mkdir(parents=True, exist_ok=True)
            path = directory.with_name(f".{directory.name}.little-clip-cargo.lock")
            lock = stack.enter_context(path.open("a+b"))
            fcntl.flock(lock, fcntl.LOCK_EX)
            descriptors.append(lock.fileno())
        # Cargo keeps the guard if the Python launcher exits during compilation.
        yield replace(layout, lock_fds=tuple(descriptors))


if __name__ == "__main__":
    arguments = sys.argv[1:]
    with lock_cargo_cache(cargo_layout(arguments)) as layout:
        sys.exit(subprocess.run(["cargo", *arguments], pass_fds=layout.lock_fds).returncode)
