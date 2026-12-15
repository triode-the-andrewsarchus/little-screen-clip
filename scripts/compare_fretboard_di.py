"""Check dry fretboard renders against separately downloaded guitar DIs.

Run with Python 3, numpy, scipy, soundfile and mido. See the Fretboard section
of docs/workbench-instruments.md for the archive layout and render command.
"""

import argparse
from pathlib import Path
import xml.etree.ElementTree as ET

import mido
import numpy as np
from scipy.signal import resample_poly, welch
import soundfile as sf

RATE = 48000
OPEN = (64, 59, 55, 50, 45, 40)  # high E first
WINDOWS = [(60, 160), (400, 500), (1000, 1100), (1900, 2000)]
BINS = np.fft.rfftfreq(16384, 1 / RATE)


def read(path):
    samples, rate = sf.read(path, always_2d=True)
    return resample_poly(samples[:, 0], RATE, rate)


def align(samples, search_ms=500):
    # First 1 ms block reaching 3.5% of peak block power, with 1 ms pre-roll.
    head = samples[:search_ms * 48]
    power = ((head - head.mean()).reshape(-1, 48) ** 2).mean(axis=1)
    onset = np.argmax(power > power.max() * 0.035)
    return samples[max(0, onset - 1) * 48:]


def isolated(root, source):
    for string in range(1, 7):
        if source.startswith("HB-"):
            folder = root / "EG-IPT" / source / "DI/ordinario"
            files = sorted(folder.glob(f"*_{string}s_DI.wav"))
            if len(files) != 23:
                raise ValueError(f"Expected 23 frets per string under {folder}")
        else:
            files = [root / "Clean" / source / f"{string}-{f}.wav" for f in range(23)]
        for fret in range(1, 23, 2):  # even frets were used to tune the engine
            yield string, fret, align(read(files[fret]))


def pf300(root):
    path = root / "P1_singlenotes/audio/directinput/directinput_allsinglenotes.wav"
    samples = read(path)
    for index in range(138):
        fret = index % 23
        if fret % 2:
            start = index * RATE * 4
            yield 6 - index // 23, fret, align(samples[start - 8800:start + 3 * RATE])


def les_paul(root):
    folder = root / "IDMT-SMT-GUITAR_V2/dataset2"
    for name in ("E1", "B", "G", "D", "A", "E"):
        stem = f"LP_{name}_fret_0-20"
        audio = read(folder / "audio" / (stem + ".wav"))
        for event in ET.parse(folder / "annotation" / (stem + ".xml")).iter("event"):
            onset = float(event.findtext("onsetSec"))
            if float(event.findtext("offsetSec")) - onset < 0.55:
                continue
            fret = int(event.findtext("fretNumber"))
            string = 7 - int(event.findtext("stringNumber"))
            start = round(RATE * onset)
            yield string, fret, align(audio[start - 2400:start + RATE], 150)


def solo_notes(midi):
    # Each channel corresponds to one string. Reject overlapping notes
    # including chords and notes cut short by another onset.
    active = set()
    candidate = None
    time = 0
    for message in midi:
        time += message.time
        if message.type not in ("note_on", "note_off"):
            continue
        key = (message.channel, message.note)
        if message.type == "note_on" and message.velocity:
            candidate = None if active else time
            active.add(key)
        else:
            active.discard(key)
            if not active and candidate is not None and time - candidate >= 0.35:
                yield candidate, key[0] + 1, key[1] - OPEN[key[0]]
            candidate = None


def t7(root):
    folder = root / "P3_music"
    for number in range(1, 13):
        midi = mido.MidiFile(folder / f"midi/midi_{number:02}.mid")
        audio = read(folder / f"audio/directinput/directinput_{number:02}.wav")
        for onset, string, fret in solo_notes(midi):
            if 0 <= fret <= 21:
                start = round(RATE * onset)
                # Use only the interior of each annotated note. There is no
                # reliable attack or release time in these continuous phrases.
                samples = audio[start + 2400:start + 12000]
                # MIDI timing and other strings bleeding through can spoil a match.
                frame = samples[2880:7680]
                peak = BINS[np.argmax(abs(np.fft.rfft(frame * np.hanning(len(frame)), 16384)))]
                harmonic = peak / frequency(string, fret)
                if round(harmonic) >= 1 and abs(harmonic - round(harmonic)) < 0.05:
                    yield string, fret, samples


def frequency(string, fret):
    return 440 * 2 ** ((OPEN[string - 1] + fret - 69) / 12)


def bass_notes(root, pickup, style):
    for instrument in (1, 2, 3):
        # Leave the entire Yamaha out of training. Use odd frets on
        # the other two instruments, and compare both playing styles.
        frets = range(13) if instrument == 3 else range(1, 13, 2)
        for string in range(1, 5):
            for fret in frets:
                file = f"BS_{instrument}_EQ_{pickup}_{style}_NO_{string}_{fret}.wav"
                samples = read(root / "PS" / style / file)
                yield 5 - string, fret, align(samples, 1000)


def gada_bass(root, model):
    # Standard first-position fingerings, inferred from note names.
    for note, string, fret in [("F", 4, 1), ("Gsh", 4, 4), ("C", 3, 3), ("D", 2, 0)]:
        path, = (root / "gada").glob(f"{model}_{note}_*.wav")
        yield string, fret, align(read(path), 1800)


def features(samples, hz, windows):
    levels, bands = [], []
    samples = samples - samples.mean()
    for index, (start, end) in enumerate([(0, 30), *windows]):
        frame = samples[start * 48:end * 48]
        if len(frame) != (end - start) * 48:
            raise ValueError("Truncated note")
        levels.append(10 * np.log10(np.mean(frame ** 2) + 1e-16))
        if 1 <= index <= 3:
            power = abs(np.fft.rfft(frame * np.hanning(len(frame)), 16384)) ** 2
            total = power[BINS >= 0.65 * hz].sum()
            for threshold in (1.5, 3.5, 7.5):
                fraction = power[BINS >= threshold * hz].sum() / total
                bands.append(10 * np.log10(max(fraction, 10 ** -4.5)))
    return np.array(bands), np.array(levels) - levels[1]


def pitch_matches(samples, hz):
    # Several source annotations miss the played pitch by a semitone.
    # Require a stable dominant partial within half a semitone.
    frame = samples[60 * 48:460 * 48]
    power = abs(np.fft.rfft((frame - frame.mean()) * np.hanning(len(frame)), RATE * 2))
    ratio = np.argmax(power) / (2 * hz)
    return ratio >= 0.5 and abs(1200 * np.log2(ratio / max(1, round(ratio)))) < 50


def compare(notes, guitars, renders, windows, *, bass=False):
    times = WINDOWS[:windows]
    if bass:
        times[-1] = (1600, 1700)
    results = {name: [] for name in guitars}
    for string, fret, samples in notes:
        hz = frequency(string + 2, fret) / 2 if bass else frequency(string, fret)
        if windows > 1 and not pitch_matches(samples, hz):
            continue
        bands, levels = features(samples, hz, times)
        for name in guitars:
            errors = []
            for render in renders:
                course = string + (name == "Long Reach 6")  # high C
                path = render / name / f"{course}-{fret}.wav"
                model, envelope = features(align(read(path)), hz, times)
                delta = abs(envelope - levels)
                error = [abs(model - bands).mean()]
                if windows > 1:
                    error.extend([delta[0], delta[2:].mean()])
                errors.append(error)
            results[name].append(errors)
    for name, scores in results.items():
        if not scores:
            raise ValueError(f"No matching notes for {name}")
        print(f"{name:16} {len(scores):3}", np.median(scores, axis=0).T.round(2).tolist())


def compare_basses(root, renders):
    for pickup, names in [
        (1, ["Pocket P"]),
        (2, ["J Walk", "Pony PJ", "Long Reach 6", "Orbit 8"]),
        (3, ["Ray Rider 5", "Choir 12"]),
    ]:
        for style in ("PK", "FS"):
            print("IDMT bass", style, "pickup", pickup)
            compare(bass_notes(root, pickup, style), names, renders, 4, bass=True)
    if (root / "gada").is_dir():
        for source, name in [("EpiBass", "J Walk"), ("QuintusBass", "Pony PJ")]:
            print("GADA", source)
            compare(gada_bass(root, source), [name], renders, 4, bass=True)


def pickup_contrasts(folder):
    # Direct bridge clips, no amp, pots or cab. Match the Rust circuit
    # test frequencies and normalize out the gain of each performance.
    def profile(name):
        frequencies, power = welch(read(folder / (name + ".mp3")), RATE, nperseg=8192)
        centers = (125, 250, 500, 1000, 1500, 2000, 2500, 3000, 3500, 4000,
                   5000, 6000, 8000, 10000)
        width = 2 ** (1 / 8)
        bands = 10 * np.log10([
            power[(frequencies > hz / width) & (frequencies < hz * width)].mean()
            for hz in centers
        ])
        return bands - bands[:3].mean()

    passive = np.median([profile(name) for name in (
        "Bare-Knuckle-Pickups-Aftermath", "DiMarzio-Evo-F",
        "Seymour-Duncan-Black-Winter", "Seymour-Duncan-TB4-JB",
    )], axis=0)
    for name in ("EMG-81", "Fishman-Fluence-Modern-V1-active"):
        print(name, "measured active minus passive (dB)", (profile(name) - passive).round(2))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("references", type=Path)
    parser.add_argument("renders", nargs="+", type=Path)
    args = parser.parse_args()
    root = args.references
    print("Median errors in dB, in render order", args.renders)
    print("Preset / notes / harmonic balance / attack / decay (excerpts only have harmonic balance)")
    if (root / "active").is_dir():
        pickup_contrasts(root / "active")
    if (root / "PS").is_dir():
        compare_basses(root, args.renders)
    if not (root / "Clean").is_dir():
        return
    for source, names in [
        ("Bridge-Middle", ["S’master"]),
        ("Bridge", ["Teletar", "Soapbox"]),
        ("Neck", ["Jazzter"]),
        ("HB-bridge", ["Pauly", "Obsidian 8"]),
        ("HB-couple", ["G-Stretch"]),
    ]:
        print(source)
        compare(isolated(root, source), names, args.renders, 4)
    print("PF300 bridge")
    compare(pf300(root), ["Pauly", "Metal Scythe 7"], args.renders, 4)
    print("Les Paul, unknown switch")
    compare(les_paul(root), ["Pauly"], args.renders, 2)
    if (root / "mo").is_dir():
        print("Squier, open strings, 130 mm")
        notes = ((s, 0, align(read(root / "mo" / f"{s}-0.wav"), 1800)) for s in range(1, 7))
        compare(notes, ["S’master"], args.renders, 4)
    print("T7, both pickups, excerpts")
    compare(t7(root), ["Teletar", "Jazzy Guy", "Bell Tower 12"], args.renders, 1)


if __name__ == "__main__":
    main()
