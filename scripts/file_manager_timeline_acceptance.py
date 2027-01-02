#!/usr/bin/env python3
"""Record an MPE gesture from private loopback OSC into a disposable timeline."""
import json
import os
from pathlib import Path
import socket
import time

from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance,
    wait_for, write_text,
)
from file_manager_media_audio import audio_tail, start_private_audio
import ui_acceptance_capture as private

EXAMPLE = b"""<?xml version="1.0" encoding="UTF-8"?>
<project xmlns="http://audacity.sourceforge.net/xml/" rate="44100">
  <wavetrack name="First" rate="44100"/>
  <wavetrack name="Second" rate="48000"/>
</project>
"""


def owns_input(process, port):
    """Do not send anything to a socket belonging to another client."""
    proc = Path(f"/proc/{process.pid}")
    owned = set()
    for fd in (proc / "fd").iterdir():
        try:
            owned.add(os.readlink(fd))
        except FileNotFoundError:
            continue
    address = f"0100007F:{port:04X}"
    for line in (proc / "net/udp").read_text().splitlines()[1:]:
        columns = line.split()
        if columns[1] == address and f"socket:[{columns[9]}]" in owned:
            return True
    return False


def connect(session):
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as reserved:
        reserved.bind(("127.0.0.1", 0))
        port = reserved.getsockname()[1]
        session.click(264, 144)   # I/O
        session.click(774, 150)   # Arm
        session.click(850, 189)   # MPE lower
        session.click(996, 345)
        session.key("a", "ctrl")
        write_text(session, str(port))
        session.key("Return")
    session.click(1054, 345)
    wait_for(lambda: owns_input(session.process, port), "private OSC input", 4)
    return port


def check_take(output):
    with output.open("rb") as stream:
        header = stream.read(16)
        assert header[:8] == b"LSCDAW\0\x01"
        size = int.from_bytes(header[8:12], "little")
        assert 0 < size < 1 << 20
        data = json.loads(stream.read(size))
    tracks = data["project"]["tracks"]
    assert [t["name"] for t in tracks[:2]] == ["First", "Second"]
    [note] = tracks[2]["sequence"]["notes"]
    assert note["key"] == 60 and note["release"] == 61, note
    assert 0 < note["length"] < 6, note
    points = note["pitch"]["points"]
    assert points[0]["value"] == 0 and abs(points[-1]["value"] - 113.08594) < 0.01
    assert 0 < points[-1]["time"] < 1


def exercise(session, source):
    def snap(name):
        time.sleep(0.20)
        private.screenshot(session.niri, session.env, session.output / (name + ".png"))

    # Fixed 1280x800 private display. The source is never opened for writing.
    time.sleep(1.5)
    session.click(125, 195)
    session.click(137, 270)  # Add an instrument directly on the timeline
    snap("instrument")
    port = connect(session)
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sender:
        def midi(status, key, value):
            assert owns_input(session.process, port)
            packet = b"/midi\0\0\0,m\0\0" + bytes([0, status, key, value])
            sender.sendto(packet, ("127.0.0.1", port))

        midi(0x91, 60, 100)
        wait_for(lambda: any(abs(v) > 100 for v in audio_tail(session)[0]),
                 "armed instrument sounds with transport stopped", 5)
        midi(0x81, 60, 20)
        snap("monitor")
        session.click(789, 258, 0.35)
        midi(0x91, 60, 107)
        time.sleep(0.15)
        midi(0xE1, 65, 65)
        snap("bend-during-take")
        midi(0x81, 60, 61)
        time.sleep(0.1)
        session.click(789, 258, 0.5)  # Stop remains at the same location
    session.click(1144, 112)
    snap("recorded")
    session.key("s", "ctrl")
    time.sleep(0.5)
    session.click(433, 495)
    wait_for(lambda: list(source.parent.glob("*.lscdaw")), "saved editable take", 5)
    [saved] = source.parent.glob("*.lscdaw")
    check_take(saved)
    assert source.read_bytes() == EXAMPLE


def main():
    scope = "Audacity input, stopped monitoring, MPE recording and native save"
    args = application_arguments(scope, "target/debug/clip-file-manager")
    output, root = media_fixture_directory(args)
    source = root / "Take.aup"
    source.write_bytes(EXAMPLE)

    def setup(env, children):
        env.update(LITTLE_CLIP_DRIVE_STATE_DIR=str(output / "data/drives"))
        start_private_audio(output, env, children)

    return run_application_acceptance(args, output, source, exercise, scope, setup)


if __name__ == "__main__":
    raise SystemExit(main())
