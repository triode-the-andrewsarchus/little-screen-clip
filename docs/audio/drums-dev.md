# Drums

## Design and model

The playable overhead view draws on the supplied video. [Tune-Bot](https://tune-bot.com/tuning-guide/) informed the separation of lug pitch and overall pitch. [MODO DRUM](https://www.ikmultimedia.com/products/mododrum/) and [Superior Drummer](https://www.toontrack.com/blog/how-to-achieve-a-realistic-programmed-drum-sound-with-bleed-in-superior-drummer-3/) informed the construction and bleed controls. [Shure's microphone guide](https://www.shure.com/en-US/docs/education/Microphone-Techniques-for-Recording) provides practical placement context.

The renderer uses a spectral approximation to the wave equation. Ordinary heads have 32 circular Bessel mode families with a fixed rim. Each non-axisymmetric family has independent sine and cosine states so a second strike can arrive from another direction while the first is still ringing. A Hertz contact spring exchanges momentum with the stick at 48 kHz. The estimated extra tension follows the energy in the membrane. Holding the kick beater adds loss at the contact patch. The wireframe reconstructs the displacement from captured oscillator states. The close mic uses a spatially averaged projection of these same modes. The lowest coupled pair contributes to the under mic with different signs. The inferred positions and directivity are approximations.

[Timber](https://github.com/mikeday/timber) is a useful Rust comparison with a finite-difference disc. [Avanzini and Marogna](https://avanzini.di.unimi.it/downloads/publications/avanzini_taslp10.pdf) describe tension modulation in a modal model. The reduced model combines circular membrane mode ratios, empirical assembled pitch, an air spring between heads, a vent resonance, shell modes, a short pitch glide, stochastic stick noise and wire excitation. Crashes and splashes use [free-edge plate modes](drum-calibration-dev.md#free-edge-plate-study) for both the sound and moving surface. The ride, China and hi-hats retain fitted modes. All use material, profile and cutout adjustments plus a diffuse wash. Pedal movement changes damping and mode spacing. Contact and residual motion contribute to the sound on release. The pressure proxy from each radiating body excites its neighbors before microphone mixing. The kit and the three auxiliary instruments occupy separate groups.

Pressure travels between instrument centers at 343 m/s, using the kit plan's 1.8 m scale and the cymbal height offset. Each source uses the same pre-microphone history for flight time and bleed. Adjusting gain or moving a mic cannot excite a drum.

To hear a single press stroke, strike the snare where you want the tip to land, then choose **Buzz** → **Short**, **Medium** or **Long**. Space repeats the stroke. Use **Repeat selected** for a steady pulse. In **Focus**, pin one press, try a second length, then drag across **Contact** or **Waveform** to inspect the current stroke on the mesh. The gold shaft lifts with the simulated tip. The gap is exaggerated. Brushes have their own sweep and tap controls.

Use **Snare wires** beside **Side stick** to flip the throw-off during playback. Re-engaging restores your strand count, wire material and tension. Selecting a new strand count also engages the wires.

The snare uses four representative lines of fixed-ended string cells across the resonant head. Each can separate, collide and push back on the head through a projection onto the coupled low modes. Tension, strand count and wire material change wave speed, inertia, damping and the unresolved high-frequency texture. The reduced model draws on [Bilbao’s snare drum study](https://www.pure.ed.ac.uk/ws/portalfiles/portal/11222120/1.3651240.pdf). It approximates the cavity with modes and the fine helical resonances with filtered noise driven by contact impulses.

Relevant acoustics include [coupled drumheads](https://huskiecommons.lib.niu.edu/allgraduate-thesesdissertations/974/), [strike intensity](https://pubs.aip.org/asa/jasa/article/150/1/202/606515/The-evolution-of-drum-modes-with-strike-intensity), [hi-hat contact](https://www.jstage.jst.go.jp/article/ast/44/5/44_E2293/_article) and [preferred timpani modes](https://wtt.pauken.org/chapter-3/preferred-modes). The model simplifies contact, radiation and losses. Material names, shell dimensions, hole patterns and wire varieties give comparative estimates. Predicting an exact instrument would require its measured geometry, individual head and wire properties, tension field and acoustic environment.

## Comparing against recordings

See the [expanded calibration and reserved comparisons](drum-calibration-dev.md) for the latest results. These reference recordings stay outside the project. The app synthesizes every hit locally.

* [TU Berlin anechoic array database](https://depositonce.tu-berlin.de/items/b194da8b-e98c-4761-9100-2b0bb6ba93e8), [technical documentation](https://api-depositonce.tu-berlin.de/server/api/core/bitstreams/8d25bc14-a882-4f45-be0d-7e0c0035221c/content) and [instrument notes](https://api-depositonce.tu-berlin.de/server/api/core/bitstreams/d774aa3c-50f6-4170-bc14-67d7ab1b44be/content). The 19 hand-crank and 18 pedal timpani recordings have 32 calibrated, frequency-compensated microphone channels. Compare capsules 13, 1, 29 and 19 at different elevations. Capsule 13 faces the head at 2.06 m. The SOFA metadata says D2 with A at 430 Hz. The dominant measured partial directly above the head is near 142 Hz. The comparison render targets that observed peak, without equating it with the score pitch. Mallet and strike location affect the overtone balance. A single close-mic model only approximates the directional differences.
* [M. Cheshire, Kick Drum Microphone Taxonomy, AES 159th Convention](https://github.com/Matthew-Cheshire/kick-taxonomy-aes-159th). Four strikes for each of 46 configurations using 32 microphones, with the kick-out position centered on the port. The same drum and tuning help isolate microphone variation. The supplied files are loudness-normalized.
* [DrumGizmo DRSKit 2.1](https://www.drumgizmo.org/wiki/doku.php?id=kits:drskit), recorded in 13 channels. For the snare and toms use the Shure SM57, for kick the audience-side AKG D112, for hi-hat and ride the Beyerdynamic MCE 86 II and for left crash the left Røde NT5 overhead. The WAV channel index comes from each instrument's XML. The mixer lists the channels in a different order. The recorded kit includes two floor toms and uses a thin crash as its ride, so pitches and tails can differ substantially.

For each hit find the first sample exceeding 5.5% of peak amplitude. Compute Hann-windowed spectral peak, power centroid and fraction of power above 1.5 kHz in dB for 0–30 ms and 30–220 ms. Report the start of the last 10 ms block above −20 and −40 dB relative to the loudest block. These durations depend on room noise and recording length. They are not reverberation times. Compare medians across takes. The figures describe timbre and decay, without measuring absolute SPL or perceptual realism.

### What changed after measurement

The first render put too much energy into broadband cymbal noise. The engine now rolls off the higher plate modes, colors the stick and wire noise separately, and uses a different transient and sustain envelope for each cymbal family. The initial toms lost energy too quickly. Their losses now account for head type, detuning, depth and damping. Comparing held and rebounding kick strokes prompted a separate beater-contact control. Timpani have a fast initial decay and a quieter pitched tail, with additional upper modes excited by hard mallets.

The following historical comparison predates the spatial solver. The table compares the original synthesized sound, the revised sound and the full reference groups. Frequencies are power centroids in the 30–220 ms window. Times are the last block above −20 dB. The original kick had a single articulation. The released-beater comparison uses the new control.

| Piece | Recorded hits | Initial Hz | Revised Hz | Recorded Hz | Initial ms | Revised ms | Recorded ms |
|---|---:|---:|---:|---:|---:|---:|---:|
| Closed hat | 24 | 12,701 | 8,647 | 8,330 | 20 | 120 | 110 |
| Half-open hat | 18 | 13,831 | 6,402 | 6,536 | 130 | 720 | 595 |
| Open hat | 18 | 13,351 | 5,005 | 5,072 | 280 | 1,700 | 1,765 |
| Ride tip | 15 | 11,457 | 2,114 | 2,045 | 430 | 1,720 | 1,790 |
| Crash | 11 | 11,942 | 2,988 | 3,160 | 350 | 1,480 | 1,240 |
| Kick, beater held | 28 | 56 | 57 | 82 | 150 | 230 | 255 |
| Kick, released | 29 | — | 58 | 61 | — | 420 | 430 |
| Snare | 29 | 5,623 | 840 | 870 | 130 | 140 | 50 |
| High tom | 27 | 136 | 148 | 132 | 160 | 550 | 460 |
| Mid tom | 30 | 102 | 111 | 93 | 160 | 560 | 1,280 |
| Floor tom | 30 | 76 | 86 | 101 | 200 | 750 | 650 |

With the spatial solver and wire contact enabled, the three simulated snare velocities give a median 195 Hz body peak, 890 Hz centroid, 50 ms to −20 dB and 130 ms to −40 dB. The 29 reference hits give 193 Hz, 870 Hz, 50 ms and 230 ms. The quieter part still ends sooner. Soft and hard felt on the 142 Hz timpani give a 142 Hz peak with 330 and 450 ms to −20 dB. The soft-felt result remains darker than the pedal timpani recording above the head.

### Plate and pedal comparison

The additional [CrocellKit 1.1](https://www.drumgizmo.org/wiki/doku.php?id=kits:crocellkit) comparison used 113 strikes across ten articulations. Each instrument contributed up to twelve files spaced across the archive order. Use the center overhead for both Chinas, both splashes and left crash, and the corresponding close channel for ride, bell, pedal, snare rim and rimshot.

| Sound | Simulated body centroid | Recorded body centroid | Simulated time to −20 dB | Recorded time to −20 dB |
|---|---:|---:|---:|---:|
| China | 1,942 Hz | 2,909 / 1,990 Hz | 1,230 ms | 1,145 / 1,830 ms |
| Splash | 5,018 Hz | 5,296 / 5,989 Hz | 630 ms | 830 / 610 ms |
| Ride bell | 3,347 Hz | 3,342 Hz | 560 ms | 460 ms |
| Pedal | 5,571 Hz | 3,847 Hz | 70 ms | 70 ms |

Thin and folded cymbals now develop a band of unresolved partials as energy transfers away from the initial strike. The loudest 10 ms windows for China and splash start at 130 ms and 20 ms. Recorded medians are 70 / 120 ms and 0 / 80 ms. The pedal has an initial stand and air pulse near closure. Its strongest attack peak is 197 Hz against 234 Hz in DRSKit and 56 Hz in CrocellKit. The pedal body centroid lies between CrocellKit and the 6,240 Hz DRSKit result. The bell still takes longer to fall 20 dB, then falls to −40 dB sooner than the recordings. A similar centroid can also conceal very different individual peaks. The comparison uses the same recordings used in development and does not establish an exact acoustic match. The later [percussion study](drum-calibration-dev.md) includes taiko and rototom recordings.

### Reproduce locally

The optional script uses Python with NumPy and SciPy. Reading the TU Berlin ZIP files also requires h5py. Run from the repository root. The ignored Rust test creates a new directory for its output and refuses to reuse an existing one. It renders four seconds at 48 kHz at three velocities, with sympathetic excitation and bleed off. It uses the close mic except for crash, China and splash, which use overheads.

```bash
export DRUM_RENDER_DIR="$(mktemp -d)/drum-renders"
cargo test --release --locked -p clip-workbench render_drum_comparisons -- --ignored
python3 scripts/compare_drums.py sim "$DRUM_RENDER_DIR"
# Provide a flat directory of CrocellKit WAVs with their original filenames.
python3 scripts/compare_drums.py crocell /path/to/crocell-hits
python3 scripts/compare_drums.py kick /path/to/kick-taxonomy-aes-159th
python3 scripts/compare_drums.py timpani /path/to/2_Timpani_recordings.zip
python3 scripts/compare_drums.py timpani /path/to/2_Pedal_timpani_recordings.zip
```

For DRSKit, unpack version 2.1 into a separate directory and set `DRS` to the directory containing `DRSKit_full.xml`. The following Bash commands collect links to the 293 comparison strikes without copying the audio.

```bash
hits="$(mktemp -d)"
for name in Snare Snare_rim Kdrum_with_contact Kdrum_without_contact Tom1 Tom2 Tom3 \
            Hihat_closed Hihat_open Hihat_semi_open Hihat_foot Ride_tip Ride_tip_bell Crash_left_shank
do
    ln -s "$(realpath "$DRS")/$name/samples/"*.wav "$hits/"
done
python3 scripts/compare_drums.py drs "$hits"
```
