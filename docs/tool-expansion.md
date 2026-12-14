# Workbench expansion tracker

Each row tracks implementation, checks, and visual review separately. A dash means pending. “Check” requires an automated or interactive behavior check. “UI” requires inspecting a running screen. Hardware and third-party runtime checks are listed separately below.

| Area | Tool and acceptance criteria | Implementation | Check | UI |
|---|---|---|---|---|
| Navigation | F1–F12, keyboard and pointer navigation, compact layout | In progress | — | — |
| Navigation | Ctrl+K tool finder and clipboard suggestions | In progress | — | — |
| Calculators | Electronics, markings and references | In progress | — | — |
| Calculators | Uncertainty ranges and distributions | In progress | — | — |
| Calculators | Programmer math | In progress | — | — |
| Calculators | Local Herbie | In progress | — | — |
| Calculators | Interactive geometry | In progress | — | — |
| Calculators | Audit standard conversion support and precision details | In progress | — | — |
| Language | Readability, frequency and repeats | — | — | — |
| Language | Word finder, anagrams and wildcards | — | — | — |
| Language | Phonetics, stress and sound matches | — | — | — |
| Language | Prosodic scansion | — | — | — |
| Language | Unicode and normalization | — | — | — |
| Language | Semantic word explorer | — | — | — |
| Language | Writing checks | — | — | — |
| Language | Offline translation and model footprint | — | — | — |
| Art | Color lab, light and paint, contrast, harmony | — | — | — |
| Art | Color vision simulation | — | — | — |
| Art | Gradient stops, interpolation, dithering, export | — | — | — |
| Art | Image comparison, zoom and differences | — | — | — |
| Art | Composition guides and overlay | — | — | — |
| Art | Pixel art, sheets and tiles | — | — | — |
| Art | Typography and glyph coverage | — | — | — |
| Art | Lighting reference and IC-Light feasibility | — | — | — |
| Art | Procedural textures (visible TODO) | — | — | — |
| Networking | HTTP client | — | — | — |
| Networking | Certificate viewer | — | — | — |
| Networking | URL inspector | — | — | — |
| Networking | Service discovery | — | — | — |
| Networking | Event history | — | — | — |
| Networking | Wi-Fi (visible TODO) | — | — | — |
| Developer | Regex and replacements | — | — | — |
| Developer | Structured data and validation | — | — | — |
| Developer | Encoding and decoding | — | — | — |
| Developer | File and text hashes | — | — | — |
| Developer | Timestamp inspector | — | — | — |
| Developer | UUID inspect and create | — | — | — |
| Developer | Systemd service and timer generator | — | — | — |
| Developer | Local SQLite scratchpad | — | — | — |
| Developer | Synthetic data | — | — | — |
| Audio | Named channel configuration and routing | In progress | — | — |
| Audio | Stereo mic recording and gain match | In progress | — | — |
| Audio | Pre-effects tuner, instrument and voice | In progress | — | — |
| Audio | Mono send, stereo return | In progress | — | — |
| Audio | Stereo NAM and IR, format and license verification | In progress | — | — |
| Audio | Spectrum and spectrogram | In progress | — | — |
| Audio | Generator | In progress | — | — |
| Audio | Music and tempo | In progress | — | — |
| Audio | Loudness and stereo analysis | In progress | — | — |
| Audio | MIDI ports, voice, CC, NRPN, RPN, MPE, clock and SysEx | In progress | — | — |
| Time | Calendar, durations and business days | — | — | — |
| Time | World clocks and meeting planner | — | — | — |
| Time | Timers, stopwatches and Pomodoro | — | — | — |
| Time | Task tracking | — | — | — |
| Time | Frame rates and timecode | — | — | — |
| Science | Elements and periodic table | In progress | — | — |
| Science | Molecular mass | In progress | — | — |
| Science | Constants handoff | In progress | — | — |
| Science | Waves, physics conversions, loudspeaker boxes | In progress | — | — |
| Science | Optics, distortion and dispersion | In progress | — | — |
| Science | Astronomy events and eclipses | In progress | — | — |
| Data | Clipboard and delimited input, column inspection and filtering | — | — | — |
| Data | Statistics and regression | — | — | — |
| Data | Scatter, line and bar plots | — | — | — |
| Data | Histogram and box plot | — | — | — |
| Data | Heatmap and correlation matrix | — | — | — |
| Data | Curve fitting | — | — | — |
| Distribution | Prosodic and GPL compatibility review | In progress | — | — |
| Distribution | External tools, optional models and offline setup | In progress | — | — |

## Verification notes

- Keep the Wi-Fi and procedural texture tabs visible as requested. No standalone magnifier or cron generator.
- Use test sources for routing and MIDI. Physical mic gain, instrument sends and returns, and device-specific controllers require separate validation.
- Do not bundle third-party weights or recordings without confirmed redistribution terms. Workspace licensing remains unchanged during review.
