"""Bounded HEIF timed tracks. Executed only inside the inspection namespace."""

import json
import os
import struct
import subprocess
import sys

SOURCE = "/input"
MAX_FRAMES = 8192
MOV = ["-v", "error", "-threads", "1", "-f", "mov", "-protocol_whitelist", "file",
       "-enable_drefs", "0", "-ignore_editlist", "1"]


def boxes(file, start, end):
    """Skip media payloads by offset. All children must fit their parent."""
    for _ in range(4096):
        if start == end:
            return
        file.seek(start)
        size, tag = struct.unpack(">I4s", file.read(8))
        if size == 1:
            size, = struct.unpack(">Q", file.read(8))
        stop = start + size if size else end
        if not file.tell() <= stop <= end:
            raise ValueError("Invalid HEIF box length")
        yield tag, file.tell(), stop
        start = stop
    raise ValueError("Too many HEIF boxes")


def track_header(file, start, stop):
    parts = {k: (a, b) for k, a, b in boxes(file, start, stop)}
    file.seek(parts[b"tkhd"][0])
    version = file.read(1)
    file.seek(parts[b"tkhd"][0] + (20 if version == b"\x01" else 12))
    ident = int.from_bytes(file.read(4), "big")
    media = {k: (a, b) for k, a, b in boxes(file, *parts[b"mdia"])}
    file.seek(media[b"hdlr"][0] + 8)
    handler = file.read(4)
    return ident, handler, parts


def alpha_targets(file, start, stop, references):
    # Other auxiliary tracks (e.g. depth maps) must not change transparency.
    file.seek(start)
    data = file.read(stop - start)
    if b"auxid:1\0" not in data and b"auxiliary:alpha\0" not in data:
        return
    for key, a, b in boxes(file, *references):
        if key == b"auxl" and b - a == 4:
            file.seek(a)
            yield int.from_bytes(file.read(4), "big")


def tracks():
    # FFmpeg may expose a still item and a timed stream with the same ID.
    # Identify picture handlers and auxiliary references in the movie itself.
    with open(SOURCE, "rb") as file:
        length = os.fstat(file.fileno()).st_size
        if length > 512 << 20:
            raise ValueError("HEIF file exceeds 512 MiB")
        movie = next(((a, b) for tag, a, b in boxes(file, 0, length) if tag == b"moov"), None)
        if not movie or movie[1] - movie[0] > 16 << 20:
            raise ValueError("Missing or oversized HEIF sequence index")
        pictures, alpha = [], {}
        for tag, start, stop in boxes(file, *movie):
            if tag != b"trak":
                continue
            ident, handler, parts = track_header(file, start, stop)
            if handler == b"pict":
                pictures.append(ident)
            elif handler == b"auxv" and b"tref" in parts:
                for target in alpha_targets(file, start, stop, parts[b"tref"]):
                    alpha[target] = ident
        if not 1 <= len(pictures) <= 64:
            raise ValueError("Expected 1–64 timed HEIF picture tracks")
        return pictures, alpha


def probe():
    entries = ("stream=index,id,codec_name,width,height,pix_fmt,nb_frames,duration_ts,time_base:"
               "stream_side_data=rotation:packet=stream_index,pts,duration")
    data = json.loads(subprocess.check_output([
        "/usr/bin/ffprobe", *MOV, "-read_intervals", "%+#16385",
        "-show_entries", entries, "-of", "json", "-i", SOURCE,
    ]))
    streams = {int(s["id"], 0): s for s in data["streams"] if s.get("duration_ts", 0) > 0}
    return streams, data["packets"]


def timeline(stream, packets):
    frames = sorted((p["pts"], p.get("duration", 0)) for p in packets
                    if p["stream_index"] == stream["index"])
    if not 1 <= len(frames) <= MAX_FRAMES or len(frames) != int(stream["nb_frames"]):
        raise ValueError("Incomplete HEIF timeline or more than 8192 frames")
    num, den = map(int, stream["time_base"].split("/"))
    times = [(pts - frames[0][0]) * num / den for pts, _ in frames]
    times.append(times[-1] + frames[-1][1] * num / den if frames[-1][1] else
                 stream["duration_ts"] * num / den)
    if any(a >= b for a, b in zip(times, times[1:])):
        raise ValueError("Invalid HEIF frame timing")
    return times


def render(first, section, large):
    pictures, alpha = tracks()
    streams, packets = probe()
    ident = pictures[section]
    stream = streams[ident]
    times = timeline(stream, packets)
    total = len(times) - 1
    if first >= total:
        raise ValueError("Frame outside this HEIF sequence")
    w, h = stream["width"], stream["height"]
    if not w or not h or w * h > 32_000_000:
        raise ValueError("HEIF frame exceeds the pixel budget")
    if any(abs(s.get("rotation", 0)) % 180 == 90 for s in stream.get("side_data_list", [])):
        w, h = h, w
    scale = min(1, (960 if large else 192) / max(w, h))
    width, height = max(1, round(w * scale)), max(1, round(h * scale))
    stride = width * height * 4
    count = min(total - first, 96 if large else 24, (30 << 20) // stride)
    resize = f"scale={width}:{height}:flags=bicubic"
    filters = f"[0:{stream['index']}]{resize},format=rgba"
    if ident in alpha:
        mask = streams[alpha[ident]]
        if timeline(mask, packets) != times:
            raise ValueError("HEIF alpha timing does not match the picture track")
        filters += f"[rgb];[0:{mask['index']}]{resize},format=gray[a];[rgb][a]alphamerge"
    # Seek to the presentation timestamp, without synthesizing constant-rate
    # frames. Ignore looping edit lists and leave playback to the host.
    pixels = subprocess.check_output([
        "/usr/bin/ffmpeg", "-nostdin", "-xerror", *MOV, "-ss", f"{times[first]:.6f}",
        "-i", SOURCE, "-filter_complex_threads", "1", "-filter_complex", filters + "[out]",
        "-map", "[out]", "-frames:v", str(count), "-fps_mode", "passthrough",
        "-pix_fmt", "rgba", "-threads", "1", "-f", "rawvideo", "-",
    ])
    if len(pixels) != stride * count:
        raise ValueError("Incomplete HEIF frame window")
    labels = [f"Track {tid} · {streams[tid]['codec_name'].upper()}" for tid in pictures]
    header = dict(width=width, height=height, count=count, first=first, total=total,
                  pages=total, fps=total / times[-1], sections=labels, timestamps=times,
                  sequence=dict(width=w, height=h, codec=stream["codec_name"].upper(),
                                pixel_format=stream["pix_fmt"], alpha=ident in alpha))
    print(json.dumps(header), flush=True)
    sys.stdout.buffer.write(pixels)


try:
    render(int(sys.argv[2]), int(sys.argv[3]), sys.argv[4] == "large")
except Exception as error:
    sys.exit(f"HEIF sequence: {error}"[:500])
