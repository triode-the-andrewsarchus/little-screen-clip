"""Compare dry percussion WAVs with local, unmodified product demos.

Usage: python scripts/compare_percussion.py REF_DIR RENDER_DIR [RENDER_DIR ...]
See drum_percussion.csv for the exact inputs. M4A files are the original MP4
audio streams remuxed with ffmpeg -i INPUT -vn -c:a copy OUTPUT.m4a.
"""
import argparse
import csv
import subprocess
from pathlib import Path

import numpy as np
from scipy import signal

RATE = 24000


def audio(path, at):
    # Keep the original timeline, including any encoder padding. Decode only
    # the excerpt; a single multi-note instrument recording can last minutes.
    data = subprocess.check_output([
        "ffmpeg", "-loglevel", "error", "-ss", str(max(0, at)),
        "-i", str(path), "-t", "1.5", "-ac", "1", "-ar", str(RATE),
        "-f", "f32le", "-",
    ])
    return np.frombuffer(data, "<f4").astype(float)


def db(power):
    return 10 * np.log10(1e-20 + power)


def spectrum(x, duration):
    samples = x[:int(duration * RATE)]
    return abs(np.fft.rfft(samples * np.hanning(len(samples)), 32768)) ** 2


def readings(x, key):
    long = key.startswith(("Vibra", "Gong", "Xyl", "Steel"))
    search = 0.35 if key.startswith(("Vibra", "Gong")) else 0.06
    gate = signal.sosfilt(signal.butter(2, 40, "high", fs=RATE, output="sos"),
                          x[:int(RATE * search)])
    x = x[np.flatnonzero(abs(gate) > 0.1 * max(abs(gate)))[0]:]

    def rms(start, end):
        return db(np.mean(x[int(RATE * start):int(RATE * end)] ** 2))

    freq = np.fft.rfftfreq(32768, 1 / RATE)
    attack = spectrum(x, 0.1)
    body = spectrum(x, 0.32 if long else 0.115)
    peaks, _ = signal.find_peaks(body, distance=3)
    strongest = peaks[np.argsort(-body[peaks])[:3]]
    bright = signal.sosfilt(signal.butter(4, 3500, "high", fs=RATE, output="sos"), x[:2400])
    contact = db(np.mean(bright[:480] ** 2) / np.mean(x[:2400] ** 2))
    high = db(attack[freq >= 3500].sum() / attack.sum())
    tail = rms(0.11, 0.21) - rms(0, 0.05)
    sustain = rms(0.75, 1) - rms(0, 0.1) if long else None
    return [round(freq[i]) for i in strongest] + [
        round(contact, 1), round(high, 1), round(tail, 1), round(sustain, 1) if long else ""]


def friction_windows(refs, renders):
    # Chapter markers identify the wind gong sizes, not mallet trajectory.
    yield refs / "Wvc7uI2HuAs.webm", (310, 313, 257, 264)
    for directory in renders:
        for path in sorted(directory.glob("Rub*.wav")):
            yield path, (1.5, 2.5)


def friction(refs, renders):
    for path, offsets in friction_windows(refs, renders):
        for at in offsets:
            power = spectrum(audio(path, at), 0.45)
            peak = np.argmax(power) * RATE / 32768
            print(path, at, round(peak), "Hz")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("refs", type=Path)
    parser.add_argument("renders", type=Path, nargs="+")
    parser.add_argument("--friction", action="store_true",
                        help="Compare steady gong rubs against Wvc7uI2HuAs.webm")
    args = parser.parse_args()
    if args.friction:
        friction(args.refs, args.renders)
        return
    with Path(__file__).with_name("drum_percussion.csv").open() as manifest:
        for row in csv.DictReader(manifest):
            key = row["render"]
            path = args.refs / row["filename"]
            if not path.is_file():
                print("Missing", path)
                continue
            print(key, path.stem, *readings(audio(path, float(row["seconds"]) - 0.015), key))
            for directory in args.renders:
                print(key, directory.name, *readings(audio(directory / f"{key}.wav", 0), key))


if __name__ == "__main__":
    main()
