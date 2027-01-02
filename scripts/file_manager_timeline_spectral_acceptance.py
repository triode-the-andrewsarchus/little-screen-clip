#!/usr/bin/env python3
"""Trace a chirp and its overtone. Measure the private playback and the saved edit."""
import json
import math
import struct
import time

from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance, wait_for, write_text,
)
from file_manager_media_audio import audio_tail, start_private_audio
import ui_acceptance_capture as private

PROJECT = b"""<?xml version="1.0" encoding="UTF-8"?>
<project xmlns="http://audacity.sourceforge.net/xml/" rate="48000">
  <wavetrack name="Electrical sweep" rate="48000">
    <waveclip><sequence numsamples="192000">
      <waveblock start="0"><simpleblockfile filename="e000055a.au"/></waveblock>
    </sequence></waveclip>
  </wavetrack>
</project>"""


def frame(i):
    t = i / 48000
    phase = math.tau * (800 * t + 150 * t * t)
    return int(4000 * math.sin(phase) + 2600 * math.sin(2 * phase)
               + 2700 * math.sin(math.tau * 440 * t))


def levels(samples):
    # Orthogonal projections on a whole number of 440 Hz periods. The
    # remaining energy comes from the sweep and its second harmonic.
    angles = [math.tau * 440 * i / 8000 for i in range(len(samples))]
    a, b = (2 * sum(x * f(t) for x, t in zip(samples, angles)) / len(samples)
            for f in (math.sin, math.cos))
    rest = sum((x - a * math.sin(t) - b * math.cos(t)) ** 2 for x, t in zip(samples, angles))
    return math.hypot(a, b), math.sqrt(rest / len(samples))


def listen(session, name, action):
    start = audio_tail(session)[1]
    action()

    def audible():
        samples, size = audio_tail(session)
        return size > start + 1000 and any(abs(x) > 200 for x in samples[-500:])

    wait_for(audible, f"audition {name}", 7)
    mark = audio_tail(session)[1]
    wait_for(lambda: audio_tail(session)[1] >= mark + 23200, f"signal during {name}", 7)
    private.screenshot(session.niri, session.env, session.output / (name + ".png"))
    with (session.output / "audio-output.pcm").open("rb") as audio:
        audio.seek(mark + 4800)
        block = struct.unpack("<8000h", audio.read(16000))
    session.click(159, 612, 0.5)  # Stop auditioning
    return levels(block)


def exercise(s, source):
    time.sleep(1.5)
    s.key("d")  # Spectrum
    time.sleep(0.9)
    s.key("b")
    s.click(811, 418)  # Snap
    private.run_checked([str(s.pointer), "drag", *map(str, s.logical_size),
                         "303", "605", "820", "572"], env=s.env)
    time.sleep(0.3)
    s.click(194, 712)  # Number of partials
    write_text(s, "2")
    s.key("Return")
    s.move_pointer_to_title()
    band = listen(s, "band", lambda: s.key("Return"))
    s.key("Delete")
    after = listen(s, "after", lambda: s.click(130, 670))
    before = listen(s, "before", lambda: s.click(247, 641))
    print("440 Hz amplitude, residual RMS before, audition and after", before, band, after)
    assert min(before) > 1200
    assert band[0] < 0.03 * before[0] and abs(band[1] / before[1] - 1) < 0.05
    assert after[1] < 0.05 * before[1] and abs(after[0] / before[0] - 1) < 0.02

    s.key("Escape")
    s.key("s", "ctrl")
    time.sleep(0.45)
    s.click(433, 495)
    copy = source.parent / "Trace - edit.lscdaw"
    wait_for(copy.exists, "save native timeline", 10)
    with copy.open("rb") as f:
        magic, size, _ = struct.unpack("<8sII", f.read(16))
        assert magic == b"LSCDAW\0\x01"
        track = json.loads(f.read(size))["project"]["tracks"][0]
    edit, = track["spectral"]["edits"]
    assert edit["action"] == "Delete" and edit["brush"]["partials"] == 2
    assert len(edit["brush"]["contour"]["path"]["points"]) > 3
    assert source.read_bytes() == PROJECT and path.read_bytes() == block


if __name__ == "__main__":
    scope = "Spectral brush, harmonics, difference playback and native save"
    args = application_arguments(scope, "target/debug/clip-file-manager")
    output, root = media_fixture_directory(args)
    source = root / "Trace.aup"
    source.write_bytes(PROJECT)
    path = root / "Trace_data/e00/d00/e000055a.au"
    path.parent.mkdir(parents=True)
    block = struct.pack(">4s5I192000h", b".snd", 24, 384000, 3, 48000, 1, *map(frame, range(192000)))
    path.write_bytes(block)

    def setup(env, children):
        env.update(LITTLE_CLIP_DRIVE_STATE_DIR=str(output / "data/drives"))
        start_private_audio(output, env, children)

    raise SystemExit(run_application_acceptance(args, output, source, exercise, scope, setup))
