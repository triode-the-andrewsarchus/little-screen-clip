"""Offline drum comparison. See docs/audio/drums.md for inputs and limitations."""

import argparse
import csv
import hashlib
import subprocess
from collections import defaultdict
from io import BytesIO
from pathlib import Path
from zipfile import ZipFile

import numpy as np
from scipy.io import wavfile

# Zero-based WAV channels per DRSKit 2.1 instrument XML filechannel.
# The kit's mixer channel order differs from the multichannel recordings.
DRS = dict(Snare=9, Kdrum=3, Tom1=10, Tom2=11, Tom3=12,
           Hihat=2, Crash=5, Ride=7)


# CrocellKit 1.1, zero-based indices from each instrument's XML.
# OHCenter provides the same perspective on both sides of the kit.
CROCELL = dict(ChinaL=7, ChinaR=7, SplashL=7, SplashR=7, CrashL=7,
               RideR=10, RideRBell=10, SnareRim=12, SnareRimShot=12,
               HihatPedal=4)


def spectrum(x, rate, start, end):
    section = x[int(rate * start):int(end * rate)]
    if len(section) < rate // 100 or not np.any(section):
        return (np.nan,) * 3
    power = abs(np.fft.rfft(section * np.hanning(len(section)), rate)) ** 2
    power /= power.sum() + 1e-20
    return (20 + np.argmax(power[20:]), power @ np.arange(len(power)),
            10 * np.log10(power[1500:].sum() + 1e-10))


def ring_stats(x, rate):
    """Strongest 25 Hz slice of the low and high midrange after the attack."""
    def power(start, end):
        segment = x[round(start * rate):round(end * rate)]
        window = segment * np.hanning(len(segment))
        return abs(np.fft.rfft(window, rate) / len(segment)) ** 2

    if len(x) < round(0.2 * rate) or rate < 8000:
        return [np.nan] * 4
    attack = power(0, 0.02).sum()
    tail = power(0.09, 0.2)
    values = []
    for band in (tail[700:1500], tail[1500:4000]):
        total = band.sum()
        if not attack or total < attack * 1e-9:
            values.extend([np.nan, np.nan])
            continue
        strongest = np.convolve(band, np.ones(25), mode="valid").max()
        values.extend([100 * strongest / total, 10 * np.log10(strongest / attack)])
    return values


def stats(audio, rate, extended=False):
    """Attack and body power spectra plus relative decay times."""
    x = audio.astype(np.float64)
    peak = np.max(np.abs(x))
    if not peak or not np.isfinite(peak):
        raise ValueError("Empty or invalid recording")
    x /= peak
    x = x[np.argmax(np.abs(x) > 0.055):]
    step = rate // 100
    if step == 0 or len(x) < step:
        raise ValueError("Recording has less than 10 ms after the detected onset")
    energy = (x[:len(x) // step * step] ** 2).reshape(-1, step).mean(axis=1)

    def decay(db):
        return 10 * np.flatnonzero(energy > energy.max() * 10 ** (-db / 10))[-1]

    result = [*spectrum(x, rate, 0, 0.03), *spectrum(x, rate, 0.03, 0.22), decay(20), decay(40),
              10 * np.argmax(energy)]
    if extended:
        # Ignore the noise floor after the strike dies away.
        for start in (250, 800):
            window = energy[start // 10:start // 10 + 19]
            audible = len(window) == 19 and window.mean() > energy.max() * 1e-4
            result.append(spectrum(x, rate, start / 1000, (start + 190) / 1000)[1]
                          if audible else np.nan)
        result.extend(ring_stats(x, rate))
        result.append(10 * len(energy) - result[7] < 100)
    return result


def read_take(path, channel):
    if path.suffix.lower() == ".wav":
        rate, audio = wavfile.read(path)
        if audio.ndim == 1:
            audio = audio[:, None]
        return rate, audio[:, int(channel)] if channel else audio.mean(axis=1)
    if channel:
        raise ValueError("Individual channel selection requires WAV")
    if path.suffix.lower() not in {".mp3", ".flac"}:
        raise ValueError(f"Expected a single WAV, MP3 or FLAC strike in {path}")
    cmd = ["ffmpeg", "-v", "error", "-f", path.suffix[1:].lower(), "-i", "pipe:0",
           "-ac", "1", "-ar", "48000", "-f", "f32le", "-"]
    with path.open("rb") as source:
        raw = subprocess.check_output(cmd, stdin=source)
    return 48000, np.frombuffer(raw, dtype="<f4")


def manifest(path, groups, split, extended):
    seen = {}
    with path.open(newline="", encoding="utf8") as source:
        for row in csv.DictReader(source):
            group = row["split"]
            if seen.setdefault(row["model"], group) != group:
                raise ValueError(f"Model crosses splits: {row['model']}")
            if split != group:
                continue
            take = path.parent / row["file"]
            if row.get("sha256") and hashlib.sha256(take.read_bytes()).hexdigest() != row["sha256"]:
                raise ValueError(f"Recording changed: {take}")
            rate, audio = read_take(take, row.get("channel"))
            groups[row["kind"]].append(stats(audio, rate, extended))


def timpani(archive, groups):
    import h5py

    with ZipFile(archive) as z:
        for name in z.namelist():
            if not name.endswith("_recordings.sofa"):
                continue
            with h5py.File(BytesIO(z.read(name))) as data:
                rate = 44100
                length = round(rate / float(data["N"][1]))
                if length // 2 + 1 != len(data["N"]):
                    raise ValueError("Unexpected SOFA frequency grid")
                for ch in (12, 0, 28, 18):
                    pos = data["ReceiverPosition"][ch]
                    signal = data["Data.Real"][0, ch] + 1j * data["Data.Imag"][0, ch]
                    x = np.fft.irfft(signal, n=length)
                    key = f"{Path(name).parent.name} #{ch+1} ({pos[1]:.1f}°)"
                    groups[key].append(stats(x, rate))



def compare(kind, path, split="train", extended=False):
    groups = defaultdict(list)
    if kind == "manifest":
        manifest(path, groups, split, extended)
    elif kind == "timpani":
        timpani(path, groups)
    else:
        for file in sorted(path.glob("*.wav")):
            rate, audio = wavfile.read(file)
            channel = 0
            name = file.stem.split("-")[0]
            if kind == "drs":
                name = file.stem.split("-")[-1]
                channel = DRS[name.split("_")[0]]
            elif kind == "crocell":
                name = file.stem.split("-")[-1]
                if name not in CROCELL:
                    continue
                channel = CROCELL[name]
            if kind == "kick":
                name = "kick"
            groups[name].append(stats(audio[:, channel] if audio.ndim == 2 else audio, rate, extended))
    report(groups, kind, path, extended)


def report(groups, kind, path, extended):
    """Show column medians, summing the optional truncation flag separately."""
    if not groups:
        raise ValueError(f"No {kind} recordings in {path}")
    print(f"{kind:24}   n   attack (Hz, centroid, dB hi)   body   last -20 / -40 dB, peak time (ms)")
    if extended:
        print("Extra columns include centroids at 250 and 800 ms (Hz), strongest 25 Hz slice "
              "(% of band, dB vs attack) at 90–200 ms in 700–1500 and 1500–4000 Hz, "
              "then takes ending near the -40 dB crossing")
    for name, rows in sorted(groups.items()):
        columns = np.array(rows).T
        values = []
        for column in (columns[:-1] if extended else columns):
            valid = column[np.isfinite(column)]
            values.append(f"{np.median(valid):.0f}" if len(valid) else "–")
        if extended:
            values.append(str(int(columns[-1].sum())))
        print(f"{name:24} {len(rows):3}", " ".join(values))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("kind", choices=["timpani", "kick", "drs", "crocell", "sim", "manifest"])
    parser.add_argument("path", type=Path)
    parser.add_argument("--split", default="train", choices=["train", "test"])
    parser.add_argument("--extended", action="store_true")
    args = parser.parse_args()
    if args.extended and args.kind == "timpani":
        parser.error("--extended requires individual recordings")
    compare(args.kind, args.path, args.split, args.extended)
