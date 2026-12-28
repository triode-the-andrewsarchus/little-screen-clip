#!/usr/bin/env python3
"""Trace bounded system helpers and assert absence of forbidden content reads.

Requires Linux strace and the existing /dev/null, /proc/uptime and loopback sysfs
interface. Does not open devices for content, change attributes or require root.
"""
import argparse
import json
from pathlib import Path
from ui_acceptance_capture import REPO_ROOT
import re
import subprocess
import tempfile


TABLES = ("/proc/stat", "/proc/diskstats", "/proc/partitions", "/proc/cpuinfo", "/proc/modules")


def report_reads(lines, path, expected):
    """Check report descriptors as well as reads, including opens via /proc/self/fd."""
    opened = set()
    observed = {}
    for line in lines:
        if "openat(" in line and "O_PATH" not in line:
            target = re.search(r" = \d+<(/proc/[^>]+)>", line)
            if target and not re.fullmatch(r"/proc/\d+/maps", target[1]):
                opened.add(target[1])
        match = re.search(r"read\(\d+<(/proc/[^>]+)>.* = (\d+)$", line)
        # The runtime may inspect the helper's own memory mappings on startup.
        if match and not re.fullmatch(r"/proc/\d+/maps", match[1]):
            observed[match[1]] = observed.get(match[1], 0) + int(match[2])
    assert opened == set(expected), f"Unexpected report opens for {path}: {opened}"
    assert set(observed) == set(expected), f"Unexpected report reads for {path}: {observed}"
    for report, count in observed.items():
        if report in TABLES:
            assert 0 < count <= 64 * 1024, observed
        else:
            assert 0 < count < 16 * 1024, observed
    return observed


def check_trace(trace, path, expected):
    lines = trace.read_text().splitlines()
    canonical = str(Path(path).resolve())
    reads = [line for line in lines if re.search(r"read\(\d+<" + re.escape(canonical) + r"(?:<[^>]+>)?>", line)]
    opens = [line for line in lines if "openat(" in line and canonical in line and "O_PATH" not in line]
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
        pressure = [f"/proc/pressure/{name}" for name in ("cpu", "memory", "io")
                    if Path(f"/proc/pressure/{name}").is_file()]
        reports = ["/proc/meminfo", "/proc/loadavg", *pressure]
        targets = {"/dev/null": [], "/proc/uptime": ["/proc/uptime"], "/proc/sys/kernel/hostname": [],
                   "/sys/class/net/lo/operstate": []}
        if Path("/dev/vfio/vfio").is_char_device():
            targets["/dev/vfio/vfio"] = []
        unknown = "/sys/kernel/uevent_seqnum"
        if Path(unknown).is_file():
            targets[unknown] = []
        for name in ("interrupts", "softirqs", "version", "cmdline", "vmstat", "swaps",
                     "buddyinfo", "zoneinfo", "mdstat",
                     "sys/kernel/ostype", "sys/kernel/osrelease", "sys/kernel/version"):
            if Path(f"/proc/{name}").is_file():
                targets[f"/proc/{name}"] = []
        for path in (*reports, *TABLES, "/proc/devices", "/proc/filesystems"):
            if Path(path).is_file():
                targets[path] = [path]
        targets["/proc"] = reports
        if pressure:
            targets["/proc/pressure"] = pressure
        for index, (path, expected) in enumerate(targets.items()):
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
