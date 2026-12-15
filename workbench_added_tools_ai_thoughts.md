# Workbench Tool Expansion & New Tool Ideas

Looking over the current 82-tool catalog in `crates/clip-workbench/src/tools/finder/catalog.rs` and `docs/tool-expansion.md`, the workbench has a very distinct identity: **offline, direct-manipulation, physics- and hardware-accurate instruments** (like the modal acoustic speaker interior solver, Kemp stiff-string fretboard, and Herbie numerical rewriter).

Below are concrete expansions to existing tools that match that bar, followed by new tools (starting with the two visible placeholders).

---

## 1. Expansions to Existing Tools

### Science — Elements & Formula Mass (`crates/clip-workbench/src/tools/science/chemistry.rs`)

Right now **Elements** has four layouts (Grid, Benfey, Hyde, Moran), family filtering, 7 scalar properties, and per-element P–T phase plots. High-impact additions:

- **Property Heatmap & Live Temperature/Pressure Scrubbing across the whole table**: Instead of only coloring by family, let the table color-map any continuous property (electronegativity, atomic radius, first ionization energy, density, melting/boiling point, crustal abundance, thermal/electrical conductivity, electronegativity difference from the selected element). Add a global **T / P** slider (using the existing `phase/curves.tsv` data) that turns all 118 tiles solid/liquid/gas/supercritical in real time.
- **Emission / Absorption Spectral Lines**: Render each element's visible atomic spectrum (NIST wavelengths, 380–750 nm) as a luminous bar inside the inspector (toggleable emission vs. absorption, with hoverable nm/eV readouts) — ties directly into **Optics** and **Waves**.
- **Interactive Electron Shell / Orbital Filling Diagram & Bohr/Aufbau View**: Visually animate/highlight the `1s`–`7p` / `4f`–`5f` filling boxes (highlighting anomalies like Cr, Cu, Pd) and let users step oxidation states (`Fe⁰ → Fe²⁺ → Fe³⁺`) to watch valence electrons leave and ionic radius change.
- **Nuclide / Isotope Mini-Chart & Decay Chain**: Expand the current single-flag `isotope(z)` check into a table of naturally occurring + notable radioactive isotopes (abundance %, half-life, decay mode `α`/`β⁻`/`β⁺`/EC, mass defect/binding energy) and a small decay-chain viewer (`U-238 → Pb-206`).
- **Two-Element Comparison / Alloy & Bond Predictor**: Shift-click a second element to compare properties side-by-side, compute Pauling ΔEN and ionic/covalent character, check Hume-Rothery alloy compatibility (radius ratio, crystal structure, valence), or inspect eutectic/miscibility hints.
- **Formula Mass → Stoichiometry, Equation Balancer & Solution Prep**:
  - **Chemical equation balancer** (exact rational nullspace solver for `Fe2O3 + CO -> Fe + CO2`, including redox/ionic charges) with limiting-reagent mass/mole calculator.
  - **Molarity / Dilution (`C₁V₁ = C₂V₂`) & Serial Dilution** helper right beside the grams↔moles panel.
  - **Isotopic Mass Spectrum Preview**: Given a formula (e.g. `C8H9NO2` or `CHCl3`), compute and plot the exact monoisotopic mass vs. average molar mass and the M, M+1, M+2 isotopic envelope (handy for mass spec).

### Science — Optics, Waves & Astronomy

- **Optics (`crates/clip-workbench/src/tools/science/optics.rs`)**:
  - **2D Interactive Optical Bench (Ray Tracer)**: Drag thin/thick lenses, curved mirrors, prisms (Sellmeier glass presets like BK7/SF11/fused silica), apertures, and collimated/point light sources on a canvas; show focal points, real/virtual images, spherical aberration, and chromatic dispersion.
  - **Diffraction & Airy Disk / Equivalent Focal Length**: Add diffraction-limited resolution vs. pixel pitch (showing where stopping down hurts sharpness on the chosen sensor), plus crop-factor equivalence for FoV and DoF.
- **Waves (`crates/clip-workbench/src/tools/science/waves.rs`)**:
  - **2D Ripple Tank / Phased-Array Interference**: Add 2+ draggable coherent point sources (or a linear N-element phased array with steering phase/spacing) showing constructive/destructive lobes and radiation polar pattern — bridges Acoustics, Optics, and RF.
  - **Doppler Shift & Snell's Law / Brewster / Total Internal Reflection** interactive boundary diagram.
- **Astronomy (`crates/clip-workbench/src/tools/science/astronomy.rs`)**:
  - **Interactive All-Sky / Horizon Planisphere**: Plot bright stars (Hipparcos/Yale Bright Star subset), planets (VSOP87-lite), Milky Way band, and solar/lunar tracks for the chosen lat/lon/time, plus golden hour / blue hour / astronomical twilight bands and **ISS / satellite pass prediction** from pasted TLEs.
  - **Solar Analemma & Shadow Stick**: Show sun path across solstices/equinoxes and shadow length/direction for an object of given height (useful for photography and solar panels).

### Calculator — Electronics, Difference Equations & Geometry

- **Electronics (`crates/clip-workbench/src/tools/calc_extra/electronics.rs`)**:
  - **RLC Resonance, Active Filters (Sallen-Key / Twin-T) & Op-Amp Designer**: Inverting, non-inverting, differential, instrumentation, and comparator-with-hysteresis circuits with live E24/E96 snapping, gain-bandwidth / slew-rate limits, and Bode plot.
  - **PCB & Power Sizing**: IPC-2152 trace width/current/temperature-rise, microstrip/coplanar-waveguide 50 Ω impedance, AWG wire resistance & voltage drop, and heatsink thermal resistance (`T_j = T_a + P·(R_jc + R_cs + R_sa)`).
  - **555 Timer & Buck/Boost Switching Estimator**: Drag duty cycle / frequency to solve `R1`/`R2`/`C` with live waveform, or compute inductor ripple and output capacitor sizing.
  - **Resistor Network Combiner**: Given any target resistance and an E12/E24 kit, find the closest 2-resistor series or parallel pair with % error.
- **Difference Equations & Standard Calculator**:
  - **Interactive Pole–Zero Dragging** on the Z-plane (if not already draggable) paired with **IIR/FIR C & Rust biquad/coefficient code export** and fixed-point quantization noise preview (`Q15`/`Q31`).
  - **Uncertainty**: Add **sensitivity / tornado chart** showing which input variable (`10~20`, etc.) contributes the largest share of output variance, plus correlated inputs.
- **Geometry**: Add **2D constraint/CAD sketching** (snap tangent/perpendicular/midpoint, circle-circle & line-circle intersections, convex hull / Voronoi / triangulation, SVG/DXF export).

### Hardware — HackRF, Keyboard & Webcam (`crates/clip-workbench/src/tools/hardware.rs`)

- **HackRF (`crates/clip-workbench/src/tools/hardware/radio.rs`)**:
  - **Bandplan Overlays & Frequency Bookmarks**: Shade ISM, amateur, broadcast FM, airband, marine VHF, NOAA weather, ADS-B, and GNSS allocations directly above the spectrum/waterfall so peaks are immediately identifiable.
  - **IQ Capture & One-Click Handoff**: Record bounded `.cu8`/`.cs8`/`.cf32` + SigMF metadata straight to disk or clipboard slot, opening directly in `clip-file-manager`'s existing RF/IQ/Signal viewers.
  - **Digital Decoders (RX-only)**: Broadcast **FM RDS** (station name/radio text), **NOAA/APT** or **POCSAG/FLEX** / **ADS-B (1090 MHz)** live aircraft list, **OOK/FSK 433/315 MHz** weather-sensor/keyfob burst inspector, and a **channel scanner / peak logger** across saved frequencies.
  - **SWR / Link Budget / Antenna Length** quick strip synced to the tuned frequency.
- **Keyboard Tester**:
  - **Polling Rate (Hz), Latency Jitter & Key-Chatter / Double-Click Detector**: Measure inter-event intervals to catch failing switches (<30 ms bounce), plus **NKRO ghosting diagnostics** and ISO/JIS/65%/split layout presets.
- **Webcam**:
  - **V4L2 Live Controls** (exposure, white balance, gain, focus, autofocus toggle), **focus-peaking / zebra overexposure / framing guides** overlay, and **QR/barcode live scan** (reusing `clip-studios`'s barcode engine) or **timelapse / burst capture**.

### Audio — Live Rig, Fretboard, Tuner, Spectrum & Multisampler

- **Fretboard**:
  - **Chord Voicing Finder & CAGED / Scale-Position Filter**: Given a chord symbol (or clicked notes), generate playable ergonomic voicings ranked by fret span/stretch across *any* custom/alternate tuning and string count.
  - **Intonation & Fret-Buzz / Action Estimator**: Compute saddle compensation offsets from string stiffness/gauge and relief/action clearance.
  - **Export to Multisampler / MIDI / Tab**: Send a strummed/arpeggiated chord or pickup-modeled sample directly into the **Multisampler** or clipboard slot as WAV/MIDI/ASCII tab.
- **Spectrum & Generator**:
  - **Acoustic Transfer Function / Room Impulse Measurement (Sine Sweep → IR)**: Play a log sine sweep through **Generator** while recording through **Live rig**, deconvolve into an **impulse response**, plot room frequency response, **RT60 / waterfall decay (CSD)**, and export the deconvolved IR WAV (which can even load right back into Live rig / Fretboard cab IR!).
  - **THD / SINAD & Intermodulation Distortion (IMD)** readout when Generator is driving a pure tone into Live rig (turns the workbench into an audio-interface/pedal bench analyzer).
- **Tuner**:
  - **Historical & Just Intonation Temperaments** (Pythagorean, Meantone, Well-Tempered, custom Scala `.scl` import) for comparing pure vs. equal-tempered intervals.

### Art, Networking, Developer, Data, Language & Time

- **Art — Color Lab / Palette Maker / Typography**:
  - **OKLCH / CAM16 / Kubelka–Munk pigment mixing** comparison, **CSS/Tailwind/design-token scale generator** (50–950 ramps with locked APCA/WCAG contrast pairs), and **Variable Font Axes** live sliders + OpenType feature toggles (`liga`, `ss01`–`ss20`, `tnum`, `smcp`) in Typography.
- **Networking — HTTP / TLS / DNS / Latency**:
  - **DNS Propagation & DNSSEC Chain Visualizer** (trace root → TLD → authoritative, decode SPF/DMARC/DKIM TXT records), **TCP/TLS/TTFB waterfall timing breakdown** in HTTP (plus `curl` import/export and WebSocket/SSE live stream tab), and **MTR-style continuous traceroute** beside Ping/Latency.
- **Developer — Regex / Structured Data / SQLite / Systemd**:
  - **Regex**: Add **railroad/NFA syntax diagram**, step-by-step backtracking/catastrophic-backtracking hotspot warning, and Rust/PCRE/JS flavor toggles.
  - **Structured data**: Add **JSONPath / JQ-lite / XPath live query** and **JSON Schema** validation/generation.
  - **SQLite**: Add **EXPLAIN QUERY PLAN visualizer**, schema ER diagram preview, and drag-and-drop `.sqlite`/`.parquet`/`.csv` import with export back to Data tab.
- **Data (`crates/clip-workbench/src/tools/data.rs`)**:
  - **Non-linear Curve Fits** (exponential, logarithmic, power-law, logistic, Gaussian/Lorentzian peaks, arbitrary user expression via calculator parser) with confidence bands and **FFT / Savitzky–Golay smoothing** for time-series columns.
  - **Hypothesis Testing** (t-test, Mann–Whitney U, chi-square, ANOVA, p-value + effect size) and **PCA / k-means clustering** projection on scatter plots.
- **Language — Character Lookup / Scansion / Word Lookup**:
  - **Confusables / Homoglyph Security Inspector** (Unicode UTS #39 — flag mixed-script spoofing and invisible/bidi control chars), **IPA articulatory vowel chart + formant audio preview** (click a vowel on the IPA trapezoid to hear it synthesized), and **Phonetic/Meter-Constrained Word Finder** (e.g. "2-syllable trochee rhyming with X").
- **Time**:
  - **Cron / Systemd `OnCalendar` ↔ Human Calendar Visual Overlay** (plot upcoming fire times directly onto the 3-month calendar) and **RRule (iCalendar recurrence)** explorer.

---

## 2. New Tools to Add

### First: The Two Existing Planned Placeholders

1. **Art → Textures (Procedural Texture & Material Lab)**
   - Node- or layer-based offline generator for **seamless tileable** textures (Perlin/Simplex, Worley/Voronoi cellular, fBm, domain warping, reaction-diffusion / Gray–Scott, Truchet/brick/weave patterns).
   - Live **2×2 tiling seam check** and **PBR map derivation** (height → normal map, roughness, ambient occlusion) previewed on an orbitable sphere/cube, exporting seamless PNGs directly to clipboard/file.
2. **Networking → Wi-Fi (Wireless Site & Channel Analyzer)**
   - Linux `nl80211` / `iw` / NetworkManager read-only scanner showing **2.4 / 5 / 6 GHz channel occupancy plots** (overlapping 20/40/80/160 MHz channel widths drawn as spectral domes), RSSI time-series chart per BSSID, link PHY rate / MCS / channel width / security suite (WPA2/WPA3/PMF), and roaming/signal-drop history.

### High-Value New Instruments by Category

#### Hardware

- **Gamepad / Joystick & HID Tester**: Visualize analog stick deadzones, circularity error %, trigger linearity curves, button/hat matrix, polling rate, and **rumble/haptics test** via `evdev` (fits right next to Keyboard tester).
- **Serial / UART / USB Device Monitor**: Discover `/dev/ttyUSB*`/`/dev/ttyACM*`, live baud-rate terminal with hex/ASCII/line-plot modes (Arduino-style **serial plotter** for CSV telemetry lines!), DTR/RTS toggles, and USB descriptor tree (VID/PID, endpoints, power draw).
- **Display & Monitor Calibrator**: Full-screen/windowed test patterns — dead-pixel sweep, grayscale/gamma 2.2 ramp, banding/bit-depth test, UFO-style **refresh-rate & frame-pacing / VRR stutter test**, subpixel layout check, and EDID/color-primaries readout.
- **Thermal / Power / Sensor Live Scope**: Plot live Linux `hwmon` / RAPL / battery / GPU / CPU frequency & wattage curves with idle-vs-load delta capture (reusing `little-clip-core` / `clip-file-manager` passive sysfs readers).

#### Science & Engineering

- **Materials & Mechanical Engineering Reference (Beam, Fastener & 3D-Print/Shop)**:
  - Interactive **2D Beam Bending & Deflection** solver (drag point/distributed loads & supports → live shear, bending moment, and deflected shape diagrams using real material Young's modulus presets).
  - **Thread, Tap-Drill, Bolt Torque & Fit/Tolerance (ISO 286 H7/g6)** calculator + **Gear / Pulley / Belt Ratio** interactive meshing animation (pairs naturally with Speaker box woodworking/fabrication).
- **Thermodynamics & Fluid / Psychrometrics**:
  - Interactive **Psychrometric Chart** (drag temp + RH → dew point, wet-bulb, enthalpy, condensation risk) + **Ideal/Real Gas, Steam & Pipe Pressure-Drop (Darcy–Weisbach)** calculator.
- **Orbital Mechanics & Delta-V Planner**:
  - Interactive 2D Hohmann / bi-elliptic transfer orbit visualizer (drag apoapsis/periapsis, show period, orbital velocity, escape velocity, and Δv budget across Solar System bodies).

#### Audio

- **Room Modes & Acoustic Treatment Calculator**:
  - Enter room L × W × H → plot axial/tangential/oblique standing waves (Bolt area check, Bonello criteria), visualize 3D pressure nodes/antinodes for each mode, and estimate bass-trap / Schroeder diffuser depth (natural sibling to **Speaker box** and **Spectrum**).
- **Synth / Wavetable & Envelope Sandbox**:
  - Compact patchable playground (oscillator + wavetable draw/FFT harmonics + filter + ADSR + FM/AM) synced to the live **Spectrum** and **MIDI** input — great for testing audio ideas or exporting single-cycle wavetables to **Multisampler**.

#### Calculator / Math

- **Linear Algebra & 2D/3D Transform Playground**:
  - Enter a 2×2 / 3×3 / 4×4 matrix or quaternion / Euler angles → inspect determinant, rank, eigenvalues/eigenvectors, SVD, condition number, and **drag basis vectors on a live grid/cube** to watch the transformation, gimbal lock, or SLERP happen visually.
- **Graph Theory & Finite-State Machine Sandbox**:
  - Draw nodes/edges on canvas → interactively step Dijkstra/A*, minimum spanning tree, max-flow/min-cut, topological sort, strongly connected components, or minimize a DFA/NFA, with Graphviz/Mermaid export.

#### Developer

- **JWT / PASETO / CBOR / Protobuf / ASN.1 Wire Decoder**:
  - Paste raw hex/Base64/binary from clipboard → auto-detect and decode schema-less Protobuf wire fields, CBOR, MessagePack, DER/PEM ASN.1, or JWT headers/claims with expiry countdown and signature verification (natural companion to **Encode**, **TLS**, and **Bit math**).
- **Binary Struct & File-Header Layout Inspector**:
  - Define a quick C/Rust-like struct layout (bitfields, endianness, alignment/padding) and paste hex bytes (or clipboard binary) to see live field offsets, alignment waste, and decoded values.
- **Diff / Patch & CRDT/Merge Scratchpad**:
  - Quick two-pane inline text/JSON/semantic diff directly inside the workbench popup (without opening the full file-manager diff studio) for comparing clipboard Left Hand vs. Right Hand instantaneously.

#### Cross-Tool Synergy (Workbench-Wide)

- **Clipboard Slot Piping**: Right now `view::hand_text(slots)` feeds text into a few tools, and Science constants can jump into Standard Calculator. Extending that into a lightweight **"Send to tool →"** menu (e.g., `HackRF IQ → File Manager IQ Viewer`, `Live rig IR → Fretboard Cab`, `Data Table ↔ SQLite`, `Elements formula → Uncertainty/Calculator`, `Palette Maker → Art Gradients / Pixel Art`, `Speaker box SVG → Left Hand`) would make the 80+ tools feel like one cohesive bench rather than isolated tabs.

If any of these jump out — e.g. expanding **Elements/Chemistry**, building out the **Textures** or **Wi-Fi** placeholders, or adding a new Hardware/Science instrument — we can spec it out in detail.
