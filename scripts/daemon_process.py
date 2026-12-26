"""Inspect or stop the daemon recorded by this checkout's launcher."""

import os
from pathlib import Path
import select
import signal
import sys


def daemon_pid(path: Path) -> int:
    record = path.read_bytes().strip()
    if not record.isdigit() or len(record) > 10:
        return 0
    pid = int(record)
    return pid if 1 < pid <= 2**31 - 1 else 0


def drain(pid: int, handle: int, exited: select.poll) -> int:
    timeout = os.environ.get("LITTLE_CLIP_STOP_TIMEOUT_SECONDS", "60")
    if not timeout.isascii() or not timeout.isdecimal() or len(timeout) > 7 or int(timeout) > 2147483:
        print("LITTLE_CLIP_STOP_TIMEOUT_SECONDS must be between 0 and 2147483", file=sys.stderr)
        return 2
    print(f"Stopping little-clipd (PID: {pid})...", flush=True)
    signal.pidfd_send_signal(handle, signal.SIGTERM)
    # A live owner may still be flushing RAM or publishing a completed write.
    # The systemd unit waits without a deadline. Interactive stops can retry.
    if not exited.poll(int(timeout) * 1000 or None):
        print(f"little-clipd (PID: {pid}) is still draining operations. Retry stop later.", file=sys.stderr)
        return 1
    return 0


def manage(action: str, pid_file: Path, target: Path) -> int:
    try:
        pid = daemon_pid(pid_file)
        if pid == 0:
            return 3
        handle = os.pidfd_open(pid)
    except (FileNotFoundError, ProcessLookupError):
        return 3
    try:
        proc = Path("/proc") / str(pid)
        binaries = {
            (target / profile / "little-clipd").resolve()
            for profile in ("debug", "release")
        }
        executable = Path(os.readlink(proc / "exe").removesuffix(" (deleted)"))
        if (
            proc.stat().st_uid != os.geteuid()
            or executable not in binaries
            or not (proc / "cwd").samefile(pid_file.parent)
        ):
            return 3
        # Keep the same process pinned through termination and exit polling.
        exited = select.poll()
        exited.register(handle, select.POLLIN)
        if exited.poll(0):
            return 3
        if action == "get":
            print(pid)
            return 0
        return drain(pid, handle, exited)
    except (FileNotFoundError, ProcessLookupError):
        return 3
    finally:
        os.close(handle)


if __name__ == "__main__":
    action, pid_file, target = sys.argv[1:]
    try:
        sys.exit(manage(action, Path(pid_file), Path(target)))
    except (AttributeError, OSError) as error:
        sys.exit(f"Cannot {action} this checkout's little-clipd: {error}")
