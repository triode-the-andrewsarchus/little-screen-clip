# Fretboard DI comparisons

These measurements compare the dry preview before and after the shared string and preamp changes. They cover all 10 factory guitars and seven basses. Custom setups use the same changes. All factory values stayed fixed. No recordings are needed at runtime.

## What changed

The original model let high partials ring too long, particularly on short fretted strings. A finite release now rolls off their initial levels and additional damping shortens their sustain. Both depend on harmonic number and speaking length. The first mode keeps its original excitation. Open guitar strings retain more treble, and a small 40 ms transient restores some of the initial pick energy. Bass uses its own rolloff and damping on top of the existing frequency and wrap losses. The preamp change is described below.

## How to read the results

Each cell gives the old and new median absolute error in dB. **Lower is closer.** Harmonic balance compares fractions of energy above 1.5, 3.5 and 7.5 times the nominal pitch, with a −45 dB floor. The 100 ms windows center on 110, 450 and 1,050 ms. Decay compares RMS levels relative to the first window through 1,950 ms for guitar and 1,650 ms for bass. Errors are averaged within each note before taking the median. The script also reports the first 30 ms relative to the first window. This measures attack level, not pick noise or timing.

Comparisons use the same string and fret where annotated, A4 at 440 Hz, no amp, no IR and no random detune. Isolated notes need a dominant frequency within half a semitone of an expected partial. The T7 passages use a separate check on the interior of each MIDI note. A spectral match cannot establish perceptual identity. Pick force, location, string age, action and recording electronics vary.

### Guitar

The initial fit used even frets of the Strat bridge + middle, SG bridge and PF300 bridge. The table uses odd frets of those sets. The final adjustments also considered open-string brightness and attack across instruments, so these are engineering comparisons, not a blind test.

| Model | Reference | Notes | Harmonic balance | Decay |
|---|---|---:|---:|---:|
| S’master | Strat bridge + middle | 66 | 7.76 → 3.54 | 2.88 → 1.95 |
| S’master | Open strings, mid + bridge, 130 mm pluck | 6 | 2.93 → 1.88 | 8.14 → 3.16 |
| Pauly | Les Paul, unknown pickup selection | 119 | 9.97 → 4.62 | 1.91 → 1.48 |
| Pauly | SG bridge | 66 | 10.06 → 4.55 | 5.51 → 3.19 |
| Pauly | PF300 bridge | 66 | 10.78 → 5.07 | 3.28 → 1.79 |
| Teletar | Strat bridge | 66 | 6.90 → 3.56 | 2.96 → 2.42 |
| Soapbox | Strat bridge | 66 | 5.93 → 3.40 | 2.94 → 2.41 |
| Jazzter | Strat neck | 65 | 7.21 → 4.36 | 3.36 → 2.75 |
| G-Stretch | SG both pickups | 66 | 8.99 → 4.27 | 4.80 → 2.35 |
| Metal Scythe 7 | PF300 bridge | 66 | 10.52 → 5.06 | 3.21 → 1.86 |
| Obsidian 8 | SG bridge | 66 | 9.92 → 3.89 | 5.31 → 2.99 |
| Teletar | T7 both pickups | 17 | 11.66 → 9.11 | — |
| Jazzy Guy | T7 both pickups | 17 | 8.65 → 4.72 | — |
| Bell Tower 12 | T7 both pickups | 17 | 8.52 → 5.17 | — |

The Les Paul notes only support the first two windows. Their attack error increased from 0.39 to 0.63 dB. The T7 clips only support an early spectrum comparison. The SG and PF300 are passive humbucker references. Their results say little about active electronics. Other substitutions include narrow single coils for wider singles, SG twins for compact twins, and only the six standard strings for extended ranges and courses.

Sources are Pedroza et al., [EGFxSet, ISMIR 2022](https://zenodo.org/records/7044411) and [Guitar-TECHS, ICASSP 2025](https://zenodo.org/records/14963133) with its [hardware list](https://guitar-techs.github.io/), Fiorini et al., [EG-IPT](https://zenodo.org/records/15205644), Kehling et al., [IDMT-SMT-Guitar](https://zenodo.org/records/7544110), and [Mohamad, Dixon and Harte’s pickup and plucking samples](https://github.com/ZulfadhliM/electric-guitar-samples).

### Active electronics

[Kiiras Instruments](https://kiirasinstruments.com/guitar-pickup-comparisons/) recorded dry bridge humbuckers in one guitar without pots. Compare the EMG 81 and Fishman Fluence Modern Voice 1 to the median of four passive models (Aftermath, Evo, Black Winter and JB). Use 14 quarter-octave bands from 125 Hz to 10 kHz and remove the average gain at 125, 250 and 500 Hz. These are different performances in MP3 files, so the differences estimate broad voicing.

The circuit test compares one hot coil with and without buffering into an assumed 470 pF cable and 1 MΩ input. The former near-unloaded coil produced too sharp a resonance. An effective 135 kΩ and 270 pF input load and an 80 Hz coupling corner bring the mean absolute error in active-minus-passive response from **6.61 to 1.82 dB** for the EMG and **7.30 to 1.92 dB** for the Fishman. These are fitted approximations, not manufacturer circuit specifications. The bass corner is set to 12 Hz to preserve low B. The bass recordings do not isolate active electronics.

### Bass

[Jakob Abeßer’s IDMT-SMT-Bass](https://zenodo.org/records/7188892) includes a Fame Baphomet NTB, Warwick and Yamaha BB604. The fit used even frets on the first two basses with a pick. The comparison uses odd frets there and all frets 0–12 on the Yamaha. The same simulated pluck is evaluated against both styles. There are 100 picked notes per row. The fingerstyle sets have 58 neck, 99 combined and 100 bridge notes after pitch screening. Many Yamaha neck recordings were a semitone off their labels.

| Model | Pickup reference | Pick balance | Fingerstyle balance | Pick decay | Fingerstyle decay |
|---|---|---:|---:|---:|---:|
| Pocket P | Neck | 4.65 → 5.05 | 7.44 → 5.38 | 1.04 → 1.19 | 1.26 → 1.49 |
| J Walk | Both | 5.74 → 3.71 | 10.37 → 6.01 | 1.25 → 1.11 | 0.96 → 1.16 |
| Pony PJ | Both | 5.49 → 3.28 | 10.47 → 6.55 | 1.20 → 1.20 | 0.94 → 1.24 |
| Long Reach 6 | Both | 4.55 → 3.85 | 8.52 → 4.57 | 1.33 → 1.11 | 0.96 → 1.19 |
| Orbit 8 | Both | 5.87 → 4.16 | 9.85 → 6.83 | 1.31 → 1.10 | 0.97 → 1.14 |
| Ray Rider 5 | Bridge | 4.05 → 4.16 | 7.50 → 5.39 | 1.97 → 1.07 | 1.12 → 1.16 |
| Choir 12 | Bridge | 3.30 → 3.62 | 7.53 → 5.37 | 1.92 → 1.05 | 1.05 → 1.24 |

Only the main E–A–D–G strings are compared. Pickup settings do not guarantee matching electronics, scale or winding. The [G.A.D.A. bass DIs](https://gingerpianist.github.io/GADA_demo_page/) give another small check with inferred first-position fingerings. Harmonic error increased from 2.82 to 4.49 dB on four Epiphone notes against J Walk and decreased from 4.59 to 3.44 dB on three Quintus notes against Pony PJ. Decay error increased for both. A separate fingerstyle excitation model and matched short-scale and flatwound DIs would help narrow the remaining differences.

## Reproduce

Extract the archives separately under one reference folder, preserving the original paths. No audio is distributed with these tests.

* For guitars use EGFxSet’s `Clean/`, EG-IPT’s `EG-IPT/HB-{bridge,couple}/DI/ordinario/`, Guitar-TECHS’ `P1_singlenotes/` and `P3_music/`, and the six Les Paul fret runs and XML under `IDMT-SMT-GUITAR_V2/dataset2/`. Optionally put Mohamad’s `string-N/6/05.wav` in `mo/N-0.wav` for N from 1 through 6.
* For bass use IDMT’s `PS/PK/` and `PS/FS/`. Optionally put the eight G.A.D.A. bass WAVs from the [demo repository](https://github.com/GingerPianist/GADA_demo_page/tree/main/rec_samples) in `gada/`.
* Optionally place the six dry Kiiras MP3s in `active/` with their original filenames. The script prints the measured differences used by the Rust circuit test.

Use a new output directory per render, about 1.2 GiB each. Install NumPy, SciPy, soundfile and mido for the analysis only. Run from the repository root.

```bash
FRETBOARD_RENDER_DIR=/tmp/new-notes cargo test -p clip-workbench --release --lib render_fretboard_references -- --ignored
python3 scripts/compare_fretboard_di.py /path/to/references /tmp/new-notes
```

For a side-by-side run, supply multiple render directories in order. The original baseline used the same test renderer on `d06a75d8` with the original four-argument `Pluck::new`. The renderer disables random detuning, renders one main string per course for three seconds and leaves factory pickup settings intact.
