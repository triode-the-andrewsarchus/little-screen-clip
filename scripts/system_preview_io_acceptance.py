#!/usr/bin/env python3
"""Trace bounded system helpers and assert absence of forbidden content reads.

Requires Linux strace and the existing /dev/null, /proc/uptime and loopback sysfs
interface. Does not open devices for content, change attributes or require root.
"""
import argparse
from collections import Counter
import json
from pathlib import Path
from ui_acceptance_capture import REPO_ROOT
import re
import subprocess
import tempfile


TABLES = ("/proc/stat", "/proc/diskstats", "/proc/partitions", "/proc/cpuinfo", "/proc/modules")
DIRECTORIES = ("/sys/kernel/config", "/sys/fs/bpf", "/sys/fs/pstore")
PROTECTED = (
    "interrupts", "softirqs", "version", "cmdline", "vmstat", "swaps",
    "buddyinfo", "zoneinfo", "mdstat", "sys/kernel/ostype", "sys/kernel/osrelease",
    "sys/kernel/version",
)


def targets():
    """Map each available entry to the only procfs reports it may read."""
    pressure = [f"/proc/pressure/{name}" for name in ("cpu", "memory", "io")
                if Path(f"/proc/pressure/{name}").is_file()]
    reports = ["/proc/meminfo", "/proc/loadavg", *pressure]
    yield "/dev/null", []
    yield "/proc/uptime", ["/proc/uptime"]
    yield "/proc/sys/kernel/hostname", []
    yield "/sys/class/net/lo/operstate", []
    if Path("/dev/vfio/vfio").is_char_device():
        yield "/dev/vfio/vfio", []
    for path in DIRECTORIES:
        if Path(path).is_mount():
            yield path, []
    for path in ("/sys/kernel/uevent_seqnum", *(f"/proc/{name}" for name in PROTECTED)):
        if Path(path).is_file():
            yield path, []
    for path in (*reports, *TABLES, "/proc/devices", "/proc/filesystems"):
        if Path(path).is_file():
            yield path, [path]
    yield "/proc", reports
    if pressure:
        yield "/proc/pressure", pressure


def proc_descriptors(lines):
    """Yield successful procfs payload opens and byte counts by resolved path."""
    for line in lines:
        # With strace -f -o the first column identifies the caller. The runtime
        # inspects its own mappings at startup. Other processes' maps must fail.
        pid, _, _ = line.lstrip().partition(" ")
        own_maps = f"/proc/{pid}/maps"
        if "openat(" in line and "O_PATH" not in line:
            target = re.search(r" = \d+<(/proc/[^>]+)>", line)
            if target and target[1] != own_maps:
                yield target[1], None
        match = re.search(r"read\(\d+<(/proc/[^>]+)>.* = (\d+)$", line)
        if match and match[1] != own_maps:
            yield match[1], int(match[2])


def report_reads(lines, path, expected):
    """Check report descriptors as well as reads, including opens via /proc/self/fd."""
    opened = set()
    observed = Counter()
    for report, size in proc_descriptors(lines):
        if size is None:
            opened.add(report)
        else:
            observed[report] += size
    assert opened == set(expected), f"Unexpected report opens for {path}: {opened}"
    assert set(observed) == set(expected), f"Unexpected report reads for {path}: {observed}"
    for report, count in observed.items():
        limit = 64 * 1024 if report in TABLES else 16 * 1024 - 1
        assert 0 < count <= limit, observed
    return observed


def content_access(lines, path):
    """Find opens and reads of the selected object, including directory descendants."""
    canonical = str(Path(path).resolve())
    opens = [line for line in lines if "openat(" in line and canonical in line and "O_PATH" not in line]
    target = re.escape(canonical)
    if path in DIRECTORIES:
        # Only the selected directory may be listed, even if listing is denied.
        opens = [line for line in opens if "O_DIRECTORY" not in line or f'"{canonical}"' not in line]
        target += r"(?:/[^>]+)?"
    # strace appends a nested descriptor such as <char 1:3> to device paths.
    read = re.compile(r"read\(\d+<" + target + r"(?:<[^>]+>)?>")
    return opens, [line for line in lines if read.search(line)]


def check_trace(trace, path, expected):
    lines = trace.read_text().splitlines()
    opens, reads = content_access(lines, path)
    observed = report_reads(lines, path, expected)
    if path in expected or path == "/sys/class/net/lo/operstate":
        assert reads, f"Allowed collector did not observe {path}"
    elif path not in ("/proc", "/proc/pressure"):
        assert not opens and not reads, f"Forbidden content access to {path}: {opens + reads}"
    return {"path": path, "content_reads": len(reads), "content_opens": len(opens),
            "report_bytes": observed, "trace": str(trace)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=REPO_ROOT / "target/release/clip-file-manager")
    parser.add_argument("--output-dir", type=Path, required=True)
    args = parser.parse_args()
    output = args.output_dir.resolve()
    output.mkdir(parents=True, exist_ok=True)
    records = []
    with tempfile.TemporaryDirectory(prefix="system-io-") as root:
        for index, (path, expected) in enumerate(targets()):
            trace = output / f"{index}.trace"
            document = Path(root) / f"{index}.json"
            subprocess.run([
                "strace", "-f", "-yy", "-e", "trace=openat,read", "-o", str(trace),
                str(args.binary.resolve()), "--internal-system-inspector", path, str(document),
            ], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=3)
            records.append(check_trace(trace, path, expected))
    report = {"status": "passed", "observations": records}
    (output / "report.json").write_text(json.dumps(report, indent=2))
    print(json.dumps(report))


if __name__ == "__main__":
    main()
