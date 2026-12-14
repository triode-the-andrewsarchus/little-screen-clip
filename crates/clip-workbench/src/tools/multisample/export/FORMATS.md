# Multisampler export

Choose an existing ordinary directory and an unused instrument name. Each export
creates one folder. All output is streamed into a private sibling folder and
published by one descriptor-relative, no-replace rename. Cancellation or failure
before publication removes the staged files. An existing pack is never updated.
Moving a preset with external WAVs requires moving the entire folder.

## Mapping

Only recorded takes are exported. The nearest recorded root owns each key
within the selected keyboard range. Within a root the nearest recorded layer
owns each velocity from 1 through 127. Midpoint ties go to the lower note or
velocity. A missing layer therefore widens the range of an existing recording.
Duplicate note/velocity pairs are rejected.

Sample positions refer to stereo frames. Trimming is physical and the remaining
loop is relative to the trimmed recording. The exporter never normalizes takes
independently. Values outside ±1 clip at the signed PCM limits and non-finite
audio in the retained range rejects the pack. Original sample rates are kept.
Where a release envelope is supported, the requested duration follows the
post-loop tail, bounded to 0.25–30 seconds. Actual release behavior depends on
the sampler.

## Files

- **WAV** writes stereo 24-bit PCM. Each filename records the MIDI root and
  measured velocity, for example `n060-v096.wav`. The RIFF `smpl` chunk carries
  the root and an optional forward loop, with an inclusive final frame. An
  `inst` chunk after the audio carries the key and velocity ranges. Readers
  that ignore instrument chunks can still read the audio.
- **SFZ** writes a text instrument alongside those WAVs. Regions explicitly
  select the pitch center, key and velocity limits and, when present, a
  sustain loop ending at the last repeated frame.
- **Decent Sampler** writes a `.dspreset` referencing the same relative WAV
  names. Sample-level loops have inclusive ends. Version 1.36.1 or later
  supports leaving the loop on release via `loopDuringRelease="false"`.
- **SoundFont 2** writes one self-contained `.sf2`, bank 0, program 0.
  Stereo recordings use paired, reciprocally linked 16-bit samples panned
  fully left and right. Each channel has 46 silent guard frames. Sustain
  loops end at the first frame after the repeat. RIFF and generator index
  limits apply. Header names are reduced to at most 19 ASCII characters.
  For older hardware use 400–50,000 Hz, at least 48 sample frames, at least
  32 loop frames and eight frames on either side. Shorter edits and higher
  sample rates are preserved but may be unsupported on such devices.
- **Bitwig** writes a self-contained `.multisample` ZIP containing
  `multisample.xml` and uncompressed 24-bit WAVs for streaming. Stop positions
  are exclusive. This format specifies loop points but leaves envelope and
  key-release handling to the host sampler.
- **All formats** writes every instrument with one shared set of external WAVs.
  The two self-contained banks also embed their own audio.

## References and dependencies

The serializers are original implementations based on the
[SoundFont technical specification](https://www.polyphone.io/doc/files/sf_specifications_v2.04.pdf),
[SFZ opcode reference](https://sfzformat.com/opcodes/loopmode/),
[Decent Sampler developer guide](https://decentsampler-developers-guide.readthedocs.io/en/latest/the-groups-element.html),
[Bitwig multisample schema](https://github.com/bitwig/multisample) and
[RIFF sampler chunk notes](https://lua.uvi.net/_sample_metadata.html).
No vendor code, schema files, templates, third-party samples or player binaries
are bundled by this module. Export embeds the selected recordings and does not
assign them a license.

ZIP writing uses the workspace's `zip` 9.8 crate (MIT), XML escaping uses
`quick-xml` (MIT), and directory operations use the core file guards, `rustix`
and `uuid` (both available under MIT or Apache-2.0). WAV reader tests use
`hound` (Apache-2.0). FluidSynth and xmllint were used as independent local
checks, with no runtime dependency.
