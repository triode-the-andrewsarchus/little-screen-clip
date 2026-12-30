"""Small, deterministic profiling fixtures. No process memory or user paths."""
import gzip
import json
from struct import pack, pack_into


def _varint(n):
    data = bytearray()
    while n >= 128:
        data.append(128 | (n & 127))
        n >>= 7
    data.append(n)
    return bytes(data)


def _field(key, value):
    if isinstance(value, int):
        return _varint(key << 3) + _varint(value)
    return _varint((key << 3) | 2) + _varint(len(value)) + value


def _profile(revised):
    names = [b"main", b"render", b"decode", b"resize", b"upload", b"load",
             b"parse", b"read", b"cache", b"flush", b"index"]
    strings = [b"", b"cpu", b"nanoseconds", b"alloc_space", b"bytes"] + names
    data = bytearray()
    for i in (1, 3):
        data += _field(1, _field(1, i) + _field(2, i + 1))
    for i in range(1, len(names) + 1):
        data += _field(4, _field(1, i) + _field(4, _field(1, i)))
        data += _field(5, _field(1, i) + _field(2, i + 4))
    for s in strings:
        data += _field(6, s)
    data += _field(14, 1)
    stacks = [([3, 2, 1], (36, 14), (740, 260)), ([4, 2, 1], (21, 26), (288, 384)),
              ([5, 2, 1], (8, 9), (48, 48)), ([7, 6, 1], (11, 7), (62, 50)),
              ([8, 6, 1], (13, 10), (96, 92)), ([10, 9, 1], (6, 6), (17, 19)),
              ([9, 1], (5, 8), (63, 64))]
    if revised:
        stacks.append(([11, 9, 1], (0, 4), (0, 24)))
    for stack, cpu, alloc in stacks:
        weights = _varint(cpu[revised] * 1000000) + _varint(alloc[revised] * 1024)
        data += _field(2, _field(1, bytes(stack)) + _field(2, weights))
    return gzip.compress(bytes(data), mtime=0)


def _perf():
    header = bytearray(232)
    records = bytearray()
    for addr, name in [(0x1000, b"worker"), (0x2000, b"decode"), (0x3000, b"copy")]:
        records += pack("<IHHQIHH16s", 17, 1, 40, addr, 256, 1, 0, name)
    for leaf in [0x2000] * 7 + [0x3000] * 4:
        records += pack("<IHHQIIQQQ", 9, 1, 48, leaf, 42, 43, 2, leaf, 0x1000)
    pack_into("<8s6Q", header, 0, b"PERFILE2", 104, 128, 104, 128, 232, len(records))
    pack_into("<IIQQQ", header, 104, 0, 112, 0, 1000, 35)
    return header + records


def _traces(sample):
    chrome = []
    proto = bytearray()
    for track, title in [(1, b"Main"), (2, b"I/O"), (3, b"GPU")]:
        proto += _field(1, _field(60, _field(1, track) + _field(2, title)))
    events = [(1, "Frame", 0, 93), (1, "Decode", 5, 31), (2, "Read", 1, 15),
              (1, "Draw", 42, 42), (2, "Read", 30, 23), (3, "Upload", 38, 28),
              (1, "Frame", 97, 69), (1, "Decode", 99, 22), (1, "Draw", 123, 39),
              (2, "Read", 90, 13), (3, "Upload", 124, 26), (3, "Present", 151, 12)]
    packets = []
    for track, name, start, duration in events:
        chrome.append(dict(pid=42, tid=track, ph="X", name=name, ts=start, dur=duration))
        for kind, ts in [(1, start), (2, start + duration)]:
            event = _field(9, kind) + _field(11, track)
            if kind == 1:
                event += _field(23, name.encode())
            packets.append((ts, _field(1, _field(8, ts * 1000) + _field(11, event))))
    for _, packet in sorted(packets):
        proto += packet
    sample("perfetto", "frame.pftrace").write_bytes(proto)
    sample("chrome-trace", "trace.json").write_text(json.dumps({"traceEvents": chrome}))


def _etl():
    buf = bytearray(65536)
    events = [(0, 0, 0), (5, 36, 2), (15, 46, 4), (15, 46, 5),
              (15, 66, 7), (5, 36, 9), (15, 46, 12), (15, 67, 18)]
    pack_into("<II", buf, 0, len(buf), 72 + 32 * len(events))
    for i, (group, code, tick) in enumerate(events):
        pack_into("<HHHBBIIQQ", buf, 72 + i * 32, 2, 0xc002, 32, code, group,
                  10 + (i // 4), 42, tick, 0)
    return buf


def _core():
    notes = bytearray()
    for tid in (42, 43):
        status = bytearray(336)
        pack_into("<H", status, 12, 11 if tid == 42 else 0)
        pack_into("<I", status, 32, tid)
        notes += pack("<III8s", 5, len(status), 1, b"CORE") + status
    notes += pack("<III8sIIi4xQ104x", 5, 128, 0x53494749, b"CORE", 11, 0, 1, 0x10)
    header = bytearray(64 + 56 * 4)
    pack_into("<16sHHIQQQIHHH", header, 0, b"\x7fELF\x02\x01\x01", 4, 62, 1,
              0, 64, 0, 0, 64, 56, 4)
    pack_into("<II6Q", header, 64, 4, 0, len(header), 0, 0, len(notes), 0, 4)
    for i, (address, length, flags) in enumerate([(0x10000, 0x8000, 5), (0x20000, 0x3000, 4),
                                                 (0x26000, 0x9000, 6)]):
        pack_into("<II6Q", header, 120 + i * 56, 1, flags, 0, address, 0, 0, length, 4096)
    return header + notes


def _dump():
    dump = bytearray(80)
    pack_into("<4sIII", dump, 0, b"MDMP", 0xa793, 4, 32)
    modules = bytearray(pack("<I", 2))
    for address, name in [(0x11000, "viewer.exe"), (0x24000, "image.dll")]:
        text = name.encode("utf-16le")
        modules += pack("<QIIII84x", address, 0x9000, 0, 0, len(dump))
        dump += pack("<I", len(text)) + text
    streams = [(7, pack("<HHHBBIII36x", 9, 6, 0, 8, 1, 10, 0, 22621)),
               (6, pack("<I4xI12xQ136x", 42, 0xc0000005, 0x24200)),
               (3, pack("<II44xI44x", 2, 42, 43)), (4, modules)]
    for i, (kind, payload) in enumerate(streams):
        pack_into("<III", dump, 32 + i * 12, kind, len(payload), len(dump))
        dump += payload
    return dump


def profile_examples(sample):
    original = sample("pprof", "worker.pprof")
    original.write_bytes(_profile(False))
    original.with_name("revised.pprof").write_bytes(_profile(True))
    sample("perf-data", "perf.data").write_bytes(_perf())
    _traces(sample)
    sample("etl", "worker.etl").write_bytes(_etl())
    sample("elf-core", "core.worker").write_bytes(_core())
    sample("minidump", "worker.mdmp").write_bytes(_dump())
