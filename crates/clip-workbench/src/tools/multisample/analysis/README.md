# Multisample analysis

All positions count stereo frames at the capture rate. Both the take end and the sustain loop end are exclusive. Edit markers against the raw or cleaned take without converting timestamps.

## Recording and trimming

The streaming gate checks each channel’s RMS over 4 ms windows. A note starts when either channel exceeds the selected dBFS threshold and its trained room level by 8 dB. A note ends after both channels stay below their close thresholds for the quiet interval. The close thresholds use the higher of the selected level minus 6 dB and the trained floor plus 4 dB. A new attack during a delayed MIDI release resets the quiet counter. No buffers are allocated in the streaming path.

Offline trimming measures the raw recording independently so the attack can be kept from the recorder’s pre-roll. It leaves 3 ms before the first active window and 8 ms after the last active window. Without a profile, it estimates background from the quieter of the first and last 64 ms only when both are at least 20 dB below the peak window. A very quiet pad attack or noisy decay may still need a manual marker adjustment.

## Stationary noise reduction

[Audacity’s two-pass approach](https://www.audacityteam.org/manual/effects/noise-removal-and-repair/noise-reduction/) is a useful model for learning background noise without a pretrained model. Record a few seconds of room tone with the instrument silent, using the actual signal path and gain. Anything present during training can be attenuated later.

The local Rust implementation averages power spectra across up to 256 evenly spaced profile windows. It estimates the signal remaining over the learned noise, then smooths gains over adjacent frequency bins and time, opening quickly for transients. The stereo channels share one complex transform. Both channels receive the same real gain at each frequency to retain phase relationships. Maximum attenuation ranges from 0 to 24 dB according to strength. Zero strength or an empty profile bypasses filtering exactly.

Window size is the next power of two at or above about 31 ms. At 48 kHz this is 2,048 samples. Analysis and synthesis both apply a periodic Hann window with 75% overlap. Padding and overlap normalization preserve frame count and timing at the boundaries. This is an offline operation. It targets steady hum and hiss. Sudden noises, moving tonal interference, or wanted notes in the training signal can produce poor results.

## Sustain loops

[Polyphone’s discussion of sample tools](https://www.polyphone.io/en/documentation/manual/soundfont-editor/tools/sample-tools) describes the practical role of automatic looping and manual crossfades. This implementation retains the recorded audio and proposes markers only. The editor controls any crossfade.

The search excludes the attack and final release, estimates the pitch on the stronger channel with the shared YIN implementation, and falls back to the MIDI note when uncertain. It tries 13 zero-crossing anchors and ten candidate lengths per anchor. Each end is refined around an integer number of periods, comparing stereo waveforms on both sides of the splice. Tests for local discontinuity, quiet passages, large level swings and short loops reject poor matches. Accepted loops are at least 155 ms and four periods long. Scores favor longer loops among otherwise similar candidates.

The result is a suggestion. Beats between oscillators, vibrato, evolving filters or pronounced tails may warrant moving the markers, applying a short crossfade or keeping a one-shot.

## Checks

Run `cargo test --release -p clip-workbench --lib tools::multisample::analysis -- --include-ignored --test-threads=1 --nocapture` to include the keyboard sweep and timing probe.

On a Ryzen 9 5900XT with optimized Rust, a 101,760-frame stereo take at 48 kHz and a two-second noise profile gave these medians over 11 runs in an isolated test harness.

| Operation | Median |
| --- | ---: |
| Feed recording to gate | 0.069 ms |
| Trim and search for a loop | 3.41 ms |
| Estimate profile and denoise at 75% strength | 2.77 ms |

At full strength the synthetic test reduced independent white hiss by 17.8 dB RMS and hum mixed with hiss by 21.4 dB RMS. The loop finder returned bounded candidates for all 128 MIDI-key test tones and rejected the test pluck, short one-shot, DC and mismatched stereo noise. These measurements use synthetic fixtures. They do not establish subjective quality on a particular instrument or physical noise source.
