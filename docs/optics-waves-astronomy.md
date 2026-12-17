# Optics, waves and the local sky

These Science tools work offline. Satellite predictions use two-line elements you supply.

## Optical bench

Drag the numbered handles, or select a component and type its coordinates in millimetres. The bench uses screen coordinates, with positive Y down. Choose a photo, a parallel beam or a point source. For a virtual image, try placing a positive thin lens less than one focal length from a point source. The dotted extensions show how the outgoing rays appear to diverge.

The initial photo and receiving plate are each 140 mm from a 70 mm thin lens. Hover over the source photo to follow one row through the lens. Drag the plate toward the lens to defocus it, then choose **Move plate to focus** to put its center back at the real central image. Add an aperture close to the lens and reduce its opening to trade brightness for a narrower blur. Dropping a photo on the bench replaces the source. Lens distortion and the bench share the original photo.

### Photographic effects

Choose **Layouts → Image FX** to experiment with the current photo. Each layout selects a component you can adjust straight away. Layouts keep your choice of **Section** or **Full field**.

- **After the rain** sends daylight through a grating above the main lens path. Drag the grating vertically to move the lamp and grating together, or change the groove density to spread the rainbow.
- **Three-strip print** combines three projections through dichroic splitters. Move the selected source along X by a fraction of a millimetre to shift the blue image against the other two.
- **Oil slick** puts two graded wave plates between polarizers. Change the retardance gradient to stretch or compress the colored bands.
- **Carbon relief** stacks a positive slide and an offset negative. Move the negative through Y = 0 to reverse which edges catch the light.
- **Midnight matinee** projects a warm reflection over a cool negative. Adjust the splitter to balance the two exposures, then try bypassing the slit mask at the intermediate image.

Click a component on the diagram to edit it. Tab and Shift+Tab cycle through components, including overlapping or bypassed parts. For a simple tint, choose a swatch or drag the hue strip and the OKLCH plane. Lightness increases upward. Chroma increases to the right up to the sRGB limit for the current hue and lightness. Graduated filters have separate top and bottom colors.

### Comparing the receiving plate

**Flip output vertically** turns an inverted image upright for comparison. Saving a PNG also applies the flip. **Side by side** keeps both photos in view and lets you hover over the source to trace a row. In **Slider**, drag the divider to reveal the source on the left and the plate on the right. **Blink** shows the plate until you hold Space to see the source. Scroll over either photo to zoom, drag to pan and double-click to fit both. The views share a scale so changes in plate height and magnification stay visible.

Use the **Plate** menu next to zoom to set the final render size. The default limits the longer edge to 960 pixels. **Source** uses all pixels in the loaded image. A quick preview runs during edits. The progress bar counts work within each stage, including source rows in Section, pupil samples in Full field, lamp rows and sensor processing. **Save PNG** becomes available when the final render finishes. A simulated sensor can change the exported dimensions through cropping or binning.

### Measuring polarization from photos

Open **CPL capture** and choose **Car window** to try the [four-angle OPID example](../crates/clip-workbench/assets/optics/README.md). Compare **0°** and **90°** on the side window, then drag the virtual CPL through intermediate angles. **Use and add polarizer** puts the measured source and an analyzer at that angle on the bench. **Use as source** leaves the analyzer out, useful when a layout already has one.

1. Keep a photographic circular polarizer on the lens. Use a tripod, a still subject and fixed focus, white balance and manual exposure. Avoid clipped highlights. Take the first frame at any orientation, then rotate the ring another 45° in the same direction before each of the remaining three shots. No unfiltered frame is needed.
2. Open the four matching photos in order or drop them one at a time. Use **sRGB** for ordinary JPEGs and **Linear** for linear RGB exports such as PNG or TIFF. Develop camera RAW files with the same settings first. The four-photo reconstruction works at up to 960 × 640 pixels. Alignment corrects small translations and crops to the overlap. It cannot undo camera rotation or moving water.
3. Inspect **Confidence** for motion, clipping and inconsistent exposures. **Match exposures** estimates four global gains from opposing pairs. Leave it off for locked exposures. Suppression reduces the polarized fraction in unreliable areas. **Reverse rotation direction** exchanges the diagonal readings.
4. Hover to read the strength and axis. **Minimum** and **Maximum** choose an analyzer orientation separately at each pixel. The virtual CPL uses one angle across the photo, like a physical filter.

The first shot defines zero. For each linear RGB channel the bench estimates total intensity from the mean of the two opposing sums, Q from 0° minus 90° and U from 45° minus 135°. Circular polarization is unmeasured and assumed zero. The diagram combines each row’s polarization while the plate uses individual pixels. These measurements replace the synthetic polarization controls on all photo emitters. **Single photo** returns to the ordinary source. Captures stay in this session and are separate from layout files.

### Full-field camera

**Section** traces a vertical slice and applies it to every column of the image. Use it to follow the beams and adjust a layout quickly. **Full field** samples both image axes through a three-dimensional pupil. Use it to judge horizontal blur, corner shading and the shape of out-of-focus highlights. The diagram above the photos always shows a section.

Both modes support the photo layouts, including folded paths, multiple projectors and stacked slides. Full field follows each split beam to the next surface and combines exposures in linear light before simulating the sensor. The back of the plate faces the viewer, so a 2f image flips vertically. Plate height sets the vertical crop. The default plate width matches the source width.

The **Image quality**, **Optimize**, **Tolerances** and **Ghosts** workspaces require one left-to-right lens train. Switching to a layout with branches returns to the bench and keeps rendering the photo. Beam-only layouts still show a diagram.

Try moving the receiver off focus, selecting **Blades**, and rotating a four-sided aperture. **Height / width** squeezes it before rotation. Light through smaller openings drops with area. Compensate with plate exposure. A cylinder changes focus along only one axis. Increase **Rays** to reduce grain in out-of-focus highlights.

**Depth from photo** runs the shared Depth Anything 3 model once per source. **Depth span** maps relative depth into millimetres. A pixel at **Reference** stays on the source plane, while nearer features move toward the optics. This is an inferred surface without hidden background content. It cannot recover absolute distance or reveal occluded objects.

The interactive preview uses eight pupil samples, then refines at the selected plate resolution. Each sample traces a grid across the photo and interpolates the landing coordinates, throughput and optionally three depth planes in linear light. Sharp caustics, extreme magnification, clipped pupils and depth edges can show sampling artifacts. Pupil aiming follows the central ray through flat mirrors. Complex pupils and very narrow secondary paths can be undersampled. Each launched ray has a shared limit of 192 interactions across branches to bound mirror loops.

Prisms, custom glass and Fresnel profiles extend the drawn section across the image width. Graded-index glass approximates horizontal drift along its curved section path. Auxiliary lamps without slides add the same vertical light pattern in both modes, as in **Ember leak**.

### Image quality

Choose **Full field → Image quality**. The nine spots follow the object plane from its center to an edge or corner. All frames use the same scale, centered on their own energy centroid. Select a spot for the contrast and focus plots. Switch to **Point spread** for a binned intensity view. The measurements use the nominal source plane and the emitter settings before texture, depth and camera effects.

The RMS radius weights traced rays by power. **Focus here** moves the receiver along its normal to minimize the selected spot's variance. Click the focus curve to try any other shift. Horizontal and vertical best focus are independent minima. A tilted or asymmetric system can separate them. The edge versus inner focus figure compares marginal and central pupil zones. The coma indicator uses normalized third moments. These are diagnostics, not a wavefront decomposition.

The MTF estimate multiplies the geometric spot's Fourier magnitude by the incoherent diffraction contrast of a circular pupil with equivalent angular variance. Fine structure near the sampling floor, diffraction spikes and interference between spatially distinct paths are outside this model. Distortion is relative to the magnification in the first field interval. Throughput includes angular falloff and attenuation before cropping by the detector.

### Optimize and test a design

In **Optimize**, the plate's X coordinate starts unlocked. Check other variables and enter the maximum change allowed in either direction. A component's X is its position on the bench. R and K are signed radius and conic constant for each numbered face. Δn offsets the primary glass index across the spectrum. Bounds apply independently of drag groups.

The search minimizes a weighted combination of center and outer RMS spot radius, lateral color, distortion and penalties for lost throughput or magnification error. Optional targets constrain total source-to-detector length and working f-number through penalties. The bounded coordinate search is local and checks a denser pupil before offering a proposal. Switch between the current and proposed receiver image. **Apply changes** creates one undoable edit.

In **Tolerances**, the ± entries are independent uniform manufacturing errors. The seed repeats the same draws. The ranked list varies one parameter at a time in both directions. The histogram, median and 95th percentile use the largest RMS spot radius across five vertical object points for each valid random build. The pass rate includes invalid builds as failures. Inspect the worst valid photo without modifying the project. These studies use the nominal object plane and sampled geometric optics. Run settings apply to the current study.

### Coatings and stray light

In **Full field → Ghosts** choose a lens assembly or glass block. The surface list uses component and face numbers. Selecting a pair isolates a ray path reflecting at the later face, then the earlier face, before traveling back to the detector. The plot shows the axial source in vertical projection. The pair list ranks up to twelve double reflections by the product of their normal-incidence green reflectances. The actual plate rendering traces angles, stops and losses in both directions. Strong off-axis reflections and higher orders can be missed.

Set **Ghost gain** to 1× for the physical model. Isolating a faint ghost initially raises this diagnostic gain to 100×. Composite combines all listed paths with the transmitted image. Scatter mixes some light into a uniform veil. Barrel return adds a diffuse edge-weighted approximation from row and column energy. Neither control models a mechanical housing.

Select a glass component and choose a coating or edit up to six layers from air toward glass. Both exterior faces use the same stack. The witness graph uses the primary glass index at 546 nm. The renderer includes the actual glass dispersion. The [transfer-matrix method](https://github.com/sbyrnes321/tmm) resolves phase and polarization within a lossless stack. Separate ghost paths sum as incoherent intensities.

### Spectrum and polarization

In **Full field → Spectrum**, choose 3 for three reference lines or use 9, 31 or 81 bands spanning 380 to 780 nm. **As shot** preserves the photo illumination. Tungsten and daylight use blackbody ratios relative to 6500 K normalized at 550 nm. Select a source, solid glass or filter and drag the nine transmission points. This multiplies the tint and applies to glass per 10 mm of travel.

Each linear RGB channel approximates a broad spectral band, with Gaussian centers of 610, 542 and 460 nm. Sampling distributes the pupil budget across wavelengths, tracing each at least once per channel. Use more rays for smooth out-of-focus color. A photograph cannot distinguish all spectra that produce the same RGB values. This is an illustrative approximation, especially for narrowband sources. The quality plots and studies retain the three diagnostic lines or the selected single wavelength.

Polarizers accept a fraction of crossed light. A wave plate can use a fixed delay or material thickness multiplied by signed birefringence. The latter accounts for the refracted path length in full field and assumes constant Δn. It does not model separate extraordinary-ray walk-off.

### Camera

Choose **Full field → Camera → Simulate sensor**. Width, height and pixel pitch define the sampling grid centered on the receiving plate. Areas beyond the optical image are dark. **Fit sensor** groups sites into a bounded preview and approximates noise after binning. **Native crop** samples the chosen area at the specified pitch. This magnifies the simulated plate, whose detail is still limited by the optical render and the input photo.

Try **Mosaic** to see the color filter array before reconstruction, **Raw** to see the same readings as gray, **Linear** to inspect demosaiced intensity without a display curve, and **Output** for white balance, a 3 × 3 color matrix and sRGB encoding. The optical low-pass control splits the sample into four offset taps. The sensor model uses exposure relative to normalized white, full-well clipping, Poisson shot noise with a Gaussian approximation above 40 electrons, Gaussian read noise and a uniform ADC. Noise is repeatable for a fixed seed. This is a relative model without a measured camera response or absolute light calibration.

### Lens prescriptions

In **Layouts → Lens assemblies** start with a singlet, cemented doublet or triplet. Select the lens and choose **Edit surfaces** to enter signed radii. The reference axis runs left to right before tilt. A positive radius places the center of curvature after the vertex. Zero gives a plane. **From front** measures the axial distance to a glass interface from the first vertex. Changing the overall thickness scales those distances proportionally. The diagram shows the cemented faces and rays refract directly between the adjacent glasses.

The asphere control uses the conic base sag plus three even terms. An order 4 setting of 10 µm adds 10 µm at the clear radius and 0.625 µm halfway out. Sag and normals use the same equation. Check the thinnest section before tracing. The editor samples 65 radial positions to flag invalid conics or crossing surfaces. A horizontal-power cylinder is flat in the vertical section.

Give parts the same nonzero **Move group** number to translate them together by dragging a handle or editing X and Y. Zero leaves a component independent.

### Editing a layout

In **Layouts**, choose a category or type a search, then click a layout to load it. Drag empty space to pan, scroll over the bench to zoom around the pointer and use **Fit** to recover the whole scene. Drag the horizontal divider to give either the photo or the ray diagram more room. The inspector lists every component, including those outside the viewport. Select a handle and press Delete to remove it. Ctrl+Z and Ctrl+Y undo and redo edits, including switching layouts.

Use **Save JSON** to write a reusable layout and **Open** or drop a JSON file to load one. Layouts store up to 96 components, their optical settings, the diagram ray count and wavelength mode. The current photograph and viewport are separate. Opening a layout never reads a photo path from the file.

- **Dual exposure** combines two copies of the same photo with independent lighting, tilt, position and imaging optics. The top source controls change the first emitter. Select another emitter to edit its own mode. A photo source emits light, while a photo slide multiplies light passing through it by the positive or inverted image. Try the slide layouts with parallel backlighting.
- **Gold & blue** uses partially polarized illumination, a wave plate and a linear analyzer. Rotate the analyzer’s axis to change the result. This illustrates the [photographic effect](https://singh-ray.com/shop/gold-n-blue-polarizer/) with three wavelengths and synthetic illumination. It does not model a manufacturer's proprietary stack. **Stress colors** varies optical delay across a wave plate between crossed polarizers.
- Set the source's degree of polarization from zero to one. Axis sweep changes the orientation with height. Ellipticity ranges from linear at zero to circular at either extreme. **Weight by brightness** scales the polarized share by the square root of linear luminance, a creative assumption for highlights. [Single-image polarization estimation is underdetermined](https://arxiv.org/abs/2607.21239). These controls do not measure the original scene.
- Choose **Custom** glass for a two-term Cauchy dispersion curve set by the d-line index and Abbe number. RGB transmission specifies the fraction remaining per 10 mm, from zero to 255. The aged thoriated preset illustrates [darkening of old lenses](https://www.orau.org/health-physics-museum/collection/consumer/products-containing-thorium/camera-lens.html) with adjustable absorption and approximate dispersion. A color filter instead applies its transmission once per crossing.
- A splitter sends the chosen fraction into the reflected arm. Polarizing and dichroic splitters separate light by polarization and color respectively. A **Beam copier** deliberately duplicates energy and can send full brightness both forward and upward at 45°. The receiving plate sums independent paths in linear light. Its exposure setting can compensate for losses.

### Section model and limits

During edits the preview uses up to 112 angular samples per photo row, or 56 with spectral effects. After 120 ms without edits it refines the current view with 896 samples per photo row at the selected plate resolution. Each photo column passes through the same vertical section of cylindrical optics. This gives a vertical flip at unit magnification without reversing left and right. Single wavelength applies one optical response to all color channels. The received percentage counts launched samples that reach the plate through at least one path. A diffuser or copier can contribute light along multiple paths while counting only once per launch.

The model uses [Stokes polarization](https://pypolar.readthedocs.io/en/latest/pypolar.html) with wavelength-dependent [wave plate phase](https://doc.comsol.com/6.4/doc/com.comsol.help.models.roptics.linear_wave_retarder/linear_wave_retarder.html). It omits coherent interference between paths, horizontal blur, diffraction and sensor response. The focus readout follows the first emitter's central rays and favors the straight-through arm of a splitter. Keep glass solids disjoint and sources in air.

- Thin lenses change the paraxial slope. Mirrors reflect at a plane or circular surface. Thick lenses, prisms and glass blocks use Snell refraction, Fresnel transmission losses and total internal reflection. Partially reflected glass surface ghosts are omitted. Aperture blades and lens rims block rays. Each launch has a shared limit of 192 steps across branches to bound mirror loops.
- Search for glass by name, for example **BK7**. The catalog displays the index at the helium d line and the Abbe number. The first five material IDs remain compatible with earlier layouts. The 146 SCHOTT glasses use the three-term Sellmeier coefficients in the [CC0 RefractiveIndex.INFO collection](https://github.com/polyanskiy/refractiveindex.info-database/tree/main/database/data/specs/schott/optical), restricted to entries whose stated ranges cover the entire 380–780 nm interval. Fused silica uses [Malitson’s measurements](https://refractiveindex.info/?book=fused_silica&page=Malitson). The custom and aged materials use a two-term Cauchy approximation. Catalog selection sets dispersion. Use the transmission controls for absorption.
- The reported focus is the intersection of two rays at ±1% of the source extent. The edge shift compares it to the two extreme rays. The red–blue shift compares central rays at 656.3 and 486.1 nm. Both are projected onto X and measure longitudinal aberration for an on-axis system. Strongly tilted or clipping systems may have no single image.

## Diffraction

Drag the contrast plot to explore aperture. For an ideal circular pupil the first-minimum diameter is 2.44 λ N, where N is the f-number. The preview shows the central spot and first rings of the [Airy pattern](https://openstax.org/books/university-physics-volume-3/pages/4-5-circular-apertures-and-resolution). It lifts faint rings for visibility.

The plot evaluates the [incoherent optical modulation transfer function](https://www.foi.se/rest-api/report/FOI-R--2135--SE#page=11) at sensor Nyquist, one cycle per two pixels. The two-pixel diameter is a reference, not a hard loss-of-detail threshold. The calculation excludes lens aberrations, pixel integration and sensor processing. Full-frame equivalence scales focal length and f-number by the ratio of sensor diagonals for matching framing and approximate depth of field at ordinary distances. It does not change the exposure setting.

## Waves

The ripple tank sums coherent monochromatic phasors in units of wavelength. Each circular source falls off as 1/√r, clamped near its origin at ¼ wavelength. The display shows a slowed oscillation or squared magnitude. The polar graph samples the ideal far-field array factor, normalized to its peak. Angle zero is upward, increasing clockwise. A horizontal line of omnidirectional radiators has front/back symmetry. Changing pitch and steering can produce grating lobes. See [Analog Devices on array geometry and phase](https://www.analog.com/en/resources/analog-dialogue/articles/phased-array-antenna-patterns-part1.html).

For Doppler, both positive velocities mean approach. Sound uses speeds relative to the medium. Vacuum uses the collinear relativistic frequency ratio. Wavefront spacing is normalized. Refraction uses Snell’s law and Fresnel power coefficients at a lossless nonmagnetic interface. Angles are measured from the normal.

## Astronomy

Set the location, date and fixed UTC offset, then drag the time band. East appears on the left when looking up at the sky, and on the right on the ground-facing shadow compass. Azimuth runs clockwise from true north. Times use the chosen offset for the entire date or year, without daylight-saving transitions.

- The equidistant sky dome uses precessed J2000 stars and a schematic band about the galactic equator. Planets use [VSOP87C](https://docs.rs/vsop87/latest/vsop87/vsop87c/fn.earth.html) heliocentric positions of date minus Earth’s position. UTC approximates dynamical time. The map omits light time, aberration, stellar proper motion, atmospheric refraction and lunar parallax. The Sun and Moon reuse the existing approximate workbench ephemeris.
- Light bands use five-minute solar samples. Golden hour spans −4° to +6° and blue hour −6° to −4°. Nautical and astronomical twilight extend to −12° and −18°. The analemma samples the same clock time throughout the year. Seasonal paths use representative calendar dates. Shadows assume a vertical stick and level ground.
- Paste a recent TLE, optionally including its name, then choose **Predict passes**. Select a row to jump to peak altitude. The [SGP4 propagator](https://docs.rs/sgp4/latest/sgp4/struct.Constants.html) uses the TLE epoch. The [observer geometry](https://www.celestrak.org/columns/v02n02/) uses an approximate sidereal rotation and WGS84 sea-level position. The tool samples the local day every 20 seconds, warns beyond three days from epoch and rejects dates more than 30 days away. A geometric pass may occur in daylight or in Earth’s shadow. Very short passes may be missed.

### Star catalog credit and license

[bright.tsv](../crates/clip-workbench/src/tools/science/astronomy/bright.tsv) is an adaptation of David Nash / Astronexus's [HYG Database v4.1](https://github.com/astronexus/HYG-Database/blob/c7f7f883fe678cc7680169a50ccd7dcc49b060ce/hyg/CURRENT/hygdata_v41.csv). Both the source and this adapted table are licensed under [Creative Commons Attribution-ShareAlike 4.0 International](https://creativecommons.org/licenses/by-sa/4.0/).

The table retains 2,848 rows with a Hipparcos identifier and visual magnitude at most 5.5. The tab-separated columns are display name (proper name, Bayer/Flamsteed designation or HIP number), right ascension in hours, declination in degrees, magnitude and B−V color index (0.5 when missing).
