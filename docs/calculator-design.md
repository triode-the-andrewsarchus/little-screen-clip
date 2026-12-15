# Circuit design and CAD sketching

## Electronics

Open **Calculators → Electronics**. Component fields accept SI prefixes and embedded decimal markers. For example, `4k7`, `4700` and `4.7 kΩ` are equivalent. Lowercase `m` means milli. Uppercase `M` means mega. Click a highlighted result to copy it.

### Filters & amplifiers

Drag in either Bode plot to set the test frequency. The vertical cursor is shared. Hovering temporarily inspects another frequency. **Center probe** selects the nominal natural frequency or amplifier pole. The magnitude display has a numerical floor of −120 dB. Phase wraps at ±180° and is undefined at an exact null.

Resistor snapping rounds each positive value to its closest nominal E24 or E96 value, including the next decade. Original text stays editable. All derived results use the snapped values.

- **Series RLC** measures the voltage across R. Resonance is at `1/(2π√LC)`, Q is `√(L/C)/R`, and the half-power bandwidth is `R/(2πL)`. Include the source and winding resistances in R when estimating damping.
- **Sallen–Key** uses equal resistors and equal capacitors, with ideal `Q = 1/(3 − K)` and non-inverting gain `K = 1 + Rf/Rg`. For a Butterworth section use K near 1.586. The calculation rejects gains of 3 and above. See [TI, Analysis of the Sallen-Key Architecture](https://www.ti.com/lit/an/sloa024b/sloa024b.pdf).
- **Twin-T** models balanced parallel T networks with R, R, 2C and C, C, R/2, returned to a buffered fraction β of the output. Ideal Q is `1/[4(1 − β)]`. Matching and loading strongly affect real notch depth. See [Analog Devices, Basic Linear Design, chapter 8](https://www.analog.com/media/en/training-seminars/design-handbooks/Basic-Linear-Design/Chapter8.pdf).
- **Amplifiers** use a first-order closed-loop response with pole at gain-bandwidth divided by noise gain. Differential stages assume matched ratios. Instrumentation uses a pair of matched input amplifiers with differential gain `1 + 2Rf/Rg` followed by a unity differential stage. For a sine wave the probe checks `2πf × output peak` against slew rate. These curves omit supply clipping, common-mode limits and additional amplifier poles.
- **Schmitt trigger** uses an inverting input, ground as the low output and a resistor divider between reference and high or low output. The transfer plot shows both switching directions.

### PCB & power

- **Trace current** solves for one of width, current or temperature rise. The [Brooks/Adam curve fit](https://bspicesim.com/calculators/trace) estimates external isolated copper in still air from IPC-2152 data. With W, copper thickness t and board thickness h in mils, the approximation is `ΔT = 215.3 I² (24.93 h⁻⁰·⁷⁵⁵ × 0.991 / W)¹·¹⁵ / t`. It assumes 0.25 W/(m·K) laminate and no adjacent planes. Thin copper extrapolates the available external-layer fits. See the [published weight caveats](https://nordicpcb.com/tools/pcb-trace-width-calculator). A 1 mm, 35 µm outer trace at 2 A on a 1.6 mm board estimates about 10 °C rise. Validate with the actual board manufacturer and operating environment.
- **Microstrip and coplanar waveguide** use quasi-static, zero-thickness conductors. Microstrip has a ground plane below it. The coplanar model uses symmetric gaps and an unbacked dielectric of finite height. Drag the curve or apply the target width. The solver bisects 0.01–100 mm. Copper thickness, solder mask, loss, weave and frequency dispersion are excluded. See the [Qucs technical notes](https://qucs.sourceforge.net/docs/technical/technical.pdf) and [scikit-rf CPW model](https://scikit-rf.readthedocs.io/en/latest/skrf/media/generated/skrf.media.cpw.CPW.analyse_quasi_static.html).
- **Wire drop** includes both copper conductors for the specified one-way length. The model uses 0.01724 Ω·mm²/m at 20 °C and a linear 0.00393/K correction. It estimates voltage drop under constant current, excluding connectors and ampacity.
- **Heatsink** places the junction-to-case, case-to-sink and sink-to-ambient resistances in series for one steady heat source. The maximum sink resistance is the remaining thermal budget at the chosen dissipation.

### 555 & converters

The **555 astable** solves R1 and R2 from the selected capacitance, target frequency and high fraction. In the classic circuit R1 and R2 charge C and only R2 discharges it. This requires a duty cycle above 50%. The plot uses the achieved values after rounding. See [TI TLC555](https://www.ti.com/lit/ds/symlink/tlc555.pdf).

**Buck** and **Boost** assume ideal continuous conduction. Below the conduction boundary the tool shows the inductance needed to regain continuous conduction. Minimum capacitance only covers the specified peak-to-peak switching ripple. Allow for ESR, capacitance derating, transients and control-loop stability. See TI’s [buck power stage](https://www.ti.com/lit/an/slva477b/slva477b.pdf) and [boost power stage](https://www.ti.com/lit/an/slva372c/slva372c.pdf) application notes.

### Resistor pairs

Choose a nominal kit, set its inclusive part limits and allow series, parallel or either connection. The search tries all unordered pairs, including two identical values. It ranks the closest twelve by absolute error and prefers a smaller part ratio for ties. Percent errors are signed. The tolerance setting gives worst-case bounds for a common part tolerance. The zero line in the chart is the target, and each dot marks the nominal value.

## Geometry → CAD sketch

Click to place points, or click twice to define a line or circle. **Add triangle** inserts the current measurement shape. Its label follows the shape selected before entering the sketch. Right-click cancels an unfinished stroke or switches to selection. Drag a handle to edit it, drag empty space to pan and scroll to zoom. Use **Fit** to see everything again.

- With **Snap** enabled, move close to an endpoint, center, midpoint or intersection to see its name. While completing a line, projection onto an existing segment and tangency to a circle are available. Grid snap is a fallback.
- Snapped points follow changes to earlier objects. Dependencies run in creation order. A point cannot depend on a later object. Use **Detach** to keep the current position and remove a dependency. Deleting a parent also detaches its direct references. If an intersection or tangent ceases to exist, the last valid point is retained and export pauses until the sketch is repaired.
- Choose an object directly or in the inspector. Editing coordinates detaches that handle. Fix length or radius to preserve size when dragging. A horizontal, vertical or length constraint replaces the end handle’s snap. Delete removes the selected object. Undo and redo use Ctrl+Z and Ctrl+Y.
- Convex hull, Delaunay triangulation and Voronoi use stand-alone points, segment ends and circle centers. Coincident sites merge. Voronoi edges are clipped to the padded drawing bounds. The sketch holds up to 160 objects.
- SVG and ASCII DXF export the whole drawing in millimeters regardless of pan and zoom. Visible derived edges are included. DXF uses POINT, LINE and CIRCLE entities, with derived lines on MESH. SVG reverses the Y axis to preserve the mathematical orientation. Grid lines, controls and editing constraints stay in the workbench.
