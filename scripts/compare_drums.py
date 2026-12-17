"""Offline drum comparison. See docs/audio/drums.md for inputs and limitations."""

import argparse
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


def stats(audio, rate):
    """Attack and body power spectra plus relative decay times."""
    x = audio.astype(np.float64)
    peak = np.max(np.abs(x))
    if not peak or not np.isfinite(peak):
        raise ValueError("Empty or invalid recording")
    x /= peak
    x = x[np.argmax(np.abs(x) > 0.055):]
    step = rate // 100
    energy = (x[:len(x) // step * step] ** 2).reshape(-1, step).mean(axis=1)

    def decay(db):
        return 10 * np.flatnonzero(energy > energy.max() * 10 ** (-db / 10))[-1]

    def spectrum(start, end):
        section = x[int(rate * start):int(end * rate)]
        power = abs(np.fft.rfft(section * np.hanning(len(section)), rate)) ** 2
        power /= power.sum() + 1e-20
        return (20 + np.argmax(power[20:]), power @ np.arange(len(power)),
                10 * np.log10(power[1500:].sum() + 1e-10))

    return [*spectrum(0, 0.03), *spectrum(0.03, 0.22), decay(20), decay(40),
            10 * np.argmax(energy)]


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



def compare(kind, path):
    groups = defaultdict(list)
    if kind == "timpani":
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
            groups[name].append(stats(audio[:, channel] if audio.ndim == 2 else audio, rate))
    if not groups:
        raise ValueError(f"No {kind} recordings in {path}")
    print(f"{kind:24}   n   attack (Hz, centroid, dB hi)   body   last -20 / -40 dB, peak time (ms)")
    for name, rows in sorted(groups.items()):
        print(f"{name:24} {len(rows):3}", np.rint(np.median(rows, axis=0)).astype(int))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("kind", choices=["timpani", "kick", "drs", "crocell", "sim"])
    parser.add_argument("path", type=Path)
    args = parser.parse_args()
    compare(args.kind, args.path)
