#!/usr/bin/env python3
"""Measure an EQ change while the pointer is down, across an actual loop."""
import math
import struct
import subprocess
import time

from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance, wait_for,
)
from file_manager_media_audio import audio_tail, start_private_audio
import ui_acceptance_capture as private

PROJECT = b"""<?xml version="1.0" encoding="UTF-8"?>
<project xmlns="http://audacity.sourceforge.net/xml/" rate="44100">
  <wavetrack name="Test signal" rate="44100">
    <waveclip><sequence numsamples="88200">
      <waveblock start="0"><simpleblockfile filename="e000055a.au"/></waveblock>
    </sequence></waveclip>
    <effects>
      <effect active="0" id="Effect_Audacity_Audacity_Compressor_Built-in Effect: Compressor"/>
      <effect active="1" id="Effect_Audacity_Audacity_Bass and Treble_Built-in Effect: Bass and Treble">
        <parameters>
          <parameter name="Bass" value="13"/>
          <parameter name="Treble" value="-14"/>
          <parameter name="Gain" value="-11"/>
        </parameters>
      </effect>
    </effects>
  </wavetrack>
</project>"""


def block():
    # A quiet, integer-period test tone with no seam at the loop boundary.
    pcm = [round(6000 * math.sin(math.tau * 160 * i / 44100)) for i in range(88200)]
    return struct.pack(">4s5I88200h", b".snd", 24, 2 * len(pcm), 3, 44100, 1, *pcm)


def level(session):
    samples, size = audio_tail(session)
    return size, math.sqrt(sum(x * x for x in samples[-2000:]) / 2000)


def measure(session, name, seconds):
    before, _ = level(session)
    wait_for(lambda: level(session)[0] >= before + seconds * 16000,
             f"private PipeWire signal during {name}", 7)
    private.screenshot(session.niri, session.env, session.output / (name + ".png"))
    return level(session)[1]


def exercise(session, source):
    time.sleep(1.5)
    session.click(308, 146)  # Loop
    session.click(1024, 381, 0.4)  # Imported EQ
    session.key("space")
    wait_for(lambda: level(session)[1] > 500, "audible baseline", 7)
    original = measure(session, "before", 0.6)
    drag = subprocess.Popen(
        [str(session.pointer), "drag-held", *map(str, session.logical_size),
         "312", "566", "266", "648"],
        env=session.env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
    )
    try:
        assert drag.stdout.readline().strip() == "holding private drag"
        held = measure(session, "held", 2.5)
        assert drag.poll() is None and 0 < held < original * 0.45, (original, held)
    finally:
        drag.communicate("release\n", timeout=10)
        assert drag.returncode == 0
    released = measure(session, "released", 1.4)
    session.key("z", "ctrl")
    restored = measure(session, "restored", 1.4)
    session.key("space")
    session.key("Escape")
    assert abs(held - released) < 0.05 * original, (held, released)
    assert abs(restored - original) < 0.05 * original, (original, restored)
    assert source.read_bytes() == PROJECT
    assert (source.parent / "Tone_data/e00/d00/e000055a.au").read_bytes() == block()
    print("RMS before, held, released, undone", original, held, released, restored)


if __name__ == "__main__":
    scope = "Live EQ gesture through a loop, release and undo"
    args = application_arguments(scope, "target/debug/clip-file-manager")
    output, root = media_fixture_directory(args)
    source = root / "Tone.aup"
    source.write_bytes(PROJECT)
    path = root / "Tone_data/e00/d00/e000055a.au"
    path.parent.mkdir(parents=True)
    path.write_bytes(block())

    def setup(env, children):
        env.update(LITTLE_CLIP_DRIVE_STATE_DIR=str(output / "data/drives"))
        start_private_audio(output, env, children)

    raise SystemExit(run_application_acceptance(args, output, source, exercise, scope, setup))
