# Live audio

Linux builds use libpipewire-0.3 (0.3.52 or newer), discovered with pkg-config.
Install the PipeWire development headers before building. No server or interface
is opened until **Scan ports** or **Start**. Stop the rig before repatching.
Leaving the audio category stops audio and finalizes a pending WAV.

Choose the PipeWire port aliases under **Live rig** or **Generator**, then click
**Save routing** to write the shared patch to the active `config.toml`. This saves
the sample rate, selected ports and the current NAM and cabinet choices. Unassigned
ports are cleared. The workbench keeps other settings and leaves monitoring off
on startup. Here is a fictional multichannel interface.

```toml
[workbench.live_audio]
RATE = "48000"
MIC1 = "Interface:capture_1"
MIC2 = "Interface:capture_2"
INSTRUMENT_IN = "Interface:capture_3"
HW_FX_SEND_MONO = "Interface:playback_3"
HW_FX_RETURN_L = "Interface:capture_4"
HW_FX_RETURN_R = "Interface:capture_5"
MONITOR_L = "Interface:playback_1"
MONITOR_R = "Interface:playback_2"
# NAM = "/path/to/amp.nam"
# IR = "/path/to/cabinet.wav"
```

## Microphone checks

With both mics connected and running, play the same source into both and press **Match once**. During the three-second measurement keep the source steady. The louder side is attenuated. **Undo** restores the previous gains. These input faders also feed the other live analysis pages, including **Stereo & loudness**. **Auto trim** is the separate continuous option.

The feedback guard watches monitored mic levels for persistent, dominant ringing. A trip mutes both software monitor outputs while recording and metering continue. Lower the gain or correct the routing, then reset the guard and re-enable monitoring. Detection is approximate. It can mistake a sustained note for feedback or miss a feedback event. Direct monitoring in an interface or another application is unaffected.

## Routing and level controls

**Microphones** accepts either mic or both. One input uses its own gain and
feeds both channels. Two inputs preserve stereo. Each meter reads after manual
gain. Automatic matching then attenuates the louder mic by up to 12 dB. The tuner
listens to MIC1 when assigned, otherwise MIC2.

**Instrument** takes a mono DI. Leave all three hardware FX ports empty for a
direct signal. For a pedalboard, patch one send and at least one return. A
single return feeds both channels. The send and tuner follow instrument gain
before any effects. **Link L/R** starts on for stereo returns. Turn it off to
adjust one return, then turn it on to keep that dB offset while moving both
faders. When either fader reaches a limit the pair stops. The control is
inactive with only one return. Hardware bypass fades to
the DI and silences the send. A complete loop stays wired for live switching.
If only part of the loop is configured, bypass it before starting. In that
case the pedal ports stay disconnected until you stop and finish routing.

**Check the send before starting.** Muting the monitor leaves the pedal send
active. The default send is −12 dB. Use headphones to avoid mic feedback.
Assign both monitor outputs or neither. The generator requires both.

The instrument chain processes the DI or pedal returns in this order.

1. **Comp** applies linked stereo compression before the amp. It starts off
   in the live rig. Drag up for a lower threshold, higher ratio, quicker
   attack and longer release. Short accents recover quickly. Sustained
   playing adds a slower release tail. The arrow shows the linked values
   and lets you fine-tune them. Your adjustments follow the knob.
   **Auto makeup**
   compensates for part of the gain reduction. **Makeup** drives the wet
   path into gentle saturation, **Blend** mixes it with the dry signal and
   **Level** adjusts the result. The 80 Hz high-pass affects detection only.
   The tuner and physical send stay upstream.
2. Amp input gain drives two independent full-width NAM instances. The bass,
   mid and treble EQ follows the model, with crossovers at 220 Hz and 2.2 kHz.
   Amp output gain follows the EQ. These controls process the signal around a
   fixed capture. Amp bypass skips the entire amp section.
3. Cabinet output gain affects the convolved signal only. Mix blends it with
   the cabinet input. A loaded IR adds 256 frames to both paths, including
   during bypass, to keep them time-aligned. Select Off to remove this delay.
   The Vintage and Modern presets start at −24 dB and −21 dB wet gain to
   compensate for their resonant peaks. Custom IRs start at 0 dB. Double-click
   a fader to restore its default or click the number to enter a value.
4. Master gain sets the recorded level. The monitor has separate gain and mute.
   Physical outputs clamp at full scale. Meters and stereo 32-bit float WAVs
   retain overloads above 0 dBFS. Recordings never overwrite existing files.

Live gain changes and bypass transitions ramp over 6 ms. A dropped-frame
warning also indicates a recording gap when recording. Match the graph,
model and IR sample rates. Custom WAVs can be mono or stereo up to two seconds.
Supported slimmable WaveNet models run at full width. Bundled models and IRs
run at 48 kHz. CPU requirements depend on the model and PipeWire quantum.

## Preset credits

The five renamed, otherwise unchanged guitar heads are **Glass, gain 2.5**,
**Ember, gain 5**, **Monolith, gain 7.5**, **Lantern, gain 5** and **Forge, gain 5** by Sean Snaider (BellyDSP),
licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
These are synthetic gray-box amp models. [Original files and manifest](https://github.com/SeanSnaider/BellyDSP/tree/6100f85509d9cb4f4e352b0f6551c9857bd09c85/content).

The four [RiffSmith rigs](https://github.com/hartmamt/riffsmith/tree/228b801ccc8b518d0a1fb53a8e63355a2fbd153f/public/nam/models)
by Matt Hartman include cabinets. Their MIT notice is in RiffSmith-LICENSE.txt.
Start with **Cab → Off** on these rigs.

**Harbor** (clean bass head), **Copper** (asymmetric drive) and **Divide**
(parallel drive with a clean low band) are original synthetic models.
[Training script](../../../../scripts/train_bass_nam.py) uses generated test
signals. Each runs independently and leaves the cabinet up to you.

[Jason Z’s pedal captures](https://github.com/pelennor2170/NAM_models/tree/944ca6718581c60cc5365586d2f378d740e181f3)
of the Tech 21 dUg DP-3X and Boss HM-2 are separate GPLv3 model files.
For a standalone build, copy the whole `community` directory including
COPYING to `assets/live_audio/community` beside the executable.
The original files omit a rate and use the NAM default of 48 kHz here.

The seven synthesized guitar and bass cabinet IRs by
[Darwin’s Cat](https://darwinscat.com/felitronics/ir) are renamed, unmodified
48 kHz samples under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

The original two 4×12 WAVs are [Jesters Brutal Pack 1.0](https://www.jester-dyne-productions.com/brutal-ir-pack/)
patch 2 and [Jesters Emerald Pack 1.0](https://www.jester-dyne-productions.com/emerald-ir-pack/)
patch 5 by Bastian Karschewski, Jester Dyne Productions, dedicated under
[CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). The upstream
Brutal file is shortened and faded. See sources.json for exact provenance and
the adjacent files for license texts.

## Noise generator

Choose **Generator → Noise** and select a white, pink or brown source.
Leave **No filter** selected for the original signal or switch to low-pass,
high-pass or band-pass. Move the cutoff or center slider, or drag across
the response plot. Higher **Q** emphasizes the cutoff or narrows the passband.
Double-click Q to return to approximately 0.707.

The response plot shows the filter alone. The waveform shows the filtered
source before monitor gain. Watch the peak when raising Q. An orange warning
indicates that the preview exceeds full scale. The waveform rescales and
marks the full-scale limits. Previewing does not require an audio device.

![Noise with resonant low-pass filtering](../../../../docs/assets/noise-filter.png)

## Tuning

Play one note at a time. The instrument tuner listens before the hardware send.
The blue trace follows detected pitch. The green trace averages pitch in cents.
Try 600 ms on a synth with vibrato, or set the window to zero to follow each
change. Click a target to lock it. The graph uses the selected A4 reference.

![Pitch history for a synthetic vibrato signal](../../../../docs/assets/live-tuner.png)

Piano mode offers adjustable stretch at A0 and C8 with a smooth quadratic
curve anchored at A4. These are manual target offsets. Individual instruments
can need a different stretch based on their measured partials.

For guided or MIDI-triggered instrument capture see the
[multisampler guide](../../../../docs/multisampler.md).

## Drum room responses

Three stereo impulse responses from [OpenAIR, AudioLab, University of York](https://www.openair.hosted.york.ac.uk/), licensed under [CC BY 4.0](CC-BY-4.0.txt). The [source WAVs](https://github.com/usein-abilev/web-audio-fx/tree/main/static/impulse-responses) and [credits](https://github.com/usein-abilev/web-audio-fx/blob/main/CREDITS.md) identify the recordings.

| Local asset | Recording | Credit |
| --- | --- | --- |
| room-wood.wav | [Wheldrake Wood](https://www.openair.hosted.york.ac.uk/?page_id=1293), S1R1_MS.wav | www.openairlib.net |
| room-wide.wav | [1st Baptist Church Nashville](https://www.openair.hosted.york.ac.uk/?page_id=406), 1st_baptist_nashville_far_wide.wav | Adam Townsell |
| room-balcony.wav | [1st Baptist Church Nashville](https://www.openair.hosted.york.ac.uk/?page_id=406), 1st_baptist_nashville_balcony.wav | Adam Townsell |

Adapted for playback at 48 kHz, 16-bit stereo. We removed 256 leading frames to compensate for convolution latency, trimmed the tails at 0.56, 1.30 and 1.88 seconds respectively, applied fades and normalized each stereo pair together.
