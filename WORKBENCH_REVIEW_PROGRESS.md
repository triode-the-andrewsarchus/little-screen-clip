# Workbench review follow-up

Numbers refer to the [December 16 review](Dec_16_26_Workbench_Tools_Review.md). The six sections contain 127 findings. Items stay open until the fix and its checks are recorded below.

| Section | Open findings |
| --- | --- |
| 1. Host and shared widgets | 1–16 |
| 2. Science and optics | 5–21, 23–30 |
| 3. Speakers and audio | 1–6, 8–16 |
| 4. Art and calculators | 1–10, 13–19 |
| 5. Network, developer and hardware | 1–24 |
| 6. Time, language and data | 1–22 |

## Checks

- 2.1–4, 2.22, 3.7, 4.11–12. Guarded the engineering prefix range, flipped image boundaries, Doppler velocity limits, grating dispersion, matched-index Fresnel transmission, null PipeWire callback position, CAD drag invalidation and fit margins. Release tools tests passed (550 passed, 9 ignored). Regression tests cover extreme units, plate edges, grating classification, grazing transmission and small-canvas fit. The null callback and drag invalidation guards were inspected in code.
