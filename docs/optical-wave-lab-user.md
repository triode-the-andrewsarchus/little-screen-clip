# Optical wave lab

Open **Science → Optics → Optical bench** or run `clip-workbench --tool optical-bench`. For a first experiment, choose **Wave optics · 4f → 4f processor → Mask → Try a 4f experiment → Separate two textures**. No photograph, GPU or download is required.

The source contains two crossing patterns. The Fourier plane has a central spot and two pairs of smaller spots. An opaque pair of stops blocks one pattern. Try **Pair 2 → Suppress** to change which stripes survive. **Isolate** passes only the selected pair. The brightness pattern can repeat twice as often as the electric field because the detector measures its squared magnitude.

- [Process a photograph](#process-a-photograph)
- [Draw on the object](#draw-on-the-object)
- [Work with the Fourier plane](#work-with-the-fourier-plane)
- [Inspect fields and measure fringes](#inspect-fields-and-measure-fringes)
- [Run wave experiments](#run-wave-experiments)
- [Share a layout across engines](#share-a-layout-across-engines)
- [Trace polarization and reflections](#trace-polarization-and-reflections)
- [Build a polarized photo source](#build-a-polarized-photo-source)
- [Refocus a light field](#refocus-a-light-field)
- [Measure polarization from a stack](#measure-polarization-from-a-stack)
- [Evaluate a camera](#evaluate-a-camera)
- [Save and exchange optical data](#save-and-exchange-optical-data)
- [Equations, sampling, limits and independent checks](optical-models-dev.md)

## Process a photograph

1. In **4f processor → Input**, choose the physical interpretation first. Try **Illuminated transparency** to illuminate a virtual slide with a plane wave. Load, paste or drop an image. For high-bit-depth, floating-point or raw sensor input, choose **Open original / RAW…** and check the encoding.
2. Use **Compare**. The upper row shows input, Fourier plane and detector. The lower row shows the mask amplitude, mask phase and absolute intensity difference. **View** switches the spectrum between field amplitude, intensity, log intensity, phase and the filtered spectrum where available.
3. Choose **Mask → Low pass**. Drag either gold tip at the central mask in the diagram to open the aperture, or choose **Size filter** and drag on the spectrum. Fine texture vanishes first as the hole closes. The small aqua grip moves the aperture off axis. Try **High pass** to swap the opening for an opaque disk.
4. Set **Three wavelengths · RGB** under **Input** to see each color pass through the same physical mask. Green sets the reference grid and phase readouts. A red pattern of a given spatial frequency lands farther from the axis than a blue one for equal focal lengths.
5. Select a plane and open **Inspect** for measurements or a display copy. **Render → Render original pixels** computes at the source sampling for compatible photographs. Enable **Rotate output upright** if desired. Inspect the split or blink view at 1:1 before saving. Use PNG for the displayed result, float TIFF for linear intensity and a Stokes file for polarized detector data.

An ideal 4f relay spaces the object, first lens, mask, second lens and detector by `f₁, f₁, f₂, f₂`. Two forward transforms invert **both** axes. Signed magnification is `−f₂/f₁`. The difference view compares against the inverted, scaled light leaving the object, including any sheet you draw. The split view in Render retains the original photograph. The geometric camera uses its own back-of-plate viewing convention. Display normalization can make a weak signal look bright. Turn off **Normalize output peak** under **Display exposure** or compare the numbers under **Inspect** to judge loss.

### Choose an object

| Input | Light supplied to the calculation |
| --- | --- |
| Coherent point | One on-axis sample with unit integrated power. Lens 1 lights the Fourier plane evenly. |
| Resolution target | A coherent test chart with bars, radial spokes and a transparent phase feature |
| Illuminated transparency | Linear pixel intensity sets power transmission. Field amplitude is its square root. |
| Amplitude image | Linear pixel value directly sets amplitude. A value of 0.5 gives 0.25 intensity at unit incident power. |
| Phase image | Unit amplitude within the picture. Linear values from zero to one span a full phase turn. |
| Unpolarized RGB emitter | Independent source pixels. Each emits unpolarized light at its own linear RGB intensity. |
| Stokes map · emitter | Independent polarized pixels through a polarization-dependent pupil and optional viewing analyzer |
| Stokes map · analyzer slide | The intensity viewed through the chosen analyzer creates a new transparency under coherent illumination. |
| Field formula | Editable amplitude and phase in radians |
| Complex field | A saved optical field. Keep its grid, physical width and wavelength. Opening a Jones file enables both components. Turn off **Polarized Jones relay** to project onto a single axis. |

A photograph records intensity from one camera. It cannot supply the mutual phase of scene points or a new view through a different pupil. A measured Stokes map adds local polarization information. It still lacks inter-pixel phase and angular views. The two emitter choices deliberately use intensity summation.

For an illuminated object, **Point** with **Source share** at 1 gives one coherent direction. Move the point on the source diagram to tilt the beam. Try a pair, disk, annulus or Gaussian to add independent directions. Expand **Spatial coherence** for predicted equal-slit visibility. Reducing **Source share** mixes in light from independent pixels. Use a fixed mask for mixtures. Recover phase only from a single coherent mode.

### Separate numerical grain from real detail

Choose **Mask → Try a 4f experiment → Separate grain from detail**. Look at the sloping bars in **Output**. The example uses independent emitters, two finite lenses and a clear mask. Each calculation assigns different phases to the emitters. The detector averages intensities. With few calculations, chance interference between distant pixels leaves grain.

1. Open **Optics**. Compare **Fast** (16 probes per color) with **Balanced** (64). Watch the estimated standard error (SE) next to the elapsed time. **Fine** uses 256 probes per color.
2. Expand **Phase sampling** and click **New phases**. The grain moves and the bars persist. Change the seed back to reproduce the earlier calculation. Longer cycles separate more neighboring pixels exactly. More repeats give a more reliable estimate of the remaining noise.
3. Toggle **Error map** in **Compare**. In the lower right, black means zero estimated error and gold marks the map maximum. Each view scales to its own maximum. Compare numbers across settings. Click the title for **Detail**, then use **Inspect** to measure a pixel or a line.
4. Under **Input**, raise **Source share** to one to illuminate the same object coherently. Compare the image and the spectrum. Switch back to independent pixels and try **Ideal FFT** for exact convolution through ideal lenses. This also removes defocus, finite lens radii and decentering.

The map estimates uncertainty in linear intensity at the reference wavelength **before** the viewing analyzer. The percentage in the status line divides the RMS error by RMS intensity. Two repeats give a noisy estimate. Check resolution, padding and measurement quality separately. **Render → Phase sampling error** saves the original-pixel estimate per color as a floating-point TIFF. A gray calculation repeats one band in all channels.

### Carry both polarizations through a 4f system

Choose **Input → Polarized Jones relay**. Set the incident ellipse and **Degree** for a transparency. A value of 1 gives pure polarization. At zero, two independent orthogonal polarizations carry equal power. The illumination diagram controls where the light comes from. Try a pair of angles, then move the pair apart and watch the diffraction orders separate. Each direction can carry the full range of polarization. Both components travel through either ideal or finite lenses.

An imported Jones field keeps its own spatial polarization. Each illumination angle adds the same tilt to both components. Choose **Use a single Jones field** to examine field phase and switch **Phase of** between S and P. The chosen component also defines the reference spectrum for adaptive filters and texture detection.

Under **Fourier-plane polarization**, choose how the second eigenpolarization sees the drawing. Try **Clear reference axis** to let one component bypass the mask or **Phase on first axis only** for local retardance. Choose the first axis orientation and ellipticity. **Axis 2 delay** adds a wavelength-dependent path difference. These controls also work with independent emitters through an ideal relay.

Enable **Viewing analyzer**. Drag its angle under the bench. For a uniform incident polarization, choose **Parallel** to match it or **Crossed** to reject it. These buttons set both orientation and ellipticity. The output and difference show the analyzer reading. The Stokes map and any coherent field export retain both components before the viewing analyzer. Open **Inspect** and click in the spectrum. Switch between **Before mask** and **After mask** at the same physical point. Compare total incident and transmitted intensity and the polarization ellipse. The local transmission includes both polarization components, even when the mask display shows only the first eigenaxis. For a Stokes emitter the unfiltered spectrum is uniform. An anisotropic mask can change its polarization from point to point without creating a single coherent field.

### Rotate a different axis at each Fourier coordinate

With a Jones relay or independent emitter, open **Mask → Pupil axes**. The first change from equal, undelayed transmission sets a half-wave delay at the reference wavelength. You can set it to zero to see the pattern disappear. A delay in nm stays fixed when you change wavelength.

- **Vortex** rotates the axis by q times the angle around the gold center. Drag that center. Choose **Radial** to pass only radial polarization, or **q-plate** to reverse the handedness of circular light and add a phase winding. In **Input**, switch between +V and −V and follow the color sequence in **Output phase**.
- **Grating** rotates the axis by 180° over one period. Drag the gold line on **Pupil axes** to define the origin, direction and period. The two circular components separate along this direction. A shorter line gives a larger separation. Orange indicates positive V and blue indicates negative V.
- **Painted** interprets the mask phase as *twice* the local axis offset. A +90° phase brush adds 45° to the axis. At half-wave delay this turns incident S into P for an initially horizontal axis. Use the same shapes, expressions, image masks and eraser as for amplitude. The phase used to set orientation no longer adds a common optical delay.

The orientation tile uses hue for the local axis and short lines for the major axis of its ellipse. Open **Inspect** and click to read the eigenpolarization. **View** brings back mask amplitude and phase in the upper row. **All planes** includes both the analyzer reading and polarization before the analyzer. **Fit** restores the whole pupil.

Try **Mask → Try a 4f experiment → Switch patterns with polarization**. Two independent directions illuminate a grid. Each of two openings passes three orders from one direction. The yellow opening in **Pupil axes** has its axis at 45° and a half-wave delay, which rotates the light by 90°. Choose **Parallel** to see vertical stripes and **Crossed** to see horizontal ones. Drag the analyzer between them. Under **Input**, lower **Degree** until the rejected pattern leaks through. At zero both patterns have equal weight at every analyzer angle. Set **Axis 2 delay** to zero and try again with fully polarized light.

## Design a phase plate for a picture

Try working backwards. Start with the picture you want at the detector. A programmable phase plate can redirect the light arriving from lens 1. The amount of light at each point on that plate is fixed by the source and aperture.

1. Choose **4f processor → Design phase → Set up point source**. This replaces the wave input and filters with an ideal coherent point relay. Undo restores the old setup. Keep this source for the first trial.
2. Start with **Ring** and select **Calculate plate**. Compare the predicted image to the target. The plate is color coded by phase. Hover to read the phase in degrees and its raw device value. Red in the error view means excess intensity. Blue means too little. Click a title to enlarge a view.
3. Turn on **Live after edits** for grids through 512 × 512. Drag the ring on the target or change the radius. Select **Paint** and draw your initials. The calculation runs after you release the pointer. **Undo stroke** and **Redo** edit this draft.
4. Try **Photo**. Drop a picture, paste from the clipboard or choose **Use shared photograph**. This sets the desired image from linear luminance. The point source still illuminates the plate. The target uses detector orientation, so you can read lettering directly.
5. Compare the same pattern with **Allow light outside the box** on and off. With the box, the solver can direct stray light to the border. Check the power in the box as well as amplitude error. The error compares shapes at equal power within the box. Under **Phase levels and start**, try a two-level device or a new random seed.
6. Choose **Apply phase plate**. The regular 4f renderer now uses those codes as an image plate after any drawn mask. Move it slightly or rotate it under **Mask → Image mask**. Switching to finite lenses tests the same physical plate with different optics. Return to the original setup with Undo.

You can also keep your current scalar, single-color, coherent illumination. The design includes the pupil aperture, formulas and drawn mask. Applying it replaces the previous image layer. If most energy falls into one Fourier cell the plate has little freedom to shape the output. Try the point source or change the input before increasing the iteration count.

**Save PNG** in the design panel writes raw device codes. For a direct replay, keep the same optical sampling, load the PNG under **Image mask → SLM code**, choose **Fit and center** and enable **Place after drawing**. The red byte divided by 256 gives phase in turns. A value of 128 adds half a turn. **Mask files** on the 4f bench preserve the plate and drawing together with the physical placement. The design target stays in the current session.

## Draw on the object

Try **Mask → Try a 4f experiment → Write in phase**. Draw on the white input. The phase view shows your brush marks while the input intensity stays constant. The detector sees a bright, inverted drawing because the Fourier mask delays the central order. Choose **Mask** and change the phase disk from +90° to zero to make the drawing disappear. Continue to −90° for dark marks.

**Draw input** inserts a thin sheet immediately in front of the object’s light on its way to lens 1. Paint directly on the input, sheet amplitude or sheet phase. Use **Cut openings** for a fresh opaque base with a fully transmitting pen. Try drawing two openings, then inspect their fringe spacing in the Fourier plane. **Clear sheet** removes the sheet while retaining the source and Fourier filter.

- **Base transmission** can supply a disk, annulus, edge, vortex or formula. Each drawing sets the sheet's amplitude or phase. **Erase** restores the base. Undo and redo apply to complete strokes.
- A painted amplitude of 0.5 transmits one quarter of the incident power. Painting an opening cannot create light where the underlying source is black. A phase stroke alone preserves intensity. Independent emitters ignore common local phase.
- Both editors keep their own pen and selected drawing. **Draw input · on** means the sheet still acts on the 4f input, including after you swap photographs. The project retains both sheets. **Render original pixels** resamples their physical coordinates at the native pitch.

## Work with the Fourier plane

**Try a 4f experiment** loads a complete editable configuration. Undo restores the previous project. The wavelength is shared with the bench. Examples with a physical stop set its initial radius for the current wavelength.

| Experiment | What to try |
| --- | --- |
| Open the iris | Open the stop until the coarse bars resolve, then look for the finer pattern. |
| Separate two textures | Switch between the two pairs. Compare suppression with isolation. |
| Reveal transparent cells | Sweep the central phase from +90° through zero to −90°. A transparent phase object disappears at zero and reverses contrast. |
| Write in phase | Draw a transparent shape directly on the input and reveal it with a Fourier phase disk. |
| See a phase gradient | Rotate the knife edge by 180°. The bright side of a smooth phase bump changes sides. |
| Split detail by color | At 0.45 mm only blue resolves the bars. Try 0.515 mm, then 0.62 mm. |
| Change the coherence | Increase **Input → Source share** from zero to one. These stripes lie between the incoherent and coherent cutoffs. |
| Find a repeated motif | Drag a selection around one pair of spots. The bright matches appear at inverted offsets relative to the reference. |
| Cancel the background | Cross the analyzer. The two components cancel where the low-pass pupil is open. Compare **Parallel** and vary the opening to find where the finer stripes vanish. |
| Turn spin into a vortex | Match the dark center to one turn of the phase. Drag the gold center away from the bright part of the spectrum. |
| Separate circular states | Choose +V, −V and S under **Input**. Compare the spots on the detector and their handedness. |
| Switch patterns with polarization | Switch between parallel and crossed analyzers to select the stripe direction. Try **Degree** at zero. |
| Paint a wave plate | Paint across the center of **Pupil axes**. Alternate between **Parallel** and **Crossed**. |
| Separate grain from detail | Compare the [phase sampling error](#separate-numerical-grain-from-real-detail) as you increase the number of probes. |
| Defocus a real aperture | Set **Optics → Lens 2 → After · Δz** from −12 to 0 mm. Vary the lens radius and look for diffraction. |

### Find and remove a texture

Drag a box on **Input** in the 4f editor. Include several periods and exclude unrelated edges. The lab subtracts the local mean, applies a Hann window and ranks up to six separated peak pairs by combined power. A long selection resolves finer frequency differences along its long axis. The gold rings show the selected pair. A strong edge can produce peaks too. Check the pattern with **Isolate** before blocking it.

- **Suppress** and **Isolate** replace the base mask at the reference wavelength. Existing drawings and image layers still apply.
- **Add stops** keeps the base mask. It adds movable opaque drawings for the selected pair. Select another pair and repeat. **At all 3 wavelengths** places the stops at the three predicted positions. All colors traverse every stop.
- **Match patch** installs a filter proportional to the complex conjugate of the reference spectrum. Clearing the patch leaves the full object as the reference for autocorrelation.
- For manual selection, choose **Reject** or **Isolate** under **Edit the spectrum**. Drag from a peak to set a radius. **Midpoint of pair** sets the symmetry center. Oblique illumination displaces that center. An extended source spreads out the orders.

At normal incidence, `x_mask = λ f₁ νₓ` and `y_mask = λ f₁ νᵧ` in the ideal relay. Enter mask positions in **mm** or **lp/mm** (line pairs per millimetre). With 550 nm and 100 mm, 10 lp/mm lands 0.55 mm off axis. Stored dimensions stay in millimetres. On a displaced or aberrated relay the conversion is nominal. Check the actual spectrum.

### Follow a group of frequencies into the image

In **Separate two textures**, click **2 → Trace pair**. The selected orders alone have alternating bright and dark fringes. Each bright stripe in the recombined image lines up with every second bright stripe in the selected image. Click **Invert** and the other stripes win. The reason is visible in the signed interference view. Cyan light adds to the sum of the two isolated intensities. Orange marks where interference reduces it.

- Choose **Frequencies** to start with your own apparatus. In **Filtered**, click to position a spot or drag outward for its radius. **Pair** adds the opposite region around the illumination center. Drag a **Ring** from its center to the middle of its band, or draw a **Box** from corner to corner.
- The window acts after the actual Fourier mask. Frequencies already blocked contribute no light. All four contribution pictures use the same brightness scale. **Display EV** changes that scale. The input is a visual reference. With RGB, the probe measures the green reference wavelength.
- Click a detector picture to move the probe. Drag the phase curve to recombine at that phase. **Remove** sets the amplitude of the selected part to zero. **Original** restores its amplitude and phase. The two isolated views retain the original components throughout.
- You can copy or save the selected view. **Replace Fourier mask** installs the opening or stop alone as a new filter. This replaces existing mask layers. The phase sweep is a temporary measurement and does not alter the project.

### Paint, move and reuse a mask

Use **Paint** on any Fourier or mask picture. Draw a brush stroke, circle, annulus, rectangle, line or wedge. Click polygon vertices and double-click to finish. **Amplitude** sets the field magnitude, **Phase** rotates the complex field and **Erase** restores the underlying mask. **Conjugate pair** mirrors amplitude and reverses phase at the opposite point, which helps preserve a real field for a real input. With **Move drawing**, drag either copy or edit the layer's coordinates. Undo and redo also apply to the bench. **Remember** and **Recall** hold one complete filter in this session. **Mask files** saves the procedural filter, drawings, active image and polarization response in a `.lscmask` file. The file includes every pixel of an enabled image layer, even outside the opening. Turn **Image mask** off to omit those pixels. Opening a drawing without an image removes the previous image layer.

Undo and redo can recover the most recent 16 distinct image plates within a 256 MiB original-pixel budget. Moving the same image uses one entry. If an older image falls outside that history, reopen its mask to recover the pixels.

Under **Image mask**, load or paste pixels. Linear luminance can set amplitude, phase from 0 to 2π, or optical path difference (OPD) up to **White OPD**. A fixed phase and a fixed OPD respond differently to wavelength. Keep **Fixed physical size** checked to preserve dimensions. Choose **Position on spectrum**, drag the image to move it or drag a corner to rotate and scale. **Transmit outside image** controls the surrounding area. Pixel footprints integrate complex transmission, so unresolved phase steps can cancel. The stretched mode fills each computational grid independently.

### Use an expression

Choose **Formula** for a mask, **Field formula** for a source, **Phase modulator** in the experiments, or **Add thin screen at selected plane** in the forward wave bench. Positions `x`, `y` and `r` are in mm, `theta` is the azimuth in radians and `nm` is the wavelength in nanometres. The same bounded parser accepts `x` alone for one-dimensional profiles. It supports `pi`, `tau`, `e`, ordinary arithmetic, `^`, trig and inverse trig functions, hyperbolic functions, `sqrt`, `abs`, `exp`, `ln`, `log10`, `floor`, `ceil`, `min`, `max`, `pow`, `atan2` and `clamp`.

| Quantity | Example | Effect |
| --- | --- | --- |
| Amplitude | `exp(-4*r^2)` | Gaussian field |
| Amplitude | `clamp((0.4-r)*100,0,1)` | Circular opening with a 10 µm transition |
| Phase | `3*theta` | Charge-three vortex |
| Phase | `tau*0.00025/(nm*1e-6)` | A fixed 250 nm path delay |
| Screen index | `1.52-0.03*min(1,r^2)` | Radial index gradient |

## Inspect fields and measure fringes

**All planes** shows the available fields and transfer diagnostics. Click a tile title for **Detail**, scroll to zoom, middle-drag to pan and use **Fit** to reset. **Padding** in the view toolbar reveals the computational border. Changing **Sampling → Padding** recalculates on a larger grid.

Open **Inspect** and click a sample. The probe reports physical coordinates, the selected wavelength's field or mean intensity, and polarization where available. Use **Row** or **Column**, or select **Ruler** and drag from A to B. Scrub a graph to move the probe back on the image. The line reads nearest grid samples, including dark samples. The distance axis follows the straight segment. **Measure fringe spacing** divides its length by the number of complete periods you count. Sampled contrast uses the extrema on the segment, so a varying envelope affects the estimate.

**Unwrap phase** assumes less than π of change between successive samples. Dark gaps reset the reference. **OPD · nm** converts phase to equivalent path at this wavelength. The unwrapped result can still differ by an unknown whole number of waves. The lab omits a combined field phase for an incoherent detector. A polarization ellipse at one pixel cannot establish the phase between two independent pixels.

### Reproduce a double-slit measurement

Choose **Experiments → Young’s double slit**. Use **Far field**, 500 nm, 1,000 mm detector distance, 0.32 mm separation and 0.06 mm slit width. Set the object width to 1.28 mm, the grid to 128 and padding to 2×. Use the built-in illumination. With **Half length** at 0.4 mm, draw the ruler horizontally from the central maximum to the second bright order. Enter two periods. The predicted carrier spacing is `λz/d = 1.5625 mm`, eight detector samples per period. The finite slit envelope can move an intensity maximum slightly away from the ideal carrier maximum. Check the dark minima as well.

## Run wave experiments

Select **Experiments → Setup** and choose an experiment. **Beam** sets illumination and the input electric-field ellipse. **Detector analyzer** projects the arriving light. For a photograph or a complex field, first choose an explicit input interpretation and enable **Use input as illumination**. The input must be capable of supplying a coherent field. **Scan** advances detector distance or delay as calculations finish. Use the slider to position the detector directly. Far-field examples instead rescale with distance.

| Setup | What to look for |
| --- | --- |
| Young’s double slit, Single slit | Compare the fringe period and the wider single-slit envelope. |
| Circular aperture · Airy disk | The first minimum moves outward as the opening shrinks. Inspect the log intensity to see faint rings. |
| Opaque disk · Poisson spot | Move through the Fresnel shadow and check its bright center. |
| Diffraction grating, Fresnel zone plate | Change the grating pitch, or focus the zone plate at its design wavelength and change the wavelength. |
| Aperture blades · spikes | Compare the overlapping spikes from parallel edges of even-sided apertures with an odd blade count. |
| Laser speckle | Change the illuminated radius or the phase-screen cell size. The random realization is repeatable. |
| Michelson, Mach–Zehnder | Set tilt to zero and scan one fringe. Check the complementary port, then shorten the coherence length. Michelson mirror travel contributes **twice** its displacement to OPD. |
| Polarization eraser | With orthogonal arm polarizations, insert a 45° analyzer and compare visibility with the analyzer removed. |
| Newton’s rings | Change the spherical radius or the central air gap. |
| Fabry–Pérot etalon | Drag across one resonance, select T or R, then raise reflectivity to narrow the peaks. Try **Snap to resonance**. |
| Stress birefringence | Rotate the analyzer against a synthetic retarder with radial axes and varying delay. |
| Phase modulator | Edit amplitude and phase, view the spatial spectrum and move the detector. |
| Off-axis hologram | Inspect the recording and reconstruction planes. Change the reference tilt to separate diffraction orders. Use **Reconstruct at recording distance**. |

The interferometers use explicit optical paths, splitter phases and polarization overlap. These presets use collimated beams. To route a real bench through the diffraction engine, switch to **Bench → Folded paths**. Use the 4f setups for Fourier filtering and phase contrast.

## Share a layout across engines

| Model | Useful for | Important limit |
| --- | --- | --- |
| **Section** | Fast ray diagrams, polarized paths, folds, construction and vertical image effects | A two-dimensional slice is applied to each image column. |
| **Full field** | Camera photos, skew rays, shaped stops, scatter, ghosts and depth | Geometric paths add as independent intensities. |
| Polarized geometric | Both ray modes transport Stokes vectors through polarizing surfaces and elements. | A Stokes vector does not record an absolute field phase. |
| **Bench → Straight train** | Jones propagation through smooth glass, lenses, crystals and thin screens | One left-to-right, untilted path |
| **Bench → Folded paths** | Interference in an editable planar assembly of mirrors, splitters and thin elements | Paraxial envelopes around traced center rays, with small alignment errors and an optional limit on repeated passes |
| **4f processor** | Coherent or partially coherent transparency and incoherent, polarized emitters | Independent pixels use exact convolution for ideal lenses and sampled intensity averages for finite lenses. |
| Hybrid image quality | Diffraction from a sampled geometric pupil, aberrations and design studies | Scalar or Jones point analysis and interpolated scalar imaging over a flat photograph |

In **4f processor → Optics**, the **Ideal FFT** model has infinite, perfectly placed lenses. Drag a lens horizontally to change its focal length. **Fresnel**, **Angular** and **Band-limited** use four free-space gaps, finite clear radii, lens shifts, axial offsets, chromatic focal shifts and wavefront coefficients. Drag a real lens along the bench to change adjacent gaps or vertically to shift its axis. **Balance sampling for lens 1** changes the physical object width. Recheck your sampling and any fixed-size features.

**Read and link current section** expects a source, two positive thin lenses with a circular stop between them and a plate, in that order. **Replace section with linked 4f** builds those five parts and replaces the geometric layout in one undoable edit. Change the stop in Section and return to 4f. Its mask radius and vertical displacement follow. Geometry changes in the relay go back to Section, too. The geometric stop has no horizontal position in this slice. Complex masks, strokes, incident fields and polarization choices remain wave settings. A non-circular base filter releases the link. A shifted or defocused section selects explicit propagation.

Choose **Wave optics · 4f → Bench** to propagate through an existing straight train. Supply one collimated or photo source and a receiving plate. Add smooth glass, lenses, apertures, filters and Jones elements. **Match source width** sets the grid extent. **Use source polarization** models partial polarization by an intensity sum of orthogonal source modes. Intermediate planes then show the first mode. **Inspect before and after** selects a station. **Add thin screen at selected plane** adds a programmable material and polarization layer at that selection. The bench reports incompatible elements so you can mute them or use the appropriate geometric model. See the [model notes](optical-models-dev.md) for thin-element approximations.

### Align a real interferometer

Choose **Wave optics · 4f → Bench → Folded paths**. Switch an existing compatible apparatus into wave mode or choose **Michelson** or **Mach–Zehnder**. Each example replaces the Section layout. **Undo** restores it. The top diagram and the Section editor now control the same parts.

1. Start with **Michelson**. Read the percentage of launch power entering the plate at 550 nm. Switch between **Plate** and **Source return**. One port starts bright, the other dark.
2. With a plane mirror selected, press **+λ/4** to move it by 137.5 nm. Its two passes change the path by 275 nm. The bright and dark ports exchange. Horizontal dragging in the diagram also moves a mirror along its normal. **Set zero** anchors the fine controls at the current setting. **Restore** moves back to that anchor.
3. Set **Tilt** to 440 µrad, or drag a mirror vertically. The returning wave tilts by twice that angle. Expect fringes about 625 µm apart. Click the detector and measure a column. The readout gives the predicted carrier spacing, while diffraction and clipping shape the observed fringes.
4. Decrease **Overlap** to reduce the shared coherent fraction. A nonzero **Length** also attenuates the interference between unequal paths with a Gaussian envelope. The diagram shows the signed free-space delay A − B at detector center and the associated coherence magnitude. Polarization mismatch reduces the contrast further.
5. Try **Mach–Zehnder**. Select the **Beam probe** for the complementary output. Change the reflectance of one splitter and compare the two ports. The probe samples without absorbing light. Use **Arm** and **Edit encounter** to distinguish passes through the same part. **Arrivals** compares the fields registered at the detector. **Before / after** instead shows the incident and outgoing fields at that encounter.

For a picture, explicitly choose a coherent object interpretation in **Input**, then enable **Use input as illumination**. Interlace a pair of tilted copies with the mirror controls. Keep **Normalize output peak** off for absolute bright/dark comparisons. In a partially polarized source the intermediate fields represent the first source mode. The detector sums both polarization modes.

Aim the center ray through every participating part. Keep thin lenses, plates, probes, filters, stops, retarders, rotators and polarizers within 10 mrad of perpendicular. Plane mirrors, ordinary splitters, dichroics and polarizing splitters can fold the beam. Unsupported parts must be muted or changed. See [the path and sampling model](optical-models-dev.md#folded-propagation).

### Tune an editable resonator

In **Bench → Folded paths**, choose **Fabry–Pérot**. Watch the power percentage above the image while changing the spacing between the two beam splitters. A finite square of the source is illuminated. Diffraction at its edge can change the observed power even at perfect alignment.

1. Drag the **Transmission %** curve. It moves the rear mirror in the Section layout. The aqua curve predicts the plane-wave result for the selected visit limit. Gold gives the steady response including all later passes. Both use the reference wavelength and current path coherence. **Resonate** and **Antiresonate** jump to adjacent extremes.
2. Choose **Source return** to see reflection. The first arrival reflects immediately at the front mirror. Select the second arrival to see light that has traveled to the back mirror and returned. Switch to **Before / after** and choose an encounter inside that path.
3. Change **Visit limit** from 2 to 12. At a transmission peak you should see the gap between the two curves shrink. Raise both reflectances and try again. Appreciable error can remain after 32 visits. For a high-finesse ideal air gap, **Experiments → Fabry–Pérot etalon** sums the infinite series directly. Its mirror phase convention places peaks at a different gap.
4. Tilt one mirror slightly. The comparison curve disappears when the mirrors cease to be parallel at normal incidence. The wave bench still follows the new path, including the movement of successive spots across the mirrors. Select **Restore** to undo a fine adjustment.
5. Try **Ring**. The beam probe samples circulating power without diverting it. At resonance the same field returns to the probe on successive passes, so the reading can exceed 100% of the injected power. Switch to **Plate** for the external beam. Shorten **Length** below the 220,000 µm path around the ring to reduce the buildup.

For your own geometry, enable **Repeated passes** before closing a loop. Each traversal counts at every part it reaches in the same direction. The visit limit includes the first hit. Check convergence by increasing the limit. The remaining-power estimate counts isolated beams before interference. Even a small omitted amplitude can affect a dark fringe.

## Trace polarization and reflections

1. In Section choose **Layouts → Polarization → Brewster reflection**. Click the illuminated glass face. Switch between **Incident**, **Reflected** and **Transmitted**. The ellipse, Stokes readout, local axes and Poincaré point follow the selected port. At Brewster incidence the reflected P component goes to zero. A smooth ungrouped block on its first encounter can pivot about the hit by dragging the incidence plot or choosing **Set Brewster**.
2. Hover a ray for a reading or click to keep it selected. Inspect the wavelength, power, degree of polarization, linear and circular fractions, azimuth and ellipticity. When a source is editable, drag the sphere control to change its polarization. Hold Shift for negative V. Use the degree control to move inside the sphere. A zero polarized fraction has no unique ellipse or axis.
3. Select a source and expand **Fresnel paths & limits**. Toggle **Show glass reflections** in the drawing. For photographs, **Direct** follows transmission and total reflection, **Split** follows both available ports and **Sample** chooses a port with a compensating weight. Use Split for a glass beamsplitter or internal window ghosts. Reduce the minimum fraction and raise the path and interaction limits until the detector reading settles. Sample is useful with many pupil rays.
4. To follow light back through the camera, click a pixel in the receiving plate image after rendering finishes and select a channel and contribution. **Toward source** and **Toward plate** step through a replay of the forward path. Compare the recorded port with either physical port before cutoff or sampling weights. The X–Z projection complements the main section for skew paths. A reported pixel residual measures the difference between an exact replay and the interpolated rendering grid.

For glare suppression, send unpolarized light toward a smooth glass surface near Brewster incidence. Put an analyzer across the reflected arm and turn it through 90°. For internal reflections, try a tinted glass block and compare the direct and split images. For a different demonstration, put a stressed retarder between crossed polarizers or use a uniaxial crystal block to separate ordinary and extraordinary rays.

### Measure a coating

1. Select an ordinary glass block. Expand **Thin films** and compare **Bare**, **MgF₂** and **Match λ/4**. At normal incidence the matched layer cancels reflection at the design wavelength. Change **Incidence** to separate S and P. The flat sample in this panel is independent of the angle of your part.
2. Select **Lossy film** for an illustrative 19 nm coating. Edit real index n, extinction κ and thickness d in order from air toward glass. Compare **R**, **T** and **Absorption**. Drag across the spectrum to check the power budget for each polarization. **Layer 1 heat** is the percentage absorbed in the outermost film. Try **From glass toward air** above the critical angle.
3. Switch to **Ψ, Δ** to see relative amplitude and phase in reflection. At a true reflection zero for one component, its phase is undefined. **Use on bench** switches to a single wavelength at the probe. **Follow bench** releases the probe without changing the light.
4. For a protected mirror, select a plane mirror, expand **Surface finish** and enable **Conductor · complex index**. Return to **Thin films**. The table separates absorption in the metal from absorption in the layers. Click a reflected ray to inspect the actual contact. In a folded wave experiment, changing the coating also changes the mirror phase.

### Give a material a spectrum

Open **Optical constants** on a glass element, on a layer inside **Thin films**, or under **Surface finish** on a conductor. Choose **Gold**, **Silver** or **Copper** on a film or mirror to start with measured data. Drag across the preview to read n and κ. **Apply spectrum** changes the part. The return button restores the previous constant settings. The glass transmission plot shows the effect of κ alone over 10 mm.

For **Formula**, enter expressions in the wavelength variable `nm`. For example, use `1.48+4200/nm^2` and `ln(2)*nm/(4*pi*1e6)` for glass that loses half its intensity per millimeter before reflection and tint. For **Table**, paste 2–1024 rows in increasing wavelength order, up to 24 KiB. Use the same number of columns throughout. A third column gives extinction. Without it the glass is lossless.

```text
nm,n,k
380,1.53,0.000001
550,1.51,0.0000002
780,1.50,0
```

The applied formula or table travels with both JSON layouts and portable projects. Save after applying an edit. Replacing the coating with a preset clears its layer spectra.

## Build a polarized photo source

Choose **Photo light…** on the bench. **Unpolarized** and **Artistic** use the shared picture or the selected original file. Artistic light can give brighter pixels more polarization. Above unit luminance the weighting saturates, while intensity continues to increase.

For a radiometric photograph choose **Open original / RAW…**, or drop a TIFF, EXR, HDR or supported RAW file onto a ray workspace. Choose **sRGB** or **Linear** for integer files. Floating-point and developed RAW images are linear. Use finite, nonnegative RGB values. The importer ignores alpha. Choose **Shared photo** to return to a composited or transparent clipboard image.

The small source preview can clip highlights. Section, full-field and hybrid imaging read intensity at the original precision before averaging. **Open in 4f** reuses those pixels as independent, unpolarized emitters. The long edge derives from the source height and image aspect ratio. A 3:2 landscape on a 20 mm high source spans 30 mm, while a portrait on that source spans 20 mm. Choose **Illuminated transparency** in 4f to illuminate the same image with a coherent beam.

On the receiving plate, hover for linear RGB and click to trace contributions. **Save PNG** encodes the displayed image. **Save TIFF** keeps signed floating-point samples at the selected plate resolution. Both exports follow **Flip plate**. With a simulated sensor enabled, TIFF preserves the selected sensor stage including ADC clipping, quantization and any subsequent color matrix. For incident values before electronics disable the sensor.

The other choices let you prepare a map.

| Source | How to author it |
| --- | --- |
| Painted | Set background polarization and brush degree, axis and ellipticity into selected regions. |
| Estimated | Start with a plane, luminance relief, imported depth, RGB normals or estimated depth. Adjust height scale and normal spacing. Select material A or B by brightness, color, a mask or painted strokes. Tune index, absorption, roughness, body and backlight, lamp direction and environment. Paint normals or polarization to correct the result. |
| Rendered scene | Generate polarized light from an orthographic sphere scene with checkerboard and sky. The scene uses direct shading without cast shadows or visibility bounces. |
| Measured linear | Fit I, Q and U from exposures. The source assumes V = 0. |
| Measured full | Fit I, Q, U and V using a calibrated retarder sequence. |
| Light field | Supply registered RGB images or Stokes maps at different camera positions or ray slopes. |

On a depth map, white is nearer. RGB normals encode XYZ from −1 to +1 with green pointing up and blue toward the camera. Imported maps stretch to the source extent. A material mask mixes A at black and B at white. The depth model supplies relative relief. The estimated mode uses Fresnel reflection and approximate body, specular and transmitted shares while retaining the input RGB intensity. A steep change in brightness can be a shadow or paint, so inferred geometry and polarization remain editable hypotheses. These models supply one view. Changing the emission cone cannot uncover hidden surfaces.

### Merge a RAW exposure bracket

Choose **Photo light… → Merge RAW bracket…** and add one to six original RAW exposures of the same view. Keep focus, aperture, ISO and lighting fixed. Vary shutter speed and aim for one exposure that keeps important highlights below sensor saturation. The total input budget is 150 megapixels. The bracket decoder accepts supported integer Bayer, X-Trans and monochrome camera data. Open prepared radiance maps in float TIFF, EXR or Radiance HDR through **Open original / RAW…**.

Check the shutter times read from the files, or enter a duration such as `1/125`. Enter ND attenuation in stops for each frame when it varies. The middle exposure is the automatic reference. Select a different reference to preserve its moment in areas with motion. Alignment corrects small translations while keeping the reference frame's full extent. Enable **Frames already aligned** for a fixed, registered camera.

Choose **Merge radiance**. **Capture quality** marks highlights recovered from other exposures, exposure disagreement, clipping that remains in the result and low sensor signal. Disagreement can also indicate illumination changes or bad registration. In those areas the merge uses the reference capture. Where all measurements clip it uses the shortest available exposure's clipped reading. Preview exposure changes only the display. **Use on bench** passes native floating-point RGB directly to the Full field renderer. **Save TIFF** exports the relative radiance before optical or sensor simulation.

Scene values are scaled to the bracket's median effective shutter time. The source is camera-relative RGB in sRGB primaries, with one shared color transform and no tone curve. Radiance and capture-quality flags share one reference pixel grid. The TIFF contains the RGB plane. Source files and the quality mask stay in the editing session.

On the validation captures, the tripod bracket recovered highlights in 0.23% of pixels and retained clipping in 0.03%. The handheld bracket corrected translations up to 27 pixels and used the reference for 4.78% of pixels flagged for disagreement. Across both sets, each frame's median difference in unsaturated overlap was within 0.11 EV after shutter normalization.

Validation uses synthetic linear exposures and two external CC BY-SA 4.0 RAW sets, [Piney sunrise by lphilpot](https://discuss.pixls.us/t/39443) and [Car at sunrise by zhopudey](https://discuss.pixls.us/t/21441). The [fixture index](https://raw.githubusercontent.com/pch/rawmakase-dataset/main/index/play-raw.json) lists the original files and checksums. Download the `frame` entries for `39443-piney-sunrise` and `21441-car-at-sunrise` into one directory, then run:

```sh
LSC_TEST_RAW_BRACKETS=/path/to/raws cargo test -p clip-workbench --lib actual_raw_brackets -- --ignored --nocapture
```

### Add depth from multiple photographs

1. Load the reference photograph you want to emit. It can be a regular image, a merged RAW bracket or a measured Stokes source. For a bracket or polarization sequence, keep the camera fixed at the reference position.
2. Choose **Photo light… → Depth capture…** and add up to six other views of the same scene. Move the camera sideways with plenty of overlap and keep zoom and focus fixed. Add a second moved view if objects hide one another in the first pair. For polarized scenes, shoot the extra views with the analyzer at the same angle. The extra views only contribute geometry and can be single exposures.
3. Choose **Reconstruct depth**. Check each view's coverage, then switch between **Reference**, **Depth** and **Confidence**. Hover for the original floating-point depth and its confidence. Across the confidence view, brighter green pixels have stronger geometric support. Amber marks inferred pixels and dark grey marks regions with no depth.
4. Choose **Use depth on bench** to turn on **Photo depth** in Full field. Radiance and Stokes stay bound to the same photo. Use **Depth span** and the **Reference** slider to place that relief on the virtual bench. Unknown pixels stay on the reference plane. The stored depth remains in its camera-relative scale or in metres, while the virtual source uses the adjustable bench span.

For HDR polarization, use the CPL capture's exposure controls to fit shorter and longer readings from the fixed reference position. You can also merge each analyzer angle's RAW bracket first and load its linear TIFF as the angle's reading. Use the same shutter bracket across angles to keep a common scale, or enter the relative exposure for each merged result. Apply the measured map before opening Depth capture.

The stereo worker matches image features, estimates camera poses, rectifies pairs and checks disparity in both directions. Multiple views help recover occluded areas and reject disagreement. Low texture, moving subjects, changing reflections, lens distortion and a turn in place can leave holes or prevent registration. **Fill gaps from the reference photo** uses the local Depth Anything 3 Small model and marks the filled values as inferred. With no added views, **Estimate from reference** runs that same single-photo model. Geometric confidence is a match-quality score.

Under **Camera calibration**, enter the 35 mm equivalent focal length if available and measure the distance from the reference camera position to one added view to recover metric scale. Auto focal length uses available metadata and otherwise assumes 28 mm. A measured move supplies scale, but imperfect focal length and camera pose estimates still affect the result. **Already rectified stereo pair** expects a left reference and one row-aligned right photo.

Use **Load calibration…** or drop a JSON file into Depth capture to supply intrinsics and optionally camera poses. List the reference first, followed by the other views in display order. Dimensions and intrinsics refer to the oriented photos, with `[fx, fy, cx, cy]` in pixels. Use undistorted images with a calibrated pinhole model. For a live measured Stokes capture with a neutral reference transform, the importer can carry original intrinsics into the overlap crop. Otherwise supply intrinsics for the active reference grid. Additional poses map reference coordinates into each camera, with a 3 × 3 rotation and translation as the last column. Omit poses entirely to estimate them from the views.

```json
{
  "poses_in_meters": true,
  "views": [
    { "size": [1920, 1080], "intrinsics": [1600, 1600, 959.5, 539.5] },
    {
      "name": "right.jpg",
      "size": [1920, 1080],
      "intrinsics": [1600, 1600, 959.5, 539.5],
      "pose": [[1, 0, 0, -0.08], [0, 1, 0, 0], [0, 0, 1, 0]]
    }
  ]
}
```

Portable `.lscbench` projects include the applied depth and confidence plane with its reference. Reopen **Depth capture…** to inspect it. Keep the original views to reconstruct it again. **Save TIFF…** exports three floating-point channels. Red holds camera-axis depth with zero for unknown, green holds geometric confidence, and blue distinguishes unknown (0), matched (1) and inferred (2). The stereo working grid is capped at 1,280 pixels on the long edge. The original emitter keeps its existing resolution. Multi-view processing uses local Python with OpenCV and SciPy, or prepares those dependencies through `uv` on first use.

On 15 calibrated quarter-resolution [Middlebury 2014](https://vision.middlebury.edu/stereo/submit3/) pairs, median matched coverage was 68.4% and median relative error on matched pixels was 0.31%. On three four-photo subsets of [ETH3D Pipes](https://www.eth3d.net/datasets), supplied poses produced 15–29% matched coverage and 0.11–0.45% median relative error. Estimated poses with known intrinsics and a measured move produced 7–26% coverage and 0.24–0.90% median relative error. With neither calibration nor a measured move, the same subsets covered 7–24% and had 0.24–15.54% median shape error after fitting one global scale per subset. Inference was disabled for these comparisons.

### Measure the simulated Stokes plate

Turn on a photograph and a receiving plate. Set the plate resolution and wait for the image to settle. Choose **Stokes plate…** next to **Save TIFF**. The workbench traces up to four passes in the background. **Back to bench** cancels a running calculation. Your camera capture stays in its own session.

1. Try a fully linearly polarized input at 45°. Place a quarter-wave plate with fast axis 0° in front of the lens and choose 550 nm with 137.5 nm optical delay. At normal incidence expect positive circular light. Change the delay to 412.5 nm to reverse its handedness.
2. Choose **Circular**. Red denotes positive V/I and blue negative. Click a pixel for the Stokes vector, ellipse, predicted intensity curve and sphere. Switch between luminance and individual detector channels. Drag along the plot to rotate the virtual CPL. The prediction uses the calculated state at that pixel.
3. **Trace pixel** returns to the contributing geometric paths at the same plate coordinates. The green channel represents a luminance selection for tracing. Disable the electronic sensor for this link. The Stokes plate samples light before crop, low-pass filtering, mosaic and ADC.
4. **Copy Stokes map** and **Save LSCSTOKES** preserve the simulated four-component image before the virtual analyzer. PNG uses the current view. **Use as source** replaces the active optical source. **Send to 4f** passes independent polarized emitters at the calibrated size. Both operations retain simulated provenance.

The reference is the projection of bench Z transverse to each ray. Large-angle rays can interact differently with a physical polarizer. Flipping the plate reverses the display and exported row order while leaving the instrument axes unchanged. Rectangular pixels are displayed at their physical aspect ratio. Their native export omits the scalar pitch. Transfer to a new source averages the finer axis to the coarser pitch and rounds the new size.

## Refine a photograph

With a photo on the geometric bench, try **Layouts → Image FX → After the rain**. Open **Sampling · High** beside the plate controls. Plate resolution chooses the output dimensions. Sampling chooses how finely the renderer integrates the light reaching those pixels.

- **Interactive** is the least expensive settled pass. **High** is the default. **Reference** lets strongly dispersed light reach a quarter-nanometer step in the section renderer and increases spatial and angular limits.
- **Custom** sets each limit independently. For colored bands, decrease the wavelength spacing. For thin gaps under magnification, raise spatial sampling. For structured blur or sparse pupils, raise angular sampling.
- **Refine in stages** shows a coarser plate at the chosen size after editing pauses. The final pass replaces it. The **Convergence overlay** always requests both passes. Orange indicates where at least one linear channel changed by more than the selected absolute threshold. A value of 0.01 means one percent of unit intensity. A stable result can still miss a narrow feature in both passes.
- **Dither 8-bit output** rounds between adjacent codes in the preview and PNG. **RGB sensor noise** simulates photon statistics and read noise with a repeatable seed. Both leave the linear plate TIFF and polarimeter unchanged. An active full-field camera uses its own sensor controls and includes the camera response in its output. Switch off camera shot and read noise when comparing sampling alone.

The overlay never enters a saved photograph. Sampling preferences last for the workbench session. The ray diagram remains a finite set of inspectable paths. See [sampling and limitations](optical-models-dev.md#geometric-plate-sampling) for the numerical details.

## Look through a telescope, an eye or a display

Choose **Observer…** from the optical bench. It takes a snapshot of a completed plate or wave output. Choose **Source photo** to bypass that rendering, or **Point lights** to try an experiment without loading anything. Observer settings are temporary. **Save PNG** saves the current view when its calculation finishes. **Back to bench** returns to the same project.

* **Telescope** shows the opening, the response to a single point, and the image formed from all the points in the scene. Try **Webb-like**, click a hexagon and move **Piston** to 137.5 nm. At 550 nm that segment now returns light half a cycle out of step. Compare it with **Remove selected segment**. Under **Custom outline and surface**, try a triangular cut and X trefoil, then rotate the pupil. Use **Sample at λ / 3D** with the square test image to see a similar diffraction scale at a different diameter.
* **Human eye** starts with a partly closed pupil. Compare **Open eye**, **Squint** and **Narrow slit**. A horizontal slit spreads light vertically. Turn the lashes off to isolate the lid effect. Try a little defocus or cylinder and rotate the axis. Increase EV for faint spikes. Disable **Compensate aperture loss** to see dimming as the lid closes.
* **Pixel microscope** starts on the last completed observer image when available. Switch to **Rendered image** to examine the detector directly. Choose **Fit display** for the whole panel, then scroll over a detail to zoom about the pointer. Drag to pan or click the overview to inspect a region. **Inspect** shows 16 logical pixels across for ordinary images. At low magnification, raw emitter sampling can show strong moiré or lose an entire primary. **Average fine detail** optionally averages 12 positions in linear light when emitters become small. Compare stripe order with diamond RGBG on a colored edge. Pitch calibrates the physical distance shown. Increase the grid to export a more densely sampled crop of the emitters.

Try **Sharp RGBY** on yellow and blue areas and move **Yellow share** between zero and one. The yellow stripe lights only where red and green are both present. Compare **OLED RWBG** on a white highlight. For vintage displays, compare **CRT dots**, **CRT slots** and **CRT grille** on the same crop. Narrow **Beam FWHM** for more visible scanlines, then vary **Triads / pixel** to change the mask density independently. **Green CRT** and **Amber CRT** simulate single-color terminals.

**Broadband** takes five wavelength samples per channel. Use the faster three-color setting while moving sliders. The [model notes](optical-models-dev.md#observer-and-display-sampling) explain which effects these previews approximate.

### Light up the ray diagram

Choose **Layouts → Ray paths → White beam · high dispersion** and enable **Glow**. Rotate the flint prism and watch the spectrum and internal reflections move. Turn Glow off to return to the standard grid. The effect is a session display preference. It can increase drawing time and change the wavelengths available for ray picking. It leaves the saved optical design and detector calculation unchanged.

## Refocus a light field

Choose **Photo light… → Light field…**. The example has 25 cameras and two transparent resolution charts, each with a different polarization. Choose **Near +10** to sharpen the orange spokes, then **Far −10** for blue. Click a spoke and look at **Parallax**. Each horizontal strip follows one camera along the same row of the subject. Drag along a feature from one strip to another. Its slope sets the focus depth. Use **Y** for the other direction. A repeated pattern can suggest several slopes. Check the gold guide against a unique edge.

1. Switch between **All** and **One view**. Drag across the camera positions with **One view** to see which chart moves farther.
2. Choose **Disk**. Move the circle and change its radius. Closing it normally gives greater depth of field. Sparse measurements can leave separated copies of a defocused feature.
3. Choose **Analyzer** and sweep from 0° to 90°. The charts have opposite elliptical polarization. **Circular** shows the sign and relative strength of V.
4. The default reading is mean radiance from the selected views. Enable **Integrate projected solid angle** to include the change in collected power as the pupil closes. The scale requires calibrated linear radiance and accurate view spacing.

### Bring registered views

Use **Views**. Open a complete `.lsclight` file or start a **New empty array**. Set the columns and rows. Cameras must be uniformly spaced and registered to a single reference plane. Rectify the photographs, match exposures and put their Stokes axes into a common source convention before import. An ordinary sequence shot while turning a handheld camera will generally need external calibration.

- In **Pupil** mode, set the camera distance from the reference plane and the horizontal and vertical center-to-center spacings in mm. **Center** is the midpoint of the array relative to the optical axis. **Reference pitch** is mm per pixel on the reference plane.
- In **Slopes** mode, supply parallel views. The spacing and center are dimensionless changes of lateral position per unit forward distance. Both modes use x right and y down. One row assumes that the radiance is constant over unobserved vertical directions. One column makes the analogous assumption for horizontal directions.
- Select a slot. Drop individual images or RGB Stokes maps, or add the current Stokes plane. For a single RGB image containing a regular grid of views choose **Split RGB contact sheet** before opening it. Omit borders. The importer reads rows from top to bottom and columns from left to right. Drag between positions in the overview to exchange views. Resizing preserves row and column coordinates inside the new bounds. **Undo views** restores a previous arrangement, calibration or import, including cropped rows. **Redo views** reapplies the edit. The first individual view replaces the demo.
- RGB views assume unpolarized emission. A stack of measured linear maps assumes zero V. All views must have matching dimensions and polarization provenance. Use the linear input option for already linear integer data.

### Send the result to an apparatus

**Use angular rays** lets the geometric camera sample a different view for each source position and actual launch direction. All recorded views participate. The real entrance pupil selects the rays and the **Disk** in the refocus editor affects only the flat preview. Rays outside angular coverage have zero weight. Set the emission cone wide enough to cover the pupil and keep the source at the calibrated height. Other optical elements, including an analyzer, act on these rays. Use the detector inspector to follow the contributions back to the source.

**Build 1:1 camera** replaces the apparatus with a 70 mm thin lens 140 mm from the sample. For the two-depth demo, try a lens-to-plate distance of 151.67 mm for the near chart or 131.25 mm for the far chart. These values follow from the thin-lens equation at object distances of 130 and 150 mm. **Section**, the scalar hybrid camera and the source picture use a flat preview. **Use focus plane** sends the reprojected Stokes image to all photo sources. **Use in 4f** treats the refocused pixels as independent emitters. Neither operation infers mutual phase. Under **Export**, save the complete views for later refocusing or a single Stokes plane before the virtual analyzer. For an RGB picture use the PNG command.

## Measure polarization from a stack

Open **CPL capture…** or **Photo light… → Measured linear…**. Try **Car window** or **Load sample** for the [bundled four-exposure scene and attribution](../crates/clip-workbench/assets/optics/README.md). The sample itself is 640 × 640. Your files retain their native sampling within the [input limits](optical-models-dev.md#data-and-computational-costs).

1. Use a stationary camera, still scene, fixed focus, exposure and color development. Supply matching original dimensions. For a photographic circular polarizer the linear analyzer must face the scene. Its camera-side quarter-wave plate does not measure incident circular polarization.
2. **Linear · 4** starts with 0°, 45°, 90° and 135°. Zero is the first analyzer orientation. Supply three to twelve readings and enter actual angles under **Calibrate frame**. **Reverse analyzer and retarder angles** changes the angular sense. Check **sRGB** or **Linear** for integer data. Floating-point input and developed RAW are linear.
3. **Full · 6** retains the four linear readings and adds two through a quarter-wave retarder at 45° **before** the analyzer, analyzed at 0° and 90°. Enable **Solve for circular V** for another calibrated sequence spanning all four Stokes coordinates. Enter the measured fast axis and RGB retardance in degrees. At least four independent rows are needed. Extra linear analyzers alone cannot recover V.
4. Enter each relative exposure, pass transmission, blocked-to-pass intensity ratio and per-channel linear black level. **Match opposing exposures** estimates relative gains only for the standard linear four-shot sequence. Calibrate the **Clip level** and **Noise RMS** for the recorded linear input.
5. Enable **Align subpixel translations**, optionally **Refine rotation up to 3°**, then inspect overlap. Adjust X and Y in original pixels, rotation and scale per frame. A global transform cannot repair parallax or scene motion. Use **Preview fit** while adjusting and **Fit original pixels** when ready. The reconstruction crops to a shared valid area. Check the reported dimensions before exporting.
6. Click the image to inspect one pixel. Choose a color or luma and compare readings, model predictions and residuals. Drag the virtual analyzer through the sinusoid or change **Analyzer**. **Minimum** and **Maximum** use a different angle at each pixel. A real single filter corresponds to the global **Virtual CPL** angle.
7. Compare **Consistency**, **RMS residual**, **RGB confidence**, **Warnings** and **Apparent motion**. An exactly determined system can fit noisy data perfectly. Redundant readings help detect inconsistency. Clipping, darkness, motion, conditioning and other problems can all limit a measurement. Confidence is a diagnostic estimate, never a calibrated probability. **Suppress unreliable polarization** scales the polarized components by confidence.
8. **Use as source** sends light before the virtual analyzer. **Use and add polarizer** also inserts the selected analyzer. **Use in 4f** starts with independent Stokes emitters and ideal lenses. **Single photo** returns to the ordinary image.

A linear fit explicitly assumes V = 0. A full fit estimates V from calibrated observations. A downstream retarder can generate circular polarization from either source. A simulated detector map is labeled as generated and retains its input origin when available. The Stokes archive stores the map and its metadata.

### Practice on a known input

Open **Virtual capture** above the frame list. A trial replaces the open stack. Save any work you want to keep. Try these steps.

1. Choose **Bracket 12** and **Shoot chart**. The wheel spans the Poincaré sphere. Its center has positive V, its middle ring is linear, and its rim has negative V. Turn the virtual analyzer. The lobes on the middle ring follow it. The center and rim remain equally bright.
2. Examine the four columns to the right. From left to right their states are unpolarized, horizontal, +45° and positive circular. Each step down gets brighter. Compare **Input CPL** and **Virtual CPL** at the same angle. Click a bright patch and read the differences from the known input.
3. Compare **Warnings**, **Recovered RGB** and **State error**. Each error channel shows the length of the difference in I, Q, U and V, multiplied by ten for display. Turn off **Refit without clipped readings**. See how the highlights change even though the twelve frames are identical.
4. Reshoot with **Linear 4**. The circular column can agree with every linear analyzer and still show a large state error. Try **Full 6** at 0.25× to avoid saturation. V becomes observable with the two additional retarder measurements.

**Shoot open map** uses the current capture result, including an imported Stokes file. **Shoot bench source** takes the applied Stokes image at the entrance. For the end of an apparatus, first send the simulated plate to the source or open its Stokes file. The trial averages to a maximum 960 × 640 grid before generating virtual sensor readings. **Current calibration** tests your own analyzer and noise settings on this common grid. Change the seed for an independent noise realization. A capture file retains the simulated readings and their origin. The incident comparison image stays with the live trial.

### Inspect uncertainty and recover highlights

Set **Noise RMS** to the standard deviation of a registered linear reading after any gain matching. Estimate it from repeated exposures of a stable patch. **Calibrate frame → Noise RMS multiplier** adjusts it per color for that frame. Twice the standard deviation gives one quarter the fit weight. A reference RMS of zero disables uncertainty estimates while keeping relative weights.

Click a pixel, choose a channel and open **Fit uncertainty · 1σ**. The shaded band follows the raw fitted analyzer curve. The source can differ after physical projection or suppression. Near zero intensity or polarization, a small fluctuation can swing a derived angle by many degrees. The inspector hides poorly determined quantities. Check **Reduced χ² RGB** when there are spare readings. Large values can signal motion, calibration problems or underestimated noise.

To cover glare, include shorter frames with known relative exposures. At each angle try a normal exposure and one at a quarter of the time, with all other settings fixed. Enter gains of 1 and 0.25. Set **Clip level** to the sensor limit in recorded linear units. Enable **Refit without clipped readings** and compare **Warnings** with **Recovered RGB**. A lit color in the recovery map has enough independent measurements left to refit. A minus sign in the readings table marks the colors excluded for that row. A dash in the consistency readout means there was no extra reading to test agreement. Check **Fit original pixels** before judging small highlights because each preview pixel retains the peak of its entire footprint.

### Save a measurement or reuse an instrument

Under **Capture file**, save a `.lsccapture` to keep the original pixels in each active slot, along with their angle, exposure, retardance, alignment and reconstruction settings. Saving also works with gaps in the sequence. Check which slots are active first. The file contains the exposure labels and image data. For RAW inputs it contains developed linear RGB. Keep the original camera files to change development.

Drop a capture onto the bench or use **Open capture…** or **Paste capture**. A stack with pictures replaces the current stack. The workbench recalculates registration and the fit, so you can inspect individual readings, change the calibration or try a different crop. Choose **Fit original pixels** for a full-resolution result.

Select **Save settings only** to make a small instrument file without any pictures or their labels. Opening this file keeps your current photos and changes the active slot count. It also loads manual alignment corrections. Reset these if you changed the camera setup. In Files, click a slot on the contact sheet to check its angles and RGB calibration before importing.

## Evaluate a camera

Choose **Full field → Image quality** on a straight photo layout such as a cemented doublet. **Geometric** shows ray spots. **Hybrid · wave PSF** builds a sampled pupil from the same assembly. Choose a vertical, horizontal or diagonal field, then change field position, wavelength and pupil grid. Compare at increasing density, especially when the pupil clips.

| Page | Question |
| --- | --- |
| Point spread | How broad is the diffraction pattern, and how much energy falls inside a chosen radius? |
| Pupil & OPD | Where is the pupil vignetted and how much residual wavefront error remains? Which Zernike modes describe it? |
| Jones pupil | Where do the two input polarizations focus, and what can a rotated analyzer recover? |
| Transfer | How does modulation and phase transfer vary by frequency and direction? How does the active pixel area change it? |
| Field & focus | How do the PSF and modulation change across the field and through focus? |
| Ray fans | Where do transverse and longitudinal ray errors change across the pupil? |
| Image comparison | How do geometric, diffraction-limited and aberrated responses compare on the same target or photo center? |

The first **Strehl** value estimates the peak between detector samples. Hover it to read the spot displacement from image center. The sampled ratio and the survey plots use the brightest discrete pixel. Both compare against a flat wave with the same pupil amplitude. A large discrepancy calls for a closer look at sampling.

**Virtual shift** explores focus without editing the assembly. **Min RMS focus** fits a shift that reduces pupil-weighted wavefront error, with piston and tilt removed. This optimum may differ from the sharpest geometric spot or maximum contrast at a particular frequency. **Move plate here** applies it to the bench. **At plate** restores the physical observation plane.

In **Optimize** or **Tolerances**, choose **Spot radius**, **RMS WFE** or **MTF**. For wave objectives set the wavelength and pupil density and add up to five field probes. Object coordinates are in source half-heights. The frequency axis at 0° is horizontal. Choose MTF in line pairs per mm and optionally include square pixels. A frequency above the sensor Nyquist limit can still have optical contrast before sampling. It cannot be uniquely recorded by that sensor. Inspect the higher-density verification before applying an optimization. The main bench preview stays geometric. To try the new prescription with diffraction, return to **Image quality → Hybrid camera**.

### Split and inspect a polarized focus

Choose **Layouts → Polarization → Polarization split focus**. The bench opens **Jones pupil** with circular input and an editable wave plate just behind a thin lens. The plate leaves one axis nearly unchanged and adds a phase ramp to the other. Look for two bright spots in **Total · I**.

1. Set the analyzer axis to **+45°**, then **−45°**, with zero ellipticity. Each setting passes a different spot. Drag the selected wave plate’s **Delay at edge ±** toward zero and watch the spots approach one another. **Bypass** gives a useful reference.
2. Choose **Pupil matrix → Phase**. Each tile names the input axis followed by the output axis. The phase ramp is easiest to see when the wave plate’s fast axis is at 0°. Switch to **Spot matrix** to see where each component arrives. **Scale each** helps find faint leakage in the intensity view.
3. Click either lobe to pin a coordinate. Expand **Local Jones and Mueller matrices** to inspect the complex response, ellipse, sphere and Stokes transformation there. **Spot & Stokes** colors the linear axis by hue and degree by saturation. Orange-red and blue show opposite signs of V. **Transfer after analyzer** measures the analyzed spot.
4. Change the point state using the presets or **Edit source on the sphere**. If the active photo has a Stokes map, **Photo pixel** borrows the local polarization at the chosen field position. It normalizes intensity to one. The map’s R, G, B and luma choices are independent of the wavelength used for this probe.
5. Export **point.lscstokes** for the total monochromatic response before the analyzer. From a matrix tile, **response.lscfield** preserves both output components for the selected input axis. Use the displayed pitch and plane when reusing fields.

**Flat path** removes the residual geometric wavefront error. It leaves phase from the wave plate and coatings in place. Check the sampling indicators below the maps and increase **Pupil grid** when interpreting sharp phase gradients.

### Compare a whole photograph

Choose **Hybrid camera** and try **Spoke chart** or the shared **Photo**. A grid of pupils samples different positions across the object. Wide fields can have very different center and corner detail even when the on-axis focus looks good.

1. Start with the default 1:1 thin lens. The rear view reverses the photograph vertically. The geometric view projects rays. Flat phase keeps the pupil aperture, vignetting and image mapping while removing local wavefront error. Diffracted includes the measured optical path differences. At best focus the two wave views should agree for this lens.
2. Switch to **Split**, pick **Flat phase**, then change **Shift** by a few micrometers. Drag the divider, pan away from the handle or hold Space to see the rays. Changing **Display** alters the brightness of all three previews without changing the linear measurements.
3. Click a detail on the plate. The crosshair follows the corresponding object position in all views. **Field points** marks the measured pupil centers. The coordinates use the selected **Probe** wavelength’s distortion map. Green is the initial RGB choice. Blur and color can mix several source points at one pixel.
4. Choose **Inspect … nm PSF** to measure that object point, including the current virtual focus. **Picked point** sets the field endpoint. Return to **Hybrid camera** and try **Focus here** for the nearest grid sample or **Crop here** to see the chosen area at the physical camera pitch. The crop stays on the sensor. **Whole plate** uses the chosen long edge to cover the frame.
5. Increase the grid density for rapid changes across the picture, the pupil size for aliased wavefronts or clipped diffraction tails, and the subpixel count for detector integration. **Fill** is the sensitive area fraction of each square pixel. Compare successive settings before trusting a fine feature. **Power by wavelength** separates throughput, truncated blur, sensor boundaries and inactive area.
6. Click the desired image and export a display PNG or linear floating-point TIFF. **Send to 4f** carries the linear detector image, physical width and wavelengths into the ideal relay as independent unpolarized emitters. It replaces the active high-precision source and retains the 4f mask. For frequency-dependent effects that need a single coherent field, explicitly choose an illuminated transparency.

The **Scalar** image uses one direct path for each field ray from a flat photograph. For measured or designed sources the full image and **Photo center** use floating-point intensity I directly. Even a highlight that looks white can carry detail in the linear image. The scalar model omits Q, U, V, view dependence, depth, ghosts and camera noise. A monochrome calculation uses linear luminance. RGB uses three independently imaged spectral samples. In compact windows expand **Optics & sensor** for sampling and focus, and **View** for comparison tools.

### Analyze a polarized photograph

Choose **Jones · Stokes** in **Hybrid camera**. Try **Polarization split focus** with a photo or the spoke chart. Turn on **Analyzer** and move its axis between +45° and −45° to select the two images. On a wide plate they may look identical. Use **Crop here** and a small physical pixel pitch on a detailed edge to resolve micrometer shifts.

- An ordinary photo and the chart take their polarization from the bench source. Try a gradient or weighting by highlights. A measured or designed map supplies its own I, Q, U and V in each color. The camera uses one flat view in either case. Light from separate source pixels adds incoherently.
- Click the plate and open **Detector polarization**. The ellipse, sphere and Stokes values describe the combined light before the analyzer, including contributions from neighboring object points. The projected intensity follows the analyzer. A spot outside the geometric image can still receive diffracted light.
- **Inspect … nm PSF** opens **Jones pupil** with the chosen object point, wavelength, focus and analyzer. For a map it selects the corresponding source channel and normalizes that point to unit intensity. The **PSF grid** and nearest-pupil figures on the camera page describe an unpolarized test point before the analyzer.
- Changing the analyzer or display exposure reuses all three calculated plates. PNG and linear TIFF include the analyzer. **Copy Stokes map**, **hybrid.lscstokes** and **Send Stokes to 4f** take the full floating-point state before it. The relay uses independent emitters at the detector pitch and wavelengths. **Use bench source** releases the plate. The original object stays on the camera bench.
- Inspect **Power by wavelength** for finite-grid errors. Refine the pupil for rapid matrix changes. The flat-phase image retains polarization-dependent phase from coatings and wave plates. This transverse approximation leaves out high-aperture longitudinal fields and depolarizing scattering.

### Compare sharpness across the field

Switch to **PSF grid**. The tiles follow the **object** from left to right and top to bottom. Each tile shows the local blur as seen from the rear of the detector. For the 1:1 example, clicking the upper right tile places the crosshair in the lower right of the photograph. Pick another color to follow the same object point through chromatic distortion.

- With **Spot shapes**, switch between the geometric, flat-phase and diffracted images. The corresponding spot shapes change alongside the photograph. **Width** sets a common physical span per tile. **Auto** uses about five green Airy diameters for a circular pupil. Each tile scales its own peak to white. Turn on **Log** to reveal the faint rings. Use **Throughput** to compare actual transmitted fractions.
- Try the cemented doublet with a smaller front stop and a 5 × 5 field grid. Select **MTF horizontal** and set 40 lp/mm. Read a tile as the fraction of sinusoidal contrast retained by the diffracted image. Compare with **MTF vertical** to see orientation dependence. **Pixel area** includes the sensitive width of the current detector. A whole-plate preview can have much larger pixels than a sensor crop.
- **Sampled Strehl**, **RMS wavefront** and **Best focus** help distinguish aberration from a curved focus surface. Best focus gives an offset from the physical plate in mm. **Red–blue shift** measures the separation of the two fitted image positions in µm. The numerical maps always describe the actual pupil. A slash marks missing data and a gold dot flags an undersampled phase. Hover a tile for units and details.

### Design around a point of interest

1. Pick a pupil or a detail in a photograph and choose **Pin for study**. Pin up to five points. To set a specific MTF axis, frequency or sensitive area, pin from that MTF map. Try one red and one blue point or pin the same point at several **Shift** values.
2. Open **Study points**. Review the object coordinates, offsets and wavelengths. Choose **MTF** or **RMS WFE**, then **Use in Optimize** or **Use in Tolerances**. This replaces the study’s probes, leaving the apparatus unchanged. The grid density at handoff applies to all probes. You still choose which variables to vary and when to run.
3. Adjust each probe as needed. **Share probe settings** applies the first point’s wavelength, focus offset, sensitive area and polarization to all probes. Uncheck it to use the separate settings again. A picked detector keeps its pitch and fill fraction, including the whole-plate sampling pitch. **Use camera pixel** ties the calculation to the camera pitch with full fill. A plate offset follows the plate in every trial.
4. Compare individual results alongside the weighted mean in Optimize or the worst field in Tolerances. Weights apply only to optimization. If a phase map is undersampled, increase the pupil density or optimize the wavefront error first.

### Optimize contrast through an analyzer

Open **Polarization split focus**. Choose an **Unpolarized** point and **Linear S** for the analyzer. Open **Transfer after analyzer**. Choose **Vertical MTF**, set **Measure** to 79 lp/mm and select **Pin for study**. The pin includes the normalized incident polarization, analyzer, field, wavelength, offset, pitch and fill. The source and analyzer in a probe stay fixed while the apparatus changes. In the camera’s PSF grid **Pin unpolarized PSF** takes the reference point without an analyzer.

1. In **Study points** select **MTF → Use in Optimize**. Under **Jones pupil**, set **Min. transmission** to 0.49. **Optical only** isolates the lens and wave plate. You can also choose a sensor pitch and repeat the experiment.
2. Choose **None** in **Adjust within ±**, then enable the wave plate’s **Axis** with ±45°. Run **Optimize**. The initial two lobes almost cancel at this frequency. Rotating the wave plate can put one lobe through the analyzer and restore most of the contrast. Compare **Probe power** with the MTF. The geometric preview alone cannot show the interference within the pupil.
3. Review the proposed axis and apply it if desired. Go back to **Jones pupil** to check the result. Alternatively send the probes to **Tolerances** and vary the axis and delay around their nominal settings.

The transmission threshold is the fraction of input power that must reach the detector after analysis. Complete extinction makes normalized contrast undefined. A trial that misses the threshold is invalid. **RMS WFE** uses the residual geometric optical path even for Jones pupils. Phase from a patterned wave plate can strongly affect MTF with no change to this error.

## Save and exchange optical data

Choose **Save JSON…** for a reusable apparatus. It keeps wave settings, procedural masks, drawings and source design. When you reopen a JSON layout, supply the pictures, fields or calibrated inputs separately. A layout remembers the image mask settings. A matching `.lscmask` carries the actual pixels.

Choose **Portable…** to take the experiment and its input data to another machine.

1. Check the inventory. It starts with just the images, maps or complex field used by the current view. A programmed resolution target, for example, leaves your previous photograph out of the file.
2. To compare engines, check **Include both ray and wave inputs**. For further painting or estimation, check **Include source-editor photos and maps**. These choices can include private pictures. The menu shows the image sizes and total sample bytes.
3. Choose **Save LSCBENCH…** or **Copy project**. The destination bench can use **Open…**, a file drop or **Portable… → Paste project**. Files shows a small input preview when available. Reopening computes the result again.
4. **Swap back** exchanges this project with the previous setup, including its photo and layout history. Only one previous setup is retained. If you edit the layout or replace an input while opening a project, choose whether to keep your edits or install the incoming project.

A portable project retains the active reconstructed Stokes values. Save a separate `.lsccapture` to refit the original exposures or inspect their residuals. A source editor that estimates neural depth still needs its local model. Cached previews, optimization runs and unrelated studio sessions stay on the original machine.

| Transfer | Preserved data | How to use it |
| --- | --- | --- |
| `.lscbench` | Layout with selected source, detector, image mask and optional authoring data | **Portable…** lists the inputs and lets you copy the complete project. |
| `.lscfield` | Complex scalar or two-component Jones amplitudes, wavelength, grid pitch and plane label | **Inspect** a coherent plane and save or **Copy field**. Choose **Complex field** to reopen or paste. |
| `.lscstokes` | Floating-point RGB I/Q/U/V, source origin, optional pitch and simulation metadata | Save a measured or authored map, or export a simulated detector before its viewing analyzer. Open or paste in capture. |
| `.lsccapture` | Native analyzer exposures with instrument settings, or settings only | **Capture file** saves, opens and copies a stack. Files shows the recorded exposures before alignment. |
| `.lsclight` | Registered angular views, array calibration and reference-plane pitch | **Photo light… → Light field… → Views** opens the array. Files previews one labeled central view and copies the whole stack. |
| `.lscmask` | Procedural mask, expression, pair midpoint, strokes, optional image with placement, polarization axes and delay | Use **Mask files** to open, copy or paste. Files shows a polarizing mask under +45° linear light at 550 nm. |
| PNG, **Copy view**, image studio | Tone-mapped display pixels | Edit a visible result or turn it into an image mask. A display copy cannot recover field phase. |
| Native linear TIFF | Three channels of 32-bit floating detector values | Reuse linear irradiance without the display curve. |

Drop an optical file on the bench to open it. The standalone file manager can inspect these types directly. The typed clipboard uses the same encoding as the files. Above its size limit, save a file. Optical coordinates and wavelength are retained by the optical formats. Ordinary RGB editors operate on a displayed copy. The studio handoff keeps the scale for returning pixels to the mask editor.
