# Optics, waves and the local sky

These Science tools work offline. Satellite predictions use two-line elements you supply.

## Optical bench

Drag the numbered handles, or select a component and type its coordinates in millimetres. The bench uses screen coordinates, with positive Y down. Choose a photo, a parallel beam or a point source. For a virtual image, try placing a positive thin lens less than one focal length from a point source. The dotted extensions show how the outgoing rays appear to diverge.

The initial photo and receiving plate are each 140 mm from a 70 mm thin lens. Hover over the source photo to follow one row through the lens. Drag the plate toward the lens to defocus it, then choose **Move plate to focus** to put its center back at the real central image. Add an aperture close to the lens and reduce its opening to trade brightness for a narrower blur. Dropping a photo on the bench replaces the source. Lens distortion and the bench share the original photo.

The diagram shows representative rays immediately. During edits the plate renders a live preview using 112 samples per row, or 56 for glass and prism setups. It skips intermediate positions when dragging outpaces rendering. After 120 ms without edits, a background job refines the latest view using 896 samples per source row at up to 960 × 640 pixels. Each horizontal position is an independent vertical section through the same cylindrical optics. This gives a vertical flip at unit magnification without reversing left and right. The plate height controls the vertical field shown in the preview. Colors accumulate in linear light. Single wavelength uses one refractive index for all three color channels. The received fraction counts traced paths, including blocked and missed rays in the total. Brightness is relative to the starting setup. This model omits horizontal blur, diffraction and sensor response.

- Thin lenses change the paraxial slope. Mirrors use specular reflection at a circular surface. Symmetric thick lenses and triangular prisms use surface intersections, vector Snell refraction and total internal reflection. A ray terminates at an aperture blade, a lens rim or after 32 surface interactions. Glass solids must be disjoint, with the source in air. The model follows one transmitted path, without reflections from partially transmitting surfaces or polarization.
- The refractive index uses wavelength in micrometres in the three-term Sellmeier equation. The coefficients come from [SCHOTT optical glass data](https://refractiveindex.info/download/data/2012/schott_optical_glass_collection_datasheets_dec_2012_us.pdf) including [N-SF11](https://sydor.com/wp-content/uploads/SCHOTT-N-SF11-Optical-Glass.pdf) and [Malitson’s fused silica measurements](https://refractiveindex.info/?book=fused_silica&page=Malitson&shelf=glass).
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
