# Science and calculator tools

This guide covers the first [three sections of the tool suggestions](../workbench_added_tools_ai_thoughts.md). Use **Ctrl+K** to find the parent tool by topic. All calculations and reference lookups run locally.

## Science

| Tool | Where to start |
| --- | --- |
| Elements | Choose **Color by** in any of the four layouts. **Phase** exposes global temperature and pressure controls. You can also drag the selected element’s phase diagram. Gray marks unavailable data. |
| Elements → Spectra | Toggle emission or absorption. Inspect an individual line for its wavelength and photon energy. The offline selection has 4,520 NIST lines across 98 elements. |
| Elements → Shells | Step the charge and compare the shell population with the orbital boxes. Amber marks exceptions to simple filling order. Blue marks changes with charge. Ionic radius depends on coordination and spin. |
| Elements → Isotopes | Inspect 3,557 ground states, natural abundance, half-life, mass defect and binding energy. Follow the principal supported decay path. Minor branches and excited states are omitted. |
| Elements → Compare | Hover a second tile to preview, then Shift-click to pin. Compare bond character, metal size mismatch, lattice and oxidation states. Selected pairs include miscibility or eutectic notes. |
| Formula mass → Formula & solutions | Type a neutral formula. A period works for a hydrate dot. Compute mass or molarity, dilute stock or plan serial transfers. Hover an isotope cluster for its weighted centroid. |
| Formula mass → Balance equation | Try `Fe2O3 + CO -> Fe + CO2`. Enter available grams or moles to identify the limiting reagent, consumption and theoretical yield. |
| Optics | **Optical bench** traces rays from a parallel or point source through lenses, prisms, mirrors and stops. **Diffraction** compares the Airy pattern with pixel pitch, sensor contrast and full-frame equivalence. |
| Waves | Drag coherent sources in **Ripple tank** or steer a linear array and inspect its radiation pattern. **Doppler** and **Refraction** explore moving sources, Snell’s law, Brewster’s angle and total internal reflection. |
| Astronomy | Explore **Sky map**, **Sun & shadow** and **Satellite passes**. Drag the daylight strip, select a star, or paste a recent two-line element set for geometric passes. |

The balancer solves the atom and charge conservation equations with exact rational arithmetic for up to 24 species. Use `Fe^3+`, `SO4^2-` or `e-`. Include all participating species yourself. The solver reports ambiguous reactions and impossible balances. It cannot establish chemical feasibility. The yield assumes complete conversion and neutral atomic masses.

The isotope preview uses the most abundant isotope of each element for M. The peaks group isotopologues by **nominal** mass offset and use natural fractions. The graph reports probabilities, including negative offsets where applicable. It excludes adducts and instrument response. The calculation is bounded to 10,000 atoms with a limit on intermediate cluster counts.

See the [element data and model notes](../crates/clip-workbench/src/tools/science/SOURCES.md) and the [optics, waves and sky guide](optics-waves-astronomy.md) for sources, licenses and approximation limits.

## Calculators

| Tool | Where to start |
| --- | --- |
| Electronics → Filters & amplifiers | Compare RLC, Sallen–Key, Twin-T and amplifier topologies with ideal, E24 or E96 component values. Drag a frequency probe across magnitude and phase. |
| Electronics → PCB & power | Estimate trace heating, transmission-line impedance, wire losses and heatsink requirements. The IPC-2152 estimate assumes an isolated external trace. |
| Electronics → 555 & converters | Set the target frequency and duty cycle for an astable timer or estimate ripple and component values for buck and boost converters. |
| Electronics → Resistor pairs | Enter a target, choose a series and set the available part range. Compare signed error and tolerance bands. |
| Geometry → CAD sketch | Draw points, lines and circles. Snap to dependent geometry, apply constraints, inspect hulls, Voronoi cells and Delaunay edges, then save SVG or DXF. |
| Difference equations → Filter designer | Drag a pole × or zero ○, then open **DSP code** for C or Rust. Select Q15 or Q31 for the error trace. |
| Uncertainty | Pair ranges and set their correlation. Compare the ranked variance shares beside the histogram. |

See [Circuit design and CAD sketching](calculator-design.md) for component conventions, model assumptions and editing shortcuts.

### Filter implementation

When roots overlap, select the stage before dragging. Complex roots move in conjugate pairs. Drop the pair onto the real axis and drag again to separate them. Editing a zero preserves the section’s leading numerator coefficient. The stability constraint applies to poles unless negative damping is enabled. Retuning the design restores the preset response.

**DSP code** exports linear biquad cascades and windowed FIR filters. Keep a zero-initialized state array per channel. Biquads store `b0 b1 b2 a1 a2` and subtract feedback. The fixed-point versions scale the coefficients by a shared power of two to fit, undo that scale before each section output and round and saturate to the sample format. Q31 C requires a compiler with `__int128` support.

The test signal is 2,048 reproducible white-noise samples at the selected peak. The error trace compares floating point with quantized input, coefficients and section outputs. It includes clipping. Check the saturation count and pole stability before relying on the signal-to-error ratio. Nonlinear drive and distortion are excluded.

### Uncertainty

Each occurrence of `10~20` represents a normal input centered at 15 with a standard deviation of 2.5. The values can fall outside that range. Correlation is pairwise Pearson correlation. Unspecified pairs are independent. Invalid correlation matrices produce a warning. Editing the expression clears links because the input positions can change.

The bars estimate [Shapley effects](https://epubs.siam.org/doi/10.1137/15M1048070) with conditional Monte Carlo sampling. They distribute shared variance across the inputs, including interaction effects. Sampling noise can affect small contributions. Negative sample estimates are floored at zero before normalization. Correlation and ranking support up to 16 ranges. Ranking is omitted for a constant result or undefined samples.
