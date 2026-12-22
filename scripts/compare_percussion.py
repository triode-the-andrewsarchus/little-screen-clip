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


def audio(path, at, duration=1.5):
    # Keep the original timeline, including any encoder padding. Decode only
    # the excerpt; a single multi-note instrument recording can last minutes.
    data = subprocess.check_output([
        "ffmpeg", "-loglevel", "error", "-ss", str(max(0, at)),
        "-i", str(path), "-t", str(duration), "-ac", "1", "-ar", str(RATE),
        "-f", "f32le", "-",
    ])
    return np.frombuffer(data, "<f4").astype(float)


def db(power):
    return 10 * np.log10(1e-20 + power)


def spectrum(x, duration):
    samples = x[:int(duration * RATE)]
    return abs(np.fft.rfft(samples * np.hanning(len(samples)), 32768)) ** 2


def align(x, search, cutoff, threshold):
    gate = signal.sosfilt(signal.butter(2, cutoff, "high", fs=RATE, output="sos"),
                          x[:int(RATE * search)])
    return x[np.flatnonzero(abs(gate) > threshold * max(abs(gate)))[0]:]


def readings(x, key):
    long = key.startswith(("Vibra", "Gong", "Xyl", "Steel"))
    search = 0.35 if key.startswith(("Vibra", "Gong")) else 0.06
    x = align(x, search, 40, 0.1)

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


def envelope(path, at, *, search, duration, windows_ms, bands):
    x = align(audio(path, at, 3), search, 45, 0.09)
    level = np.mean(x[:int(duration * RATE)] ** 2)
    edges = np.array(windows_ms) * (RATE // 1000)
    rows = []
    for start, end in zip(edges, edges[1:]):
        y = x[start:end]
        # Zero pad to a 1 Hz bin spacing for every window.
        power = abs(np.fft.rfft(y * np.hanning(len(y)), RATE)) ** 2
        shares = np.add.reduceat(power, bands)[:-1] / power.sum()
        rows.append([db(np.mean(y ** 2) / level), *db(shares)])
    return np.array(rows)


def compare_envelope(row, path, renders):
    key = row["render"]
    gong = key.startswith("Gong")
    if gong:
        settings = dict(search=0.18, duration=0.4, windows_ms=[0, 30, 160, 400, 900, 1650, 2700],
                        bands=[30, 150, 340, 700, 1600, 4000])
    else:
        settings = dict(search=0.085, duration=0.1, windows_ms=[0, 9, 26, 64, 104],
                        bands=[0, 120, 208, 320, 490, 780, 1400, 2700, 4500, 8500])
    ref = envelope(path, float(row["seconds"]) - (0.05 if gong else 0.04), **settings)
    print(key, path.stem)
    if gong:
        print("700–1600 Hz rise (dB)", round(ref[4, 4] - ref[1, 4], 1))
    for directory in renders:
        sim = envelope(directory / f"{key}.wav", 0, **settings)
        rise = ("rise", round(sim[4, 4] - sim[1, 4], 1)) if gong else ()
        print(directory.name, *rise, "mean absolute error (dB)", round(np.abs(sim - ref).mean(), 2))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("refs", type=Path)
    parser.add_argument("renders", type=Path, nargs="+")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--friction", action="store_true",
                      help="Compare steady gong rubs against Wvc7uI2HuAs.webm")
    mode.add_argument("--gong", dest="family", action="store_const", const="Gong",
                      help="Compare level and spectral evolution over the first 2.7 seconds")
    mode.add_argument("--djembe", dest="family", action="store_const", const="Djembe",
                      help="Compare hand contact and resonant body over the first 104 ms")
    args = parser.parse_args()
    if args.friction:
        friction(args.refs, args.renders)
        return
    compare = compare_envelope if args.family else compare_strike
    for row, path in references(args.refs, args.family):
        compare(row, path, args.renders)


def references(refs, family):
    with Path(__file__).with_name("drum_percussion.csv").open() as manifest:
        for row in csv.DictReader(manifest):
            if family and not row["render"].startswith(family):
                continue
            path = refs / row["filename"]
            if path.is_file():
                yield row, path
            else:
                print("Missing", path)


def compare_strike(row, path, renders):
    key = row["render"]
    print(key, path.stem, *readings(audio(path, float(row["seconds"]) - 0.015), key))
    for directory in renders:
        print(key, directory.name, *readings(audio(directory / f"{key}.wav", 0), key))


if __name__ == "__main__":
    main()
