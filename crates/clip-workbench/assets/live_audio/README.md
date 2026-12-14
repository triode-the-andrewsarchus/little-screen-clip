# Live audio

Linux builds use libpipewire-0.3 (0.3.52 or newer), discovered with pkg-config.
Install the PipeWire development headers before building. No server or interface
is opened until **Scan ports** or **Start**. Stop the rig before repatching.
Leaving the audio category stops audio and finalizes a pending WAV.

Choose the exact PipeWire port aliases under **Live rig**, then use **Save routing
in config.toml** to copy a section. Omit unused keys. Example for a fictional
multichannel interface:

```toml
[workbench.live_audio]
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

Check the hardware send before starting **Pedal loop**. The monitor mute does
not mute the dry send. Use headphones to avoid microphone feedback. Recordings
are pre-monitor, stereo 32-bit float WAVs with no overwrite. Automatic matching
trims only the louder mic by up to 12 dB. A meter overflow warning also indicates
a recording gap. The graph and both processors must run at the selected rate.
Custom WAVs can be mono or stereo, up to 2 seconds. The partitioned convolver
adds 256 frames. NAM uses two independent full-width nam-rs instances, including
supported slimmable WaveNet models. Bundled models and IRs run at 48 kHz.
CPU requirements depend on the selected model and PipeWire quantum.

## Preset credits

The three renamed, otherwise unchanged NAM files are **Glass, gain 2.5**,
**Ember, gain 5** and **Monolith, gain 7.5** by Sean Snaider (BellyDSP),
licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
These are synthetic gray-box amp models. [Original files and manifest](https://github.com/SeanSnaider/BellyDSP/tree/6100f85509d9cb4f4e352b0f6551c9857bd09c85/content).

The two renamed WAVs are [Jesters Brutal Pack 1.0](https://www.jester-dyne-productions.com/brutal-ir-pack/)
patch 2 and [Jesters Emerald Pack 1.0](https://www.jester-dyne-productions.com/emerald-ir-pack/)
patch 5 by Bastian Karschewski, Jester Dyne Productions, dedicated under
[CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). The upstream
Brutal file is shortened and faded. See sources.json for exact provenance and
the adjacent files for both license texts.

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
