# Workbench expansion tracker

See the [science and calculator expansion](science-calculator-expansion-user.md) for the chemistry, optics, waves, astronomy, circuit, filter, uncertainty and CAD tools.

See the [page-by-page interaction review](workbench-ui-review-dev.md) for follow-up on the initial interfaces.

Each row tracks implementation, checks, and visual review separately. “Passed” covers automated or interactive checks. “Synthetic” uses test audio, simulated devices or generated events. “Reviewed” refers to the running UI. Hardware and third-party runtime checks are listed separately below.

| Area | Tool and acceptance criteria | Implementation | Check | UI |
|---|---|---|---|---|
| Navigation | F1–F15, keyboard and pointer navigation, compact layout | Implemented | Passed | Reviewed |
| Navigation | Ctrl+K tool finder and clipboard suggestions | Implemented | Passed | Reviewed |
| Calculators | [Electronics](workbench-instruments-user.md#electronics), part markings, formula wheel, LED curves and references | Implemented | Passed | Reviewed |
| Calculators | [Uncertainty](workbench-instruments-user.md#uncertainty-and-expression-entry), distributions and syntax guide | Implemented | Passed | Reviewed |
| Calculators | Programmer math | Implemented | Passed | Reviewed |
| Calculators | Local Herbie | Implemented | Passed | Reviewed |
| Calculators | Interactive geometry | Implemented | Passed | Reviewed |
| Calculators | Audit standard conversion support and precision details | Implemented | Passed | Reviewed |
| Language | Readability, frequency and repeats | Implemented | Passed | Reviewed |
| Language | Word finder, anagrams and wildcards | Implemented | Passed | Reviewed |
| Language | Pronunciation and homophones in Word lookup | Implemented | Passed | Reviewed |
| Language | Prosodic scansion | Implemented | Passed | Reviewed |
| Language | Unicode and normalization | Implemented | Passed | Reviewed |
| Language | Semantic relationships in Word lookup | Implemented | Passed | Reviewed |
| Language | Writing checks | Implemented | Passed | Reviewed |
| Language | Offline translation and model footprint | Implemented | Passed | Reviewed |
| Art | Color lab, light and paint, contrast, harmony | Implemented | Passed | Reviewed |
| Art | Color vision simulation | Implemented | Passed | Reviewed |
| Art | Gradient stops, interpolation, dithering, export | Implemented | Passed | Reviewed |
| Art | Image comparison, zoom and differences | Implemented | Passed | Reviewed |
| Art | Composition guides and overlay | Implemented | Passed | Reviewed |
| Art | Pixel art, sheets and tiles | Implemented | Passed | Reviewed |
| Art | Typography and glyph coverage | Implemented | Passed | Reviewed |
| Art | Shading reference and local IC-Light relighting | Implemented | Passed | Reviewed |
| Art | Procedural textures (visible TODO) | Placeholder | Deferred | Reviewed |
| Networking | HTTP client | Implemented | Passed | Reviewed |
| Networking | Certificate viewer | Implemented | Passed | Reviewed |
| Networking | URL inspector | Implemented | Passed | Reviewed |
| Networking | Service discovery | Implemented | Passed | Reviewed |
| Networking | Event history | Implemented | Passed | Reviewed |
| Networking | Wi-Fi (visible TODO) | Placeholder | Deferred | Reviewed |
| Developer | Regex and replacements | Implemented | Passed | Reviewed |
| Developer | Structured data and validation | Implemented | Passed | Reviewed |
| Developer | Encoding and decoding | Implemented | Passed | Reviewed |
| Developer | File and text hashes | Implemented | Passed | Reviewed |
| Developer | Timestamp conversion, live pacing and freeze | Implemented | Passed | Reviewed |
| Developer | UUID inspect and create | Implemented | Passed | Reviewed |
| Developer | Systemd service and timer generator | Implemented | Passed | Reviewed |
| Developer | Local SQLite scratchpad | Implemented | Passed | Reviewed |
| Developer | Typed sample records, seeded values, CSV, TSV, JSON and SQL | Implemented | Passed | Reviewed |
| Audio | [Live rig](../crates/clip-workbench/assets/live_audio/README.md), signal flow, stage meters, linked return gains, feedback guard and three-second mic balancing | Implemented | Synthetic | Reviewed |
| Audio | Stereo mic recording and gain match | Implemented | Synthetic | Reviewed |
| Audio | Pre-effects tuner, instrument and voice | Implemented | Synthetic | Reviewed |
| Audio | Optional mono send, mono or stereo return and bypass | Implemented | Synthetic | Reviewed |
| Audio | Stereo NAM, post-amp EQ, IR mix, bypass and preset licenses | Implemented | Synthetic | Reviewed |
| Audio | [Spectrum and waterfall](workbench-instruments-user.md#spectrum) with independent FFTs | Implemented | Synthetic | Reviewed |
| Audio | [Generator](workbench-instruments-user.md#live-rig-and-noise), filtered noise and Q | Implemented | Synthetic | Reviewed |
| Audio | [Fretboard](workbench-instruments-user.md#fretboard), tuning, tension and pickup simulation | Implemented | Passed | Reviewed |
| Audio | Music and tempo | Implemented | Synthetic | Reviewed |
| Audio | Loudness and stereo analysis | Implemented | Synthetic | Reviewed |
| Audio | Compact MIDI graphs, chord names, controller meters, per-input MPE, CC, NRPN, RPN, clock and SysEx | Implemented | Synthetic | Reviewed |
| Audio | Vibrato averaging, pitch history and piano stretch | Implemented | Synthetic | Reviewed |
| Audio | [Multisampler](multisampler-user.md) guided and MIDI capture, note-off and batch resume | Implemented | Synthetic | Reviewed |
| Audio | Trained denoising, onset, silence and loop detection | Implemented | Synthetic | Reviewed |
| Audio | Retakes, waveform markers, undo, crossfade and close guard | Implemented | Synthetic | Reviewed |
| Audio | WAV, SoundFont 2, SFZ, Bitwig and Decent Sampler export | Implemented | Synthetic | Reviewed |
| Time | Three-month calendar, drag selection, durations and business days | Implemented | Passed | Reviewed |
| Time | World clocks and meeting planner | Implemented | Passed | Reviewed |
| Time | Background countdowns with desktop alerts, stopwatches and Pomodoro | Implemented | Passed | Reviewed |
| Time | Task tracking | Implemented | Passed | Reviewed |
| Time | Frame rates and timecode | Implemented | Passed | Reviewed |
| Science | [Elements](workbench-instruments-user.md#elements) in four interactive arrangements and [pressure–temperature plots](../crates/clip-workbench/src/tools/science/chemistry/phase/SOURCES.md) | Implemented | Passed | Reviewed |
| Science | Molecular mass with hydrate dot conversion | Implemented | Passed | Reviewed |
| Science | Constants handoff | Implemented | Passed | Reviewed |
| Science | Waves, physics conversions, [multi-woofer cabinets](workbench-instruments-user.md#speaker-box) with braces, opposed pairs, four profiles and fabrication drawings | Implemented | Passed | Reviewed |
| Science | [Optics](workbench-instruments-user.md#optics), photo distortion, fold clipping and PNG export | Implemented | Passed | Reviewed |
| Science | Astronomy events and eclipses | Implemented | Passed | Reviewed |
| Data | Clipboard and delimited input, column inspection and filtering | Implemented | Passed | Reviewed |
| Data | Statistics and regression | Implemented | Passed | Reviewed |
| Data | Scatter, line and bar plots | Implemented | Passed | Reviewed |
| Data | Histogram and box plot | Implemented | Passed | Reviewed |
| Data | Heatmap and correlation matrix | Implemented | Passed | Reviewed |
| Data | Curve fitting | Implemented | Passed | Reviewed |
| Hardware | Physical keyboard layout and simultaneous key testing | Implemented | Synthetic | Reviewed |
| Hardware | Webcam discovery, preview and still capture | Implemented | Real enumeration, synthetic pictures | Reviewed |
| Hardware | Harness Maker, part reference, WireViz design, cut lists, materials and manual test plans | Implemented | Synthetic | Reviewed |
| Maps | [Globe and solar system](Workbench/maps-user.md) without a file | Implemented | Private desktop and GL tests | Reviewed |
| Radio | [Antenna coverage and point-to-point links](Workbench/radio-user.md) | Implemented | Synthetic terrain and CPU/GPU comparison | Reviewed |
| Radio | HackRF RX, click tuning, spectrum, waterfall and six demodulators | Implemented | Live RF and synthetic IQ | Reviewed |
| Distribution | Prosodic and GPL compatibility review | Documented | Reviewed | — |
| Distribution | External tools, optional models and offline setup | Documented | Reviewed | — |

## Verification notes

- Keep the Wi-Fi and procedural texture tabs visible as requested. No standalone magnifier or cron generator.
- Use test sources for routing and MIDI. Physical mic gain, instrument sends and returns, and device-specific controllers require separate validation.
- Do not bundle third-party weights or recordings without confirmed redistribution terms. Workspace licensing remains unchanged during review.

- Native audio uses PipeWire 0.3.52 or newer. An isolated null graph passed 19,456 stereo frames. No physical send or recording has been enabled. See [routing and model credits](../crates/clip-workbench/assets/live_audio/README.md).
- The optional local Herbie 2.3 and Racket installation used about 942 MiB here. Three numerical examples ran successfully.
- [Language tools](../crates/clip-workbench/src/tools/language_extra/README.md) describe the optional Prosodic environment and 22 offline translation directions between English and 11 other languages. [Distribution notes](workbench-distribution-dev.md) cover the unresolved package license.
- [Science sources](../crates/clip-workbench/src/tools/science/SOURCES.md) explain the limits of optics, eclipse and enclosure models. The [lighting guide](art-user.md#lighting) covers the local IC-Light installation, image comparison and full-size export. Models stay outside the release bundle.
- A separate PipeWire graph exercised stereo capture and MIDI timing. FluidSynth rendered a looped SoundFont through release. Other sampler formats received file and mapping checks. Listening tests with physical instruments and third-party sampler hosts remain open.
- [Analysis results](../crates/clip-workbench/src/tools/multisample/analysis/README.md) cover generated noise and synthetic notes. The piano curve is manually adjustable. Real pianos need instrument-specific evaluation.
