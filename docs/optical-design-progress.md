# Optical bench implementation and verification

For the wave, hybrid, material and polarization extensions, see the [hands-on guide](optical-wave-lab.md) and [numerical checks](optical-models.md#validation).

All additions use the editable bench layout. Keep old projects readable and retain the fast meridional diagram for day-to-day editing. Check off a section after testing the integrated feature.

- [x] **Full-field imaging** — trace a two-dimensional pupil in 3D, render a spatially varying blur map, support shaped stops, anamorphic optics, bokeh and depth from Depth Anything 3.
- [x] **Image quality** — field spots and point spread, contrast transfer, through-focus, field curvature, distortion, vignetting and aberration diagnostics from the actual scene.
- [x] **Lens geometry** — searchable dispersion catalog, independent faces, conics and aspheres, cylinders, cemented assemblies and movable groups.
- [x] **Optimization** — choose adjustable variables, bounded targets, background search, before/after review and undoable application.
- [x] **Ghosts and coatings** — Fresnel reflection paths, identify contributing surfaces, single, multiple and editable coating layers, flare, scatter and barrel reflection.
- [x] **Spectral imaging** — 3/9/31/81 wavelengths, spectral filters and illuminants, birefringence, polarization and thin films. Document the assumptions behind reconstructed RGB spectra.
- [x] **Camera** — sensor area and sampling, color filter patterns, optical low-pass, noise, exposure limits, quantization, demosaicing, white balance and color.
- [x] **Tolerances** — individual sensitivities and seeded Monte Carlo variation of placement, angle, curvature, thickness and glass with yield and image-quality distributions.

## Checks

- Test analytic and limiting cases and regression-test old layouts.
- Exercise the controls and review rendered workbench captures for ordinary and polarization photos. Keep screenshots out of the repository.
- Verify formats, static analysis, the release application, tests, projected image correctness and the remote branch.

### Geometry checks

Catalog coverage, analytic spherical normals, paraboloid sag, cylinder orientation, invalid geometry, movement and old layouts have tests in the bench modules. The cemented flat-plate test checks power in both directions against three interfaces. The preset test loads and projects every assembly. Reviewed the doublet in a 1920 × 1080 release build and moved the first glass selector into the face sequence.

### Full-field checks

Off-axis rays meet at the inverted 2f conjugate. A point image checks output orientation, defocus with a depth map and cancellation. A rotated four-blade pupil checks both area and axis ratio. The 1080p release build produced depth-dependent images from the synth photo and measured car-window CPL source with the installed DA3 model.

### Image quality checks

The focus solver recovers a deliberately displaced 2f receiver. Tests check normalized DC contrast, diffraction cutoff, defocus, distortion and off-axis falloff. Inspected the 1080p diagram and intensity views on the ideal lens and cemented doublet.

### Design studies

A displaced plate returns to focus without changing the locked lens. Repeated seeded trials agree, cancellation stops the job and the reported worst sample has a nonzero error. The 1080p doublet check showed a proposed plate shift with a smaller worst spot, then a 250-draw yield study with ranked sensitivities.

### Coatings and ghosts

Checked bare and quarter-wave Fresnel limits, multilayer power conservation and the ordered double-bounce path and power of a flat slab. Inspected the doublet's three pairs and isolated a rear-to-front ghost in the 1080p release preview.

### Spectral checks

Tested per-channel normalization in all four modes, the warm illuminant's red/blue ordering, a crossed analyzer with finite leakage and a half-wave material sample. Checked the 81-band synth preview and transmission editor in the 1080p release build.

### Sensor checks

Verified all four Bayer phases at edges and corners, quantization and saturation, native versus grouped sample dimensions, and seeded noise. Inspected the fitted 35 mm photo and a native-pitch RGGB crop in the release application.

### Integration checks

Combined sensor, spectrum, coating and stray-light settings are covered by an end-to-end layout round trip and photo render. Malformed sensor, spectral and ghost parameters are rejected. A legacy fixture omits the new fields. The workbench library passed 701 tests with 12 ignored, including 44 optics tests. The architecture comparison against the starting commit no longer flags any optics functions. It still reports existing crop logic in a studio module whose only change is re-exporting the shared depth function, and dependency cycles in unchanged Python files.
