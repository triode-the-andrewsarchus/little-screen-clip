# Computational optics models and validation

The [wave lab walkthrough](optical-wave-lab.md) covers the controls. This document describes the quantities they report, the assumptions behind them and ways to check a result. The [numerical library](../crates/clip-optics/src/lib.rs) runs without a desktop. The [optical bench](../crates/clip-workbench/src/tools/science/optics/bench) owns scene geometry, sampling policy, images, capture and interaction.

## Light, axes and units

Geometry and path lengths use mm. Wavelengths use vacuum nm, wavefront coefficients use µm of optical path and frequency axes use cycles/mm. Convert to a common unit inside a phase. Propagation has time dependence `exp(−iωt)`, so a path of optical length `L` contributes `exp(+i2πL/λ)`. A passive complex index is `n + iκ`. Positive retardance advances the phasor of the slow component relative to the fast one.

For a ray with unit direction **k**, the stored S reference projects bench Z onto its transverse plane, using Y near the pole. P is **k** × S. The local interface basis uses S along **k** × normal, or the stored reference at a degenerate incidence plane. Incoming and outgoing rotations are evaluated separately. This is important on reflection, where P changes its tangential sense. For a bend without a mirror use the shortest rotation between ray directions. Along a curved ray parallel-transport the transverse frame. See [Mitsuba's basis discussion](https://mitsuba.readthedocs.io/en/stable/src/key_topics/polarization.html) and [polarization transport along a ray](https://arxiv.org/abs/0903.1910).

For a Jones pair `(s,p)` we store

- `I = |s|² + |p|²` and `Q = |s|² − |p|²`
- `U + iV = 2 p conj(s)`
- `DoP = R/I`, `DoLP = hypot(Q,U)/I` and signed circular fraction `V/I`, with `R = hypot(Q,U,V)`
- azimuth `atan2(U,Q)/2` and ellipticity angle `atan2(V,hypot(Q,U))/2`.

For partial polarization these are averages of the quadratic field products. The physical domain is `0 ≤ R ≤ I`. Black has no polarization direction. Circular light has no preferred azimuth. An optical element with S/P amplitudes `a,b` scales `(I+Q)/2` by `|a|²`, `(I−Q)/2` by `|b|²` and `U+iV` by `b conj(a)`. An ideal linear analyzer at angle θ reads `(I + Q cos 2θ + U sin 2θ)/2`. An arbitrary overall field phase is absent in a Stokes state. A ray's propagation phase modulo one turn and any relative S/P phase cannot, on their own, reconstruct interference between independent rays.

## Interfaces, paths and materials

For real incident and exit indices `n₁,n₂` let `c = cos θᵢ` and `d = cos θₜ` from Snell's law. The [Fresnel kernel](../crates/clip-optics/src/fresnel.rs) uses normal power flux for transmission. With `Dₛ = n₁c + n₂d` and `Dₚ = n₂c + n₁d`,

- `rₛ = (n₁c − n₂d)/Dₛ` and `rₚ = (n₂c − n₁d)/Dₚ`
- `tⱼ = 2√(n₁c n₂d)/Dⱼ`.

For each polarization `|r|² + |t|² = 1` in a lossless propagating channel. At normal incidence from air to n = 1.5 the two reflected amplitudes are −0.2 and +0.2 and each reflects 4% of the power. At `atan(n₂/n₁)` the P reflection vanishes for a bare interface. For `n₁ > n₂` the critical angle is `asin(n₂/n₁)`. At and above this angle the propagating transmission port closes. The decaying complex square root retains the total-reflection phase difference. A bare boundary has no second interface to frustrate total reflection. The [film solver](../crates/clip-optics/src/fresnel/layers.rs) does include evanescent coupling across finite layers. A coating or metal generally shifts or fills in a bare reflection minimum.

Up to six homogeneous isotropic films sit on each exterior face. List them from air to substrate and reverse the stack for incidence from glass. A metal mirror has an opaque backing. For the convention above, each film has index `n + iκ` with positive κ for absorption. The editor supports n from 0.01 to 10, κ from 0 to 20 and thickness from 0 to 5000 nm. Older projects supply zero κ. Film constants and backing indices can each vary with wavelength. The flat witness uses the primary substrate index and omits curvature, gradient and facet masking. The actual ray uses the local incidence, index and sampled normal.

For each S or P input, propagate tangential E and H from the backing to the entrance, removing the growing exponential from each layer matrix. For one-way complex phase δ the remaining exponentials are 1 and `exp(2iδ)`. A series near zero keeps grazing internal waves finite. Normalize the pair together and retain the forward amplitude factors. Subtract normal Poynting flux at successive faces to obtain each film’s absorption. A film can absorb light even above the critical angle. With glass, `R + T + ΣA = 1`. With an opaque metal replace T by absorption in the backing. This accounts for power deposited in the material, without predicting temperature. Internal-film interference survives even in the incoherent sum of ray paths. See [Byrnes on multilayers](https://arxiv.org/abs/1603.02720) and [Langevin et al. on numerical stability](https://arxiv.org/abs/2309.00654).

The ellipsometer reports `tan Ψ = |rₚ/rₛ|` and `Δ = arg(−rₚ/rₛ)` in degrees. The minus sign compensates for the reflected P convention. Δ is undefined for a vanishing component. Wrapped phase jumps are gaps on the plot. The spectrum samples 380–780 nm with a finite grid. Use the single-wavelength probe for narrow fringes.

**Split** enumerates ports. **Sample** draws reflection with probability `(Rₛ + Rₚ)/(Rₛ + Rₚ + Tₛ + Tₚ)`, then divides a surviving branch by its probability. Here R and T are squared magnitudes of the flux amplitudes. The same draw applies to every Stokes basis input at that sample. **Direct** skips partial dielectric reflections and supports the older diagnostic ghost pass. New projects default to reflected rays on the diagram, direct photographs, 192 interactions, 32 paths and a minimum fraction of 10⁻⁵. An older layout without these settings retains its original diagram policy. Work limits apply across the entire tree per launch. Cutoffs, lost branches and absorption can all reduce recorded power. Raise budgets and reduce the cutoff when testing conservation. For a lossless, parallel plate with single-face intensity reflectance `R` and all parallel beams collected, the incoherent limit is `T = (1−R)/(1+R)`. Use the etalon experiment for coherent round trips.

- Smooth, tinted and absorbing dielectric solids use real refraction plus spectral attenuation over the path. A transmission per 10 mm enters as `T₁₀^(length/10 mm)`. A semi-infinite conductor uses complex reflection and absorbs unreturned power. The default three editable metal samples are illustrative. Each backing, cemented glass element and film can instead use a [spectral prescription](../crates/clip-optics/src/fresnel/dispersion.rs).
- The supplied gold, silver and copper tables use the room-temperature measurements of [Johnson and Christy](https://doi.org/10.1103/PhysRevB.6.4370) from the [CC0 refractiveindex.info database](https://github.com/polyanskiy/refractiveindex.info-database). Each table retains 16 original samples bracketing 380–780 nm, converted from µm. A deposited film’s microstructure can change its optical constants.
- Index tables retain their knots. Formulas are evaluated at integer wavelengths from 380 through 780 nm. Both interpolate n and κ linearly and hold the nearest endpoint outside their range. A narrow resonance between knots can be missed. All input indices must stay in 0.01–10 and κ in 0–20. Opaque backings require positive κ. In glass, n must be 1.001–5 and κ at most 0.001. Glass uses the weak-absorption approximation, real n at the faces and intensity loss `exp(−4πκd/λ)` along the path with d and vacuum λ in the same units. Extra tint multiplies this factor. Thin layers use the complex index directly.
- Rough interfaces sample a visible GGX normal, scatter in that local basis and apply outgoing Smith masking. The section projects slopes into its plane. Unrecovered multiple scattering is lost. Compare [Heitz's sampling method](https://jcgt.org/published/0007/04/01/paper.pdf), [Mitsuba surface models](https://mitsuba.readthedocs.io/en/stable/src/generated/plugins_bsdfs.html) and its [rough conductor implementation](https://github.com/mitsuba-renderer/mitsuba3/blob/master/src/bsdfs/roughconductor.cpp).
- A diffuser can spread a fan, sample a cosine hemisphere or apply a Rayleigh dipole matrix in the scattering plane. The latter models a single forward-hemisphere scatter. Section weights reflect its restricted angular measure. Partial depolarization scales the polarized part at fixed total intensity.

- A uniaxial slab in air matches tangential wave vector, E and H at plane faces. Each channel is normalized to unit normal Poynting flux. In ray tracing distinguish the wave normal from the energy direction and accumulate phase using the wave vector dotted with displacement. The coherent bench propagates angular modes and couples internal reflections. The slab is lossless and omits optical activity. See [Weidlich and Wilkie](https://www.cg.tuwien.ac.at/research/publications/2008/weidlich_2007_rrbuc/weidlich_2007_rrbuc-paper.pdf) and [Ghosh dispersion for calcite and quartz](https://doi.org/10.1016/S0030-4018(99)00091-7).
- Photoelasticity uses local principal stress directions and a stress-optic coefficient times thickness and principal stress difference. Uniform loading, a planar stress tensor, pure bending and the [infinite sheet with a circular hole](https://live.ocw.mit.edu/courses/3-11-mechanics-of-materials-fall-1999/2ed676922db750766161cdd004b2270a_MIT3_11F99_airy.pdf) are thin plate models. They omit boundary effects of real grips.
- A smooth graded-index solid integrates `d(n k)/ds = ∇n` along the 3D ray with a fourth-order Runge–Kutta step, for local `n(X,Y,λ)` invariant in Z. Use smooth functions. Discontinuous index jumps require an explicit interface. See [gradient-index ray tracing](https://home.imphys.tudelft.nl/~fbociort/diss.pdf).

## Sampled wave propagation

For even side N, pitch d and width `W = Nd` the physical coordinate of column j is `(j−N/2)d`. The corresponding frequency is `(j−N/2)/W`. The same rule applies to rows. A two-dimensional forward FFT has negative exponent and factor `1/N`. The inverse reverses the sign and uses the same factor. A scalar field stores complex amplitudes, with integrated power `d² Σ |E|²`. A Jones field stores two transverse components. Add their intensities for a polarization-insensitive detector. These are scalar diffraction operators on each component. They do not enforce a high-NA vector boundary problem.

| Operation | Field action | Sampling consequence |
| --- | --- | --- |
| Fresnel | Multiply the spectrum by `exp(i k z − iπ λ z ρ²)` where `k = 2π/λ` and `ρ² = fₓ² + fᵧ²` | Paraxial, unchanged pitch. The full band fits the transfer-phase limit when `abs(z) ≤ N d²/λ`. |
| Angular spectrum | Multiply by `exp(i k z √(1−λ²ρ²))` | Same pitch. Evanescent frequencies decay forward and are dropped on reverse propagation. |
| Band-limited angular | Keep frequencies satisfying `(2z λ max(abs(fₓ),abs(fᵧ))/W)² ≤ 1−λ²ρ²` | Enforces a half-cycle transfer step in each direction. Removed power is real numerical loss. |
| Fraunhofer | Scaled Fourier transform with carrier `exp(i k z)` and output quadratic phase `exp(iπ r²/(λz))` | Output pitch `d′ = λ abs(z)/W`. The illuminated radius a should give `a²/(λ abs(z)) ≪ 1`. Check output phase sampling separately. |
| Front focus to back focus | Scaled Fourier transform with carrier `exp(2i k f)`, no quadratic phase | Output pitch `d′ = λ abs(f)/W`. Positive f uses a forward FFT. |

Both scaled transforms multiply the unitary result by `−i sign(z) d/d′`, using f in place of z for a focal transform. This preserves **integrated** power when the physical pixel area changes. At zero propagation distance the field is unchanged. See [Matsushima and Shimobaba on band limitation](https://doi.org/10.1364/OE.17.019662), [POPPY Fresnel propagation](https://poppy-optics.readthedocs.io/en/latest/fresnel.html) and the [LightPipes manual](https://opticspy.github.io/lightpipes/manual.html).

### Check the grid first

1. Keep object width constant and double the sample count. This halves d, increases the unaliased input bandwidth and may require more padding for long steps. A lens or phase screen with a step greater than π per sample needs closer spacing or a smaller illuminated area.
2. Keep d fixed and increase the window. Zero padding moves periodic copies apart. In a focal transform it gives more samples over the same frequency range. It cannot recover unsampled input detail. Propagating a periodic field in two shorter steps alone cannot remove circular wraparound.
3. Compare the central intensity, total power, fringe locations and phase on a bright line. Boundary warnings indicate that light reaches a periodic edge. A small boundary value at the final plane alone cannot exclude a return from an earlier plane.
4. Inspect wrapped phase in radians. A line cut unwraps consecutive samples by the smallest phase step and starts a new segment after darkness. Values below 10⁻²⁴ intensity break the cut. A phase difference converted to OPD uses `λ Δφ/(2π)` and inherits the unknown number of full turns. A zero is a phase singularity.
5. For a circular clear pupil the solver integrates the area of the disk in each pixel and treats the local field and lens phase as constant over that area. A partly covered pixel stores a mean **amplitude**. Its power can be less than the transmitted area. Other edges and phase jumps also need convergence checks.

The straight wave bench propagates a forward train between axial stations. A thin lens applies its quadratic phase and pupil. Thick glass uses an axial thickness screen with normal-incidence coating response and bulk loss. GRIN uses integrated axial delay. The optional material screen accepts amplitude, optical thickness, extinction, phase, axis and retardance as functions. These approximations omit internal bending and arbitrary folded returns. A crystal is treated separately. Use the geometric trace for incompatible arrangements. The folded path model below handles a different set of compatible parts.

## 4f image formation

The [relay](../crates/clip-optics/src/relay.rs) caches the object and the field reaching the mask independently of downstream edits. The ideal path uses two scaled front-to-back focal transforms. An unobstructed input `E(x,y)` gives `E(x/M,y/M)/abs(M)` times a common phase, with `M = −f₂/f₁`. The centered discrete inverse position is `(−j mod N,−k mod N)`. A periodic image has only one Nyquist bin per axis. Treat it as its own partner under inversion.

The explicit path propagates each nominal gap `f₀ + offset`, applies a finite, decentered lens with `f(λ)` and optical path aberration, then propagates to the next station. It keeps the same pitch throughout. Exact inversion and the ideal frequency ruler need the nominal geometry. A chromatic focal shift moves the true focal plane even if the physical gaps remain fixed. RGB uses three independent wavelength calculations with shared physical dimensions. For the ideal relay, display resampling aligns detector coordinates with the reference wavelength. RGB values are a sparse spectral approximation.

The optional object sheet has complex transmission h(x,y). It multiplies both components of the incident Jones field before directional illumination and the first lens. For independent object pixels, all four local Stokes parameters scale by `|h|²`. A common phase cannot change a pixel’s polarization. Mask drawings use fixed phase in degrees. A physical delay d in nm can be entered as `tau*d/nm` in the phase formula with the value of d substituted. The sheet is sampled anew at each wavelength and native render pitch. Its drawings stay separate from the Fourier pupil.

A field mask multiplies the **complex amplitude**. For a passive amplitude t, the transmitted fraction at that point is `|t|²`. A real input and a Hermitian mask preserve reality up to common phase. A complex input need not have symmetric orders. The texture selector ranks conjugate pairs in a mean-subtracted, Hann-windowed patch and refines local peak coordinates. Its off-axis prediction shifts both orders by the illumination carrier. Mask drawings occupy physical mm. An aperture passing the same spatial frequency at every wavelength generally needs different radii. Adaptive masks, including phase-only reconstruction and a spectrum-matched filter, are computed for one field and then held at that setting. A PSF calculated from such a mask describes that frozen setting.

For a fixed isoplanatic pupil h, coherent imaging sums fields and incoherent imaging convolves **intensities** with the squared impulse amplitude. The normalized PSF sums to one for a nonzero pupil. A separate gain carries throughput. The complex optical transfer function is the FFT of the normalized intensity PSF with unit DC. MTF is its magnitude and phase transfer is its argument. For a circular pupil of diameter D in air, the coherent amplitude cutoff is `D/(2 λ f)`. Incoherent intensity transfer extends to `D/(λ f)`, with normalized contrast `2(acos u − u √(1−u²))/π` at relative frequency u between 0 and 1. OTF circular wrap can corrupt a wide pupil. Leave enough empty pupil support for its autocorrelation.

**Coherent polarization** uses a Jones pupil with two orthogonal eigenstates. For a unit vector u and amplitude masks a and b, each Fourier sample sees the matrix `b Id + (a−b) u u†`. Apply the second lens to both components and evaluate a viewing analyzer by squared Hermitian projection. The two components are mutually coherent even with an unfiltered reference axis. Arbitrary Jones input preserves both phases under a common tilt. The selected component supplies the reference for a field-dependent mask. The viewer reuses the pre-analyzer detector when only the analyzer or display exposure changes.

**Independent polarized emitters** retain the mutual coherence of S and P *at one object pixel*. In the ideal relay with fixed orthogonal eigenpolarizations the diagonal coherency powers see `|h₁|²` and `|h₂|²`, and `U+iV` sees `h₂ conj(h₁)`, where h₁ and h₂ are the two complex impulse responses. Three convolutions suffice for fixed axes. The PSF shown for a matrix pupil averages over equal unpolarized input components before a viewing analyzer. An arbitrary spatially varying input polarization generally cannot be modeled by this one averaged PSF.

**Patterned pupils** rotate the first eigenpolarization while retaining its ellipticity. A [q-plate](https://www.nature.com/articles/srep07840) adds qφ to the orientation, with φ increasing from S toward P and 2q an integer. With linear eigenaxes, half-wave delay and circular input of sign σ, the plate flips σ and imparts phase σ2qφ up to a constant. At an exact unresolved core the code averages the Jones matrix over azimuth. Cancellation there can reduce sampled power. Check convergence by decreasing the Fourier pitch, for example through object padding. A grating winds the doubled angle once per period Λ. The two ideal first orders move by ±λf₂/Λ on the detector. A period below two samples aliases. When the drawing supplies the angle, its magnitude sets amplitude and its argument adds twice the axis offset to the Stokes azimuth. Zero amplitude uses the base orientation.

For independent points with spatially varying axes in the ideal relay, transform all four complex Jones entries into an impulse matrix H before forming intensities. Each source coherency matrix W contributes H W H† at the appropriate inverted displacement, including the inverse square magnification factor. The [Mueller point-spread matrix](https://doi.org/10.1364/JOSAA.7.001614) follows by evaluating this map on the four Stokes basis matrices. Eight complex convolutions give the two output pairs I+iQ and U+iV. This costs more than the fixed-axis case and uses up to eight complex work planes in the convolution. The displayed PSF uses half the squared Frobenius norm of H. The sampled peak ratio uses an upper bound with phases aligned and the same local unpolarized throughput. Rotating eigenaxes can put that ideal peak out of reach.

**Partial spatial coherence** uses independent tilted plane waves with quadrature weights, as in the source integration approach in [Mehta and Oldenbourg](https://pmc.ncbi.nlm.nih.gov/articles/PMC4052850/). For illumination with degree of polarization P, each direction carries independent Jones modes with ellipse parameters (α, ε) and (α + 90°, −ε) and power fractions (1 + P)/2 and (1 − P)/2. A fully polarized source needs just the first mode. At any plane the [mode integrator](../crates/clip-optics/src/relay/polarized/modes.rs) adds weighted Stokes vectors, equivalent to adding coherency matrices `Σ wⱼ Eⱼ Eⱼ†`. Either member of a pair can acquire spatially varying polarization in the pupil. The original-resolution renderer processes directions in sequence and accumulates detector Stokes values in double precision.

Source share controls a further mixture with independent-pixel imaging. That part preserves the local input Stokes state. The pupil must be fixed across the mixture. This is a specific mixture of mutual intensities. Increase the direction count until visibility converges. An ensemble has no unique pointwise phase. A Fourier RMS amplitude is `√⟨|E|²⟩`. A photograph represents a transparency or independent emitters only after the user chooses an interpretation. A 2D Stokes photograph supplies neither a coherent field nor an angular light field.

### Phase-only plate design

The [inverse design module](../crates/clip-optics/src/relay/design.rs) alternates projections between the sampled pupil and the detector with a unitary centered Fourier transform. The source is a single coherent scalar field, the second lens is ideal and the target specifies intensity. Constant propagation phase and the ratio of sample pitches cancel between the two transforms. The deployed plate is replayed with the ordinary lens normalization. The design uses the existing spectrum times the base filter, including the drawing and excluding the replaceable image plate.

For a whole-image target use Gerchberg–Saxton iteration. Keep the detector phase and set amplitude to the square root of the desired intensity normalized to unit total power. The optional free border uses the [mixed-region algorithm of Pasienski and DeMarco, section 2.1](https://arxiv.org/abs/0712.0794). In the target box multiply the prescribed amplitude by m. Outside, multiply the current complex field by 1 − m. Inverse transform, subtract the incident phase and round to the nearest device step. Every trial uses discrete levels. The number of levels is a power of two from 2 through 256. Zero illumination leaves no control over that cell.

For the target region let η be its predicted share of transmitted power, p the predicted intensity divided by that region's total and t the desired intensity normalized the same way. Report `‖√p − √t‖₂` and `‖p − t‖₂ / ‖t‖₂`. Retain the iterate with the smallest amplitude error and display its efficiency separately. The optimum may depend on initialization and discrete iterations can stagnate. Each step costs two FFTs and a linear pass through the grid. The design omits device fill factor, polarization response, nonlinear voltage calibration, stray orders between sample locations and any intensity outside the periodic window.

The hardware codes represent a phase-only multiplier with one turn per 256 counts. For even N the sample centers lie at `(j − N/2) Δx`. The physical center of the N-cell plate is shifted by `−Δx/2` along each axis. Moving or rescaling it integrates complex transmission over each sampling cell. The optional downstream ordering multiplies the finished drawing by the plate. In the original ordering strokes can replace the local phase or amplitude of the underlying image.

### Independent pixels through finite lenses

With finite lens radii, misalignment or aberrations, the impulse response may vary across the object. At detector pixel j the expected coherency matrix is `Σₖ Hⱼₖ Wₖ Hⱼₖ†`, where Wₖ is the coherency of source pixel k. Direct propagation of every point is expensive. The [finite relay estimator](../crates/clip-optics/src/relay/polarized/ensemble.rs) uses [random-phase intensity averaging](https://www.nature.com/articles/s41377-023-01135-0) with a local cancellation scheme related to [randomized Hadamard probing](https://arxiv.org/abs/1302.4018).

- Diagonalize each local W. The two orthogonal Jones vectors carry powers `(I ± √(Q²+U²+V²))/2`. Multiply each unit eigenvector by the square root of its power and an independent random factor drawn from {1, −1, i, −i}. A scalar probe uses one factor per pixel. Each probe preserves the incident intensity at every pixel.
- For a cycle of length C, tile the object with power-of-two rectangles of area C for scalar light or C/2 for Jones light. Give each local mode a distinct column c in the tile. At row r multiply its factor by `(−1)^popcount(r AND c)`. Propagate each resulting coherent field through all four gaps. Average Stokes vectors over the rows. Orthogonality cancels cross terms between distinct columns, including between the two polarization modes of one pixel.
- Repeated columns at different sites can still interfere within a cycle. Their cross terms vanish in expectation over independent random screens. Keep the seed fixed across changes of the aperture, mask or frequency window. A new seed tests whether apparent features depend on chance correlations.
- Treat G complete cycles as independent observations of intensity. If the cycle means are x₁ through x_G, the squared standard error is `Σ(xᵢ − mean(x))² / (G(G−1))`. Running central moments preserve small differences. Multiplying the independent contribution by a fraction t also multiplies its standard error by t. The deterministic angular term contributes no sampling variance here.

The estimate describes the sampled, periodic propagation model. Finite source pixels represent independent samples at the specified pitch. Changing pitch changes the represented source bandwidth. Grid aliasing, truncation, angle quadrature, calibration and optical-model errors lie outside this statistic. A spatially constant PSF and OTF are unavailable for these explicit finite-lens calculations.

### Frequency contributions

A [frequency probe](../crates/clip-optics/src/relay/contribution.rs) applies a real amplitude window G after the actual pupil and propagates the selected field A. The remainder B comes from 1−G. The detector measures the ensemble averages `S = ⟨|A|²⟩`, `R = ⟨|B|²⟩` and `C = ⟨A·conj(B)⟩` after any viewing analyzer. With a complex weight w on the selected region, `I(w) = |w|² S + R + 2 Re(w C)`. The last term is signed. Its magnitude cannot exceed `2 |w| √(S R)`. A soft edge splits amplitudes, so the two isolated powers need not sum to the original even when integrated across the detector.

A coherent scalar or Jones pair needs one additional second-lens propagation per component. For source mixtures the solver uses the original reading and three additional intensity calculations. Isolate each part and then give the selected part a +π/2 phase. The quadrature measurement is `S + R − 2 Im(C)`. The method also works for independent Stokes pixels because light from one pixel can still interfere with itself across the pupil. The window follows **both** polarization eigenchannels including a reference that bypasses the filter. The view samples a single wavelength. Finite-lens phase steps replay identical screens for all three calculations. Scrubbing attenuation and relative phase reuses the quadratic coefficients.

### Interference

For two arm vectors A and B the intensity is `‖A‖² + ‖B‖² + 2 γ Re(A†B)` including the arm phases. The overlap factor γ includes user overlap and a Gaussian envelope `exp(−OPD²/(2L²))`. A coherence length setting of zero disables that envelope. Orthogonal states cannot interfere until projected onto a common analyzer. A reciprocal splitter uses `t = √(1−R)` and `r = i√R` with −1 per external mirror. A Michelson mirror displacement changes optical path by twice the movement. A mirror tilt α gives plane-fringe spacing `λ/abs(sin 2α)`. The Mach–Zehnder model uses single-pass path change. These are collimated two-arm models.

The symmetric air etalon has internal reflection `+√R`, external reflection `−√R` and transmission `√(1−R)`. At round-trip phase δ its coherent intensity transmission is `(1−R)²/(1−2R cos δ+R²)`. At finite coherence each path pair separated by j trips contributes a factor `exp(−(j OPD/L)²/2)`. The [summation](../crates/clip-optics/src/experiment/etalon.rs) includes all such pairs. Its fully incoherent limit agrees with a glass plate. A wedge varies the local spacing and neglects lateral walk-off. See [Fabry–Pérot theory](https://courses.washington.edu/me557/reading/fabry-perot_class%20note.pdf).

### Folded propagation

The [path planner](../crates/clip-workbench/src/tools/science/optics/bench/wave/train/folded/geometry.rs) routes the center of a collimated beam through the actual planar Section geometry. The propagation grid follows straight reference segments of length z. Each segment contributes its full positive carrier phase `2πz/λ` through the selected Fresnel or angular transfer operator. A thin lens modifies the local field. Its optical power does not bend the reference line. At each mirror the row coordinate follows `S × k` and reverses about the central grid sample. Ideal mirrors give `(−1,+1)` on S and P. Conductors use their complex amplitudes. The projected round pupil is integrated with 8 × 8 subpixels near its edge.

Both ordinary splitter ports transmit with real `√T` and reflect with `(+i√R,−i√R)`, including the P basis flip. Dichroics use spectral T. A PBS first projects onto the respective eigenaxis. A rotated PBS needs a projected physical axis for the two incoming directions to yield orthogonal outgoing states. The reflection and transmission phases maintain the unitary two-port relation. Other port phase conventions are possible, as described by [FINESSE](https://finesse.ifosim.org/docs/latest/usage/plane-waves/beam_splitter.html). This is an ideal splitter model. Coating and substrate delays would need independent measurements.

Let h be the signed center intercept on the detector, u the ray direction cosine along its vertical axis and L the path to the intercept. [Registration](../crates/clip-optics/src/experiment/paths.rs) translates the envelope by h using the Fourier shift theorem on doubled, zero-extended columns, crops it and adds the residual phase `2πu(y−h)/λ`. The local free-space length for coherence is `L + u(y−h)`. Material transmission, retardance and reflection phases enter the fields. The coherence envelope omits wavelength derivatives of those phases and pulse dispersion. Detection accumulates the Stokes vector of each arm and the cross terms of every pair weighted by their degree of coherence. It retains a separate coherent reference for mixed states. The Nyquist check covers both individual carriers and differences of slopes.

Keep residual tilts below 10 mrad. The approximation omits second-order foreshortening and propagation across tilted incident and detector planes. Optical stations have finite extent and must contain the center ray. A beam edge brushing a missed part does not create a new port. Use adequate clear apertures and check the clipping and padding dependence. The propagation window is periodic along the path. The final registration is zero-extended. Coincident planes and arrivals on opposite sides of one detector are rejected. Open paths reject exact feedback and allow 96 encounters per arm and 16 recorded arrivals including probes. Repeated passes raise the arrival cap to 65. Both modes limit the entire layout to 256 crossings and 256 MiB of arrival fields at the selected port. Three wavelength caches can each retain up to 32 MiB of incident fields including the input. Pairwise partial coherence costs `O(M² N²)` for M arrivals on an N × N grid.

#### Finite resonators

**Repeated passes** follows each return through the actual pupils, phase screens and port operators. The limit of 1–32 includes the first visit. Count hits on a given part with incoming unit directions within 0.02 of the current one in Euclidean distance, about 20 mrad, even if their intercepts differ. Thus a small misalignment still exhausts the budget. The upper bound shown at cutoff sums isolated path powers at the reference wavelength. For each discontinued path, multiply the ordinary and dichroic splitter port fractions. Other passive encounters are bounded by one, including polarization-selective ports. This can overestimate the residual, particularly for a polarizing splitter. Coherent cancellation and reinforcement prevent interpreting this value as a detector error bound. Increase the limit and compare the result. A larger topology or memory overrun cancels the calculation.

The two-mirror [plane-wave comparison](../crates/clip-optics/src/experiment/etalon.rs) follows the [Fabry–Pérot field equations](https://www.gravity.phys.titech.ac.jp/doc/thesis/Saito_Thesis.pdf#page=17) with the bench splitter convention. Write `R₁, R₂` for the power reflectances, `Tᵢ = 1 − Rᵢ`, `a = √(R₁R₂)`, `L` for the air gap and `δ = 4πL/λ + π`. For N visits to the rear coupler, the forward amplitude apart from a common phase is `√(T₁T₂) Σ aʲ exp(i jδ)` over `j = 0 … N−1`. The return is `i√R₁ − i T₁√R₂ Σ aʲ exp(i(j+1)δ)`. The first term is the prompt reflection. A P-polarized return also carries the common sign from the basis flip. Group pairs by order difference k for an O(N) intensity calculation with the Gaussian coherence evaluated at `2kL`. The additional π of reflection phase influences the carrier only. For steady transmission scale the symmetric Airy power at reflectance a by `T₁T₂/(1−a)²`. A closed coupler gives zero steady transmission. Reflected and transmitted powers sum to one in the lossless steady state. Finite sums can deviate from unity.

The ring has a 220 mm round trip, four unit mirrors and a lossless coupler of reflectance 0.64. At resonance, with ideal plane waves, the nonabsorbing probe reads `4(1−0.6ᴺ)²` times input power and the through port reads `(−1 + 1.6 × 0.6ᴺ)²`. The probe samples an internal field and is excluded from the output balance. Test both formulas at 1, 4, 12 and 32 visits. The two-mirror comparison checks both ports under unequal reflectance, arbitrary elliptical input, detuning and finite coherence to an absolute fraction of 10⁻⁸. The measured screen can depart from the plane-wave reference through diffraction, clipping or a structured input.

Regression checks cover both ports of a Michelson through a half-wavelength mirror scan, fringe intensity across a tilted detector including the single-arm edge, total power after rigidly rotating a Mach–Zehnder, reverse wave-plate axes, partially polarized illumination, independent three-arm Stokes expansion and cold versus cached detector calculations.

## Hybrid image quality and optimization

A small family of directly transmitted rays at one object position supplies power, optical path L, detector intercept h and transverse direction q. The local phase approximation at detector point x is proportional to `L + q·(x−h) + k_z Δz`. Remove a common piston and fit angular tilt using power weights. For an ideal paraxial train use slopes and `k_z−1 ≈ −|q|²/2`. For refracting surfaces use direction cosines. Bin residual path and power in q to form a coherent pupil at a reference distance of 1 mm. Detector pitch is `λ/(N Δq)`. Use this local tangent-plane approximation with a well sampled, single-valued exit pupil. See [reference sphere and exit pupil](https://ansyshelp.ansys.com/public/Views/Secured/Zemax/v26101/en/OpticStudio_User_Guide/OpticStudio_Help/topics/Exit_Pupil.html).

- The scalar pages use direct-path diffraction. Coatings use a mean S/P transmission phase. It excludes scattering, ghost interference and overlapping caustic sheets. More than half a wave between adjacent cells or a quarter wave of within-bin spread triggers a warning.
- RMS and peak-to-valley use unwrapped ray paths. Fit 15 real, unit-RMS [Noll modes](https://poppy-optics.readthedocs.io/en/latest/wfe.html) through radial order four on the entrance disk. The fit is weighted on the available samples. Vignetting breaks exact orthogonality. A rank-deficient system has no reported decomposition.
- After piston and tilt removal each ray residual is `a + b Δz`, so the minimum RMS shift is `−Σwab / Σwb²` when this is defined. The spot, MTF and wavefront objectives can favor different focus positions.
- Strehl uses the same pupil amplitude with zero aberration as its peak reference. Hybrid focus also evaluates Fourier moments and searches around the brightest pixel for a local subpixel maximum. It can miss a distant unresolved peak. Discrete encircled energy includes samples on the boundary and is centered on the reference axis. A lateral shift can affect this curve even at unchanged Strehl.
- A centered square sensitive area of width w multiplies transfer by `sinc(π w fₓ) sinc(π w fᵧ)` with `sinc(t) = sin(t)/t`. Pixel pitch p sets Nyquist to `1/(2p)`. A nonzero MTF above Nyquist warns of aliasing. It is a presampling measurement.
- The through-focus scan uses 17 detector positions on at most a 256² grid. The field survey uses seven object positions and at most 128². A design study allows five probes and 32² through 512² pupil grids. Optimization verifies at twice the linear sample count. Each probe can have its own wavelength, signed focus offset from the trial plate and detector aperture. A fixed sampled aperture has width equal to pitch times the square root of fill. Probe positions scale with the source half-height. The weighted objective combines scalar probe values, so it does not model polychromatic phase cancellation in a single OTF. Review dense verification and compare the selected fields before applying a result. Search is local and tolerance distributions depend on the chosen bounds and seed.

### Polarized point response

**Jones pupil** follows the same directly transmitted rays. Each launch carries the absolute power T for unit unpolarized input and a two-by-two Jones operator J. It includes complex coating amplitudes, polarizers, gradient and stress retarders, rotators and the coordinate changes at skew interfaces. At launch and landing the shortest rotation maps the ray and the corresponding plane normal onto one another. This gives all rays common input and detector axes. The [ray calculation](../crates/clip-workbench/src/tools/science/optics/bench/imaging/train/wavefront/polarization.rs) omits longitudinal fields, multiple passes and depolarizing surfaces. Large numerical apertures require a vector diffraction treatment.

The [projection](../crates/clip-optics/src/hybrid/vector.rs) divides each operator by `√(tr(J†J)/2)` since T already includes the polarization-averaged transmission. For each direction bin, average the normalized operators with the same power and tent weights as the scalar path. Multiply by the square root of the total bin power and the phase of the mean residual optical path. **Flat path** drops that last phase only. The complex phase of a retarder or coating remains.

Apply the unitary two-dimensional transform to each of the four entries of this matrix pupil. At each focal sample the result A gives the output coherency `A W A†` for the incident unit-trace coherency W. This [matrix point response](https://doi.org/10.1364/JOSAA.7.001614) also supplies the columns of the local Mueller matrix by applying it to the four signed Hermitian basis matrices. See the [TDEM polarization propagation study](https://exoplanets.nasa.gov/system/internal_resources/details/original/591_Breckinridge_TDEM15_milestone_Whitepaper_signature.pdf#page=57) for a three-dimensional approach.

- The sum of detector intensities is the transmitted point power. An analyzer with unit Jones vector e reads `e† A W A† e`. For analyzed pupil intensities B, the local peak is bounded above by `(Σ √B)²/N²`. **Relative peak** compares the largest sampled intensity with this bound. Different polarization states across the pupil can make the bound unattainable.
- **Pupil averaging loss** measures the fraction of unpolarized power lost by averaging different normalized operators inside one bin. **Jones step** is the angular distance in turns between neighboring unit operators, including common phase. Warnings use a 0.1% loss, a quarter turn between cells, the geometric path test and a conservative half-turn sum of the two maximum steps. A whole rotation between samples is invisible. Change grid density to test a result.
- A Stokes image export stores the unprojected simulated detector irradiance per mm² with the original point-state provenance. A field export contains the selected input column for both output axes, divided by the sample pitch. Integrating the squared amplitudes over area recovers the point power. A pupil export uses a 1 mm reference distance.
- The camera retains a pupil and four complex fields for one focus. Changing the test polarization or analyzer reuses them. Changing detector shift rebuilds the four transforms while retaining the rays. Measuring a new field position or wavelength traces a new family.

### Sparse transfer in design studies

For a few frequencies the optimizer uses [pupil autocorrelation](https://doi.org/10.1364/AO.29.003345) directly. Write the source coherency as `W = L L†`, with columns of L equal to orthogonal Jones modes scaled by the square roots of their powers. At each angular cell j, set `Hⱼ = Jⱼ L` or `Hⱼ = e† Jⱼ L` with an analyzer. Each matrix entry is one independent contribution to detected intensity. The scalar case has one entry. For a shift d on the padded pupil grid the unnormalized OTF is `Σⱼ tr(Hⱼ H†ⱼ₊d)`. Its zero shift gives the measured power. Divide by this value, interpolate the four complex neighbors in detector frequency, then multiply by the square photosite transfer. The sign corresponds to the negative-exponent Fourier propagation convention.

The [direct calculation](../crates/clip-optics/src/hybrid/correlation.rs) uses O(N²) time per requested frequency and retains only the central support of the padded pupil. The camera plots use the full focal response. The tests compare these paths for defocus and mixed Stokes inputs and compare the complex result with the transform of an independently calculated analyzed PSF. A Jones probe’s minimum transmission applies to unit incident power before normalization. A gain at or below 10⁻¹⁴ is treated as extinction. An unresolved pupil rejects the MTF trial.

### Space-varying camera

A regular [grid of PSFs](https://ansyshelp.ansys.com/public/views/secured/zemax/v26103/en/opticstudio_user_guide/OpticStudio_Help/topics/Image_Simulation.html) spans the source in each spectral band. Count samples over the complete entrance disk before applying vignetting. Each knot records throughput, best-fit image position, ray intercepts and centered wave PSFs with actual and flat phase. A completely blocked pupil has zero weight. Too few surviving rays to recover a pupil produce a diagnostic. The model needs a smooth, single-valued mapping without folds.

The grid view uses each measured PSF before photo convolution. Only the display uses triangle deposition or linear magnification and a local peak scale. The horizontal and vertical MTF maps interpolate the two axial cuts of the original complex OTF before taking the magnitude. A missing pupil has no phase or MTF. The field map uses sampled Strehl. Point analysis can also refine the peak. The lateral color map uses the Euclidean distance between the fitted red and blue image positions.

For scalar imaging at neighboring knots j with bilinear weights bⱼ, throughput Tⱼ, normalized blur hⱼ and distortion map D, the detector receives a sum of convolutions of hⱼ with the projection of **bⱼ Tⱼ I** through D. Weighting at the object preserves each point’s integrated contribution even where neighboring PSFs differ. Split source pixels at interpolation cell boundaries. Integrate the product of the linear weights and distribute the energy over each projected quadrilateral by area overlap. This is a piecewise-uniform approximation inside the footprint. Fine source sampling helps with large magnification or strong distortion. A blocked knot can borrow a neighboring affine mapping for coordinates only.

- Convolution is linear with zero extension. Small kernels scatter directly. Larger kernels use padded overlap-add with 512² input tiles. Cropping retains contributing sources beyond the detector. A finite kernel keeps up to 256 integration samples on either side. Power outside this support is reported separately.
- For a detector subcell smaller than three wave samples, multiply the OTF by two square aperture factors, one for the uniformly emitting subcell and one for collection. A [Bluestein transform](https://www.nature.com/articles/s41377-020-00362-z) evaluates the resulting intensity on the required grid. Use one period with fractional boundary weights. At coarser pitches, spread each PSF sample by subcell overlap as for geometric rays. Pixel fill integrates the center of a pixel by overlap with subcells.
- The input is flat and spatially incoherent. The scalar model assumes unpolarized input. RGB uses 656.3, 546.1 and 486.1 nm, with separate vignetting, distortion and focus. Radiometry follows relative bench source, entrance and plate gains, without a calibrated detector noise model. Unresolved pupil phase, truncated PSF wings, a sparse field grid and rapid changes at a stop can all bias a result. Compare multiple resolutions.

The [polarized camera](../crates/clip-optics/src/hybrid/camera/polarization.rs) uses the same area weights and mapping. Replace the normalized scalar blur times throughput by a local Mueller PSF for each knot. Each channel of the source provides four signed images. For a conventional photo, apply the bench source state at the native row and weight the polarized part by the specified highlight law before any spatial averaging. A measured map supplies the four images directly. A monochrome probe uses linear luminance weights on each Stokes component.

Generate each column of the Mueller PSF from the local complex Jones amplitudes as needed. This saves retaining sixteen dense blur grids per knot. Geometric rays add incoherently with their individual Jones operators. Each wave PSF first sums complex amplitudes over the pupil for one source point. Pack the real output pairs as I + iQ and U + iV for linear convolution with each real, possibly signed source component. The imaginary part here holds a second real image and has no optical phase meaning. Apply the optional elliptical analyzer after summing the detector images. The rear view flips columns and keeps polarization in the physical plate basis.

The power table gives an integration residual before detector cropping and the integrated excess of polarized power projected back inside the Stokes sphere at readout. Both are relative to total transmitted power. Large corrections can indicate under-resolved features. Check results at finer pitch, pupil sampling and subpixel count. The Mueller model uses the same direct-path and transverse-field assumptions as **Jones pupil**. Airy rings that land off the sensor are lost.

## Capture, calibration and uncertainty

The [capture pipeline](../crates/clip-workbench/src/tools/science/optics/bench/capture) keeps the original sample precision. Use sRGB decoding for ordinary encoded photos and linear data for radiometric exports. Conversion precedes spatial averaging. A preview keeps the maximum of each contributing channel for clipping tests. A saturated highlight can be invisible in the mean. Whole-frame registration works on linear previews. Manual adjustments use original pixels, rotation and scale. Native fitting uses those transforms with a common overlap and bilinear sampling. The method assumes one coordinate transform per exposure. It cannot correct all parallax, changes of lighting, rolling shutter or independently moving objects.

The [polarimeter](../crates/clip-optics/src/polarimetry.rs) constructs an instrument matrix A for each channel. For exposure gain g, pass transmission t, blocked-to-pass intensity ratio ε and black b, the predicted reading after a retarder is

`b + g t [(1+ε) I + (1−ε)(Q′ cos 2θ + U′ sin 2θ)]/2`.

Primes denote the state after the calibrated pre-analyzer retarder. Express each row in terms of *incident* I, Q, U and optionally V. For equal noise, use the SVD pseudoinverse of A on the black-subtracted readings. Reject a smallest singular value at or below 10⁻⁶ of the largest. With four ideal analyzer angles 0°, 45°, 90° and 135°, I is half the sum of the readings, Q is the difference between the 0° and 90° readings and U is the difference between the 45° and 135° readings. V is assumed zero. The full fit needs independent sensitivity to V. See [calibrated full-Stokes polarimetry](https://pmc.ncbi.nlm.nih.gov/articles/PMC6389910/).

**Noise and weights.** Let D be the diagonal matrix of per-exposure noise multipliers for this color. Divide each row and its reading by the corresponding multiplier. The estimate is `B(y − b)`, with `B = (D⁻¹ A)⁺ D⁻¹`. This gives [inverse-variance weighting](https://www.itl.nist.gov/div898/handbook/pmd/section4/pmd452.htm). Ones reproduce the equal-weight solution. The condition number and rank test apply after weighting. For independent, registered samples with reference noise σ, the covariance before projection is `C = σ² B D² Bᵀ`. Combine independent colors with the squares of the luma weights. Use [first-order propagation](https://physics.nist.gov/cuu/Uncertainty/combination.html) for a function f of the fitted Stokes vector, with variance `∇fᵀ C ∇f`. For a linear analyzer the gradient is `(1, cos 2θ, sin 2θ, 0)/2`. The prediction band concerns the mean curve. A new independent measurement would add its own variance.

**Interpretation.** Residual RMS uses unweighted recorded linear units before projection into the physical Stokes domain. Redundant rows allow a consistency score based on the weighted residual relative to weighted signal and noise. Reduced χ² divides the sum of squared standardized residuals by the number of spare rows. Without spare rows a perfect fit says little. The confidence heuristic flags weak signal below four times the largest component standard deviation, penalizes excess polarization beyond three and gives unresolved saturation zero confidence. Optional suppression scales the polarized part of the physically bounded state. Registration, correlated interpolation or demosaicing errors, systematic calibration bias and [signal-dependent shot noise](https://pmc.ncbi.nlm.nih.gov/articles/PMC3369578/) can change the uncertainty. A fit can agree with every reading and still be biased.

**Exposure brackets.** The optional refit drops each saturated sample only in the affected color. The peak test runs on all contributing sensor values before gain matching. A channel must still span all fitted Stokes coordinates and pass the singular-value test. Cache one factorization per encountered color and rejection mask for the stack. The fit, uncertainties, residual RMS, redundancy and confidence use the retained rows. When rank fails, show the original estimate with zero confidence. The clipping flag always survives. A refit discards the lower bound implicit in a saturated reading, and selection near the threshold may bias the result. Verify the signal in a shorter exposure.

**Virtual capture.** The forward model applies each calibrated retarder and analyzer to the known incident Stokes samples. It adds the black level and independent normal errors with the specified standard deviations and clamps to the sensor range. A deterministic random stream per frame and block makes worker scheduling irrelevant. The presets use a black pedestal of 0.02 and a saturation level of 1.0. The bracket repeats six measurements at one quarter exposure. The simulator omits photon counting, quantization and motion. Geometric alignment and gain matching start disabled. The same inverse model fits virtual and real exposures. A fit that includes any simulated frame stays synthetic, including after a capture file round trip. The diagnostic error uses the Euclidean distance in Stokes space for each color after projection, with the full original V even for a linear instrument.

Motion analysis compares independent intensity estimates on disjoint exposure sets. It looks for nonnegative weights satisfying `Aᵀw = (1,0,0,0)` in full mode, or its three-column equivalent. Complementary analyzers are one example. A local [Lucas–Kanade fit](https://web.stanford.edu/class/cs231a/course_notes/09-optical-flow.pdf) distinguishes apparent shifts from local gain and offset changes. The comparison runs at preview density and reports shifts in original pixels. Missing redundant groups, saturation or insufficient texture limit the result. An unresolved difference does not establish motion. Preserve the original frames and instrument calibration for reproducible measurement.

### Geometric Stokes detector

The [simulated polarimeter](../crates/clip-workbench/src/tools/science/optics/bench/plate/polarimeter.rs) samples I, Q, U and V in deterministic passes using the same full-Stokes ray histories. A projection happens only at arrival. Negative Q, U or V never affects branch selection, energy accounting or extinction. The full-field camera retains the complete Stokes vector at every hit. Each pass combines the same source basis, path weights, slides, spectral response, field interpolation and sensor landing weights. The lumped stray-light veil and barrel terms enter I as unpolarized light. The virtual Stokes instrument precedes electronic sensor processing.

A compact ray bundle approaches a common transverse S/P basis. For a broad cone this detector models individual directional analyzers sharing the projected Z reference. The result need not equal a finite tilted analyzer with angular transmission. The model sums incoherent Stokes components and discards angular information at the plate. A relay transfer treats each resulting pixel as an independent emitter.

Spectral bands in Full field record the response-weighted mean wavelength for each channel. A subsequent 4f transfer uses these three lines. Signed CIE matching coefficients in Section can produce negative display primaries. For those spectra the detector requests a single wavelength. The same limit applies to auxiliary lamps using Section transport in a full-field image. Monte Carlo pruning and roundoff in the signed basis expansion can yield nonphysical values. Clamp negative I and shorten the polarized vector to fit without rotating it. The viewer reports corrections beyond a relative 5 × 10⁻⁶ plus an absolute 10⁻⁹. Check convergence under increased sampling and lower path cutoffs.

Settled geometric frames retain the linear RGB array at 12 bytes per pixel plus display bytes. A polarimeter requires another 52 bytes per pixel plus working images and up to four ray passes. It reuses a matching incident intensity plane if no electronic sensor was selected. Changing the viewing analyzer recomputes the displayed intensities from the completed map without tracing new rays.

## Angular radiance and refocusing

The [light-field solver](../crates/clip-optics/src/lightfield.rs) uses a pair of registered planes. A sample L(x, u) describes light leaving transverse position x at z = 0 toward position u at z = D. Coordinates are two-dimensional in mm. Pixel centers are symmetric about the axis. The paraxial Stokes convention associates each sample with the local source basis of its ray. Registration must include the polarization reference frame. No phase relationships, occlusion model or missing views are reconstructed.

A feature at depth z toward the array lies at physical position (1 − z/D)X when its central view is X. Intersect each ray with the reference plane to find x = X − zu/(D − z). [Ng’s Fourier Slice Photography](https://graphics.stanford.edu/papers/fourierphoto/) describes the shear and projection interpretation. Here the calculation is a direct spatial sum with one bilinear interpolation, black exterior samples and identical weights for I, Q, U and V. If the input coordinates are slopes s, use x = X − zs. The parallax plot estimates k = −Δx/Δu for one track, giving z = Dk/(1 + k). For slope views z = −Δx/Δs. A nearly horizontal track in a plot of view against position can be ill-conditioned. Dense views help avoid ambiguous matches.

The display can average K views with weights 1/K or integrate irradiance. For pupil spacings Δu and Δv, the projected solid angle per sample is Δu Δv cos⁴θ/(D − z)². The slopes toward the camera are u/(D − z) − X/D. For parallel views the weight is Δsₓ Δsᵧ cos⁴θ. The disk uses center-inclusion quadrature. A singleton axis still contributes one cell of the specified width to the irradiance integral. At wide angles this local-axis analyzer approximation omits vector projection onto a common detector plane.

The [geometric camera](../crates/clip-workbench/src/tools/science/optics/bench/imaging/render.rs) forms the angular coordinate from the actual launch slopes q. Use u = x + Dq or the slope q directly. Bilinear interpolation ends at the extrema of the sampled angular range. A singleton dimension is constant. The ordinary source gain, angular falloff and emission cone still apply. Additional depth-map displacement is disabled. The independent refocus preview and the geometric camera use different pupils and radiometric conventions. A source resized on the bench changes the spatial scale assigned to its samples. The measurement plane and any physical spacing should be checked when changing a layout.

The view editor retains up to 32 earlier edits. Calibration and rearrangement share the original frame storage. Replacing views retains at most another 768 MiB of distinct sample buffers in the undo history. A source already sent to the camera continues using the accepted array.

## Data and computational costs

| Operation | Limits and working data |
| --- | --- |
| Capture | 3–12 matched exposures. Each side 2–16,384 pixels, at most 48 MP per frame. Guarded reads up to 768 MiB per file. Preview fits inside 960 × 640. |
| Decoding | 8- and 16-bit RGB and supported linear floating rasters including TIFF and EXR. Explicit RAW development uses FlashRaw linear RGB with orientation and cropping, up to 128 MiB per input, without embedded-preview substitution. Support depends on sensor and codec. |
| Full fit | 32-row tiles on workers, with cancellation and progress. Input frames and output maps remain in memory. 24 MP needs about 1.07 GiB for the RGB Stokes values alone, plus diagnostics, previews and input buffers. |
| Angular array | 2–225 registered views, at most 41 per axis and 768 MiB per archive. Refocusing costs one bilinear read per view and output pixel. Preview reduction targets three million rays and an 800-pixel long edge. Rendered planes and active cameras can keep separate buffers. |
| Wave preview | 64–1024 power-of-two samples before padding, with 1×, 2× or 4× padding up to 1024² total. Visible controls use 380–780 nm. Library grids admit 8–2048 samples per side. |
| Independent pixels, finite 4f | C = 2, 4, …, 256 and G = 2–32, up to 1024 probes per wavelength, plus any angular modes. Cost grows as C G N² log N. The native renderer streams one probe at a time. |
| Interactive 4f | Each preview shares up to 96 MiB for extra first-lens fields across colors and modes. During edits a smaller draft can coexist with the settled cache. Drafts cap phase sampling at 16 probes. The workbench restores the requested sampling before export. |
| Hybrid camera, scalar | 3² to 13² field knots per line, 64² to 512² pupil samples, up to 16,777,216 grid samples across all pupils. Long edge 240–2048, with 1, 2 or 4 subpixels per axis up to 16,777,216 integration cells. The source is area-averaged in linear light up to 4096 pixels on its long edge. Display changes reuse the detector images. Sensor changes reuse the pupils. |
| Hybrid camera, Jones | Up to 2,621,440 pupil samples over all fields and bands, 2048 on the long edge of the source, 1,048,576 detector pixels and 4,194,304 integration cells. Up to four signed input columns and two output pairs per kernel. Display and analyzer changes reuse the Stokes images. |
| Original-pixel 4f | Uses a square transform with an even, smooth side up to 8192 and the photo centered at its native pitch. The estimated working limit is 3072 MiB. A large file can exceed this even at 1× padding. No automatic reduction on refusal. |
| FFT | Time grows as `N² log N` and storage as `N²`. One 1024² double complex component costs 16 MiB. Each direction, spectral line and polarization component adds work. Coalesced previews reuse first-lens or train results where possible. |

The [optical archive](../crates/clip-optics/src/archive.rs) begins with ASCII `LSCOPT01`, a little-endian 32-bit header length and a UTF-8 JSON header up to 16 KiB. Samples follow in row-major order, x to the right and y down. The header records type, dimensions, plane, convention, origin and applicable physical metadata. A simulated Stokes detector has a generated origin and can retain input origin and effective wavelengths separately. A map contains the **processed state**, including any suppression. It does not archive the fit residual stack.

| File | Sample order | Native clipboard limit |
| --- | --- | --- |
| `.lscbench` | Layout and selected optical, native RGB or RGBA8 inputs. Up to 1 GiB per file. | 128 MiB |
| `.lscfield` | Real and imaginary f64, S then P for Jones. 16 or 32 bytes/pixel. | 64 MiB |
| `.lscstokes` | RGB triplets of f32 for I, Q, U then V. 48 bytes/pixel. | 128 MiB |
| `.lsccapture` | Instrument settings and optional exposure planes. Row-major interleaved RGB, u8, little-endian u16 or little-endian f32 per frame. 3, 6 or 12 bytes/pixel. | 128 MiB |
| `.lsclight` | The optional `array` header records position type, counts, center and step. Whole views follow in row order, each containing row-major linear RGB or RGB Stokes triplets. 12 or 48 bytes/ray. | 128 MiB |
| `.lscmask` | JSON v1 stores procedural settings and drawings. Version 2 also stores the polarization response. Version 3 adds the active image and physical placement. | 66 MiB |

The [portable project](../crates/clip-optics/src/archive/bundle.rs) starts with `LSCBEN01`, a little-endian u32 length and up to 16 KiB of UTF-8 JSON describing the ordered sections. The mandatory layout is limited to 4 MiB. The optional preview comes first and fits within 448 × 448 pixels. Other entries carry straight-alpha RGBA8, native RGB using the capture sample order, or one complete optical array or field. Each role appears at most once. The file contains no input paths or nested projects. A final SHA-256 digest covers all preceding bytes. Files can show the inventory and preview before that check. Copy and project load check the entire digest. Only the workbench interprets the layout and verifies its source dependencies.

The workbench stages incoming data on a worker, checks the source identity and swaps the complete project into view. Native RGB samples stream in blocks. Encoded optical maps can temporarily occupy a second buffer. Allow additional memory for previews, the previous project and any in-flight render. A project saves the optical input samples at their selected resolution, including any deliberate reduction during capture. Use the capture format to preserve the complete measurement set.

The [image mask format](../crates/clip-optics/src/archive/mask_file.rs) uses `LSCMSK03`, a little-endian u32 header length, up to 1 MiB of JSON with the drawing and plate settings, the image and a 32-byte SHA-256 digest of the preceding bytes. The image contains row-major RGBA8 with straight alpha, up to 16,777,216 pixels with sides no longer than 16,384. Values are decoded from sRGB and weighted by coverage in linear light before luminance conversion. Saving with the image disabled uses the older JSON format, limited to 1 MiB. The receiving apparatus supplies the source and analyzer.

The separate [capture format](../crates/clip-optics/src/polarimetry/capture.rs) starts with `LSCCAP01`, a little-endian u32 length and UTF-8 JSON up to 128 KiB. The header records the instrument, fit options, manual transforms and one entry per active slot. A null entry has no pixels. Stored frames follow in slot order, followed by the raw 32-byte SHA-256 digest of all preceding bytes. This checksum detects damage, with no claim of authorship. Each frame is limited to 48 megapixels and 16,384 pixels on either side. File exports stream to a temporary sibling and publish only a completed file at an unused name. A 24-megapixel set of six 16-bit RGB frames takes about 824 MiB. Reopening retains the native images in memory, with additional space for previews and fitted maps. Files reads sampled rows for the contact sheet and checks the full digest before copying. The workbench checks it before accepting any changes.

The CPU path uses up to four workers. On supported Linux x86-64 builds, `clip-workbench` feature `optics-cuda` enables an optional [cuFFT](https://docs.nvidia.com/cuda/cufft/) path for original-pixel rendering. It uses double complex transforms, with a CPU fallback when the device path is unavailable. Mask evaluation, image conversion, host transfers and setup still cost time. Keep the default CPU path unless a local measurement supports changing it.

One release run on a Ryzen 9 5900XT and GeForce RTX 3090 gave the following timings. These numbers are indicative, with no guarantee for another machine. FFT medians count transfers. The RGB test includes plan creation and the synthetic high-pass calculation.

| Calculation | CPU | CUDA |
| --- | ---: | ---: |
| 1024² FFT | 1.41 ms | 7.54 ms |
| 2048² FFT | 13.99 ms | 34.93 ms |
| 4096² FFT | 74.34 ms | 140.39 ms |
| 2048 × 1365 RGB | 255 ms | 520 ms |
| 4096 × 2730 RGB | 1131 ms | 1832 ms |

## Validation

Run the numerical tests independently or include the workbench routing, rendering and interaction tests. Run these commands at the workspace root.

```sh
cargo test --locked -p clip-optics
cargo test --locked -p clip-workbench --lib optics::
cargo test --locked -p clip-file-manager optical_
cargo clippy --locked -p clip-optics --all-targets -- -D warnings
```

The tests cover normal, Brewster and critical incidence, local frame rotations, periscopes, polarized splitters, retarders, TIR, glass and coating energy budgets, and physical Stokes vectors. Wave checks include round trips, Parseval, slit and circular diffraction, propagation and focal scaling, 4f inversion, matched and directional filters, fringe spacing and visibility, PSF/MTF, padding and convergence. The capture tests exercise rank, calibration, clipped input, rotation, motion and archive round trips.

The [independent validation script](../scripts/validate_optics.py) runs the Rust [reference example](../crates/clip-optics/examples/reference/main.rs) and compares its numerical arrays to other calculations. The base run needs NumPy and SciPy. Each of the four extra reference packages is optional. Passing a flag requires that package and runs its comparisons.

```sh
python3 -m venv /tmp/lsc-optics-reference
source /tmp/lsc-optics-reference/bin/activate
python -m pip install numpy scipy
python scripts/validate_optics.py
python -m pip install LightPipes==2.1.5 poppy==1.2.1 mitsuba==3.9.1 tmm==0.2.0
python scripts/validate_optics.py --lightpipes --poppy --mitsuba --tmm
```

Representative results from the included cases follow. Errors are relative L2 unless specified. The comparisons isolate numerical conventions. They do not establish accuracy for an arbitrary optical system.

| Reference and case | Observed error |
| --- | ---: |
| SciPy zoom FFT, off-center window | 1.02 × 10⁻¹⁴ |
| SciPy nine-PSF projection, float detector | 2.34 × 10⁻⁸ |
| SciPy incident, transmitted and landed flux | 2.60 × 10⁻¹⁵ |
| Direct matrix transform of a distorted Jones pupil, complex response | 3.60 × 10⁻¹⁵ |
| Independent coherency product, worst focal I/Q/U/V error | 8.65 × 10⁻¹⁶ |
| Independent analyzed PSF, sparse complex OTF with 4 µm square pixel | 1.38 × 10⁻¹⁵ |
| SciPy direct full-frame Mueller convolution, worst photographic I/Q/U/V error | 4.45 × 10⁻⁸ |
| SciPy integrated polarized camera power | 1.54 × 10⁻⁹ |
| Elliptical analyzer, sampled peak relative to the aligned bound | 2.71 × 10⁻¹⁵ |
| Spectral integration of unequal-mirror cavities, finite ports and steady transmission | 1.21 × 10⁻¹³ |
| SciPy refocused angular views and projected solid angle, RGB I/Q/U/V | 2.73 × 10⁻⁸ |
| SciPy four-dimensional radiance interpolation at a displaced pupil | 3.38 × 10⁻⁸ |
| SciPy direct Fresnel integral | 1.03 × 10⁻¹¹ |
| SciPy Fraunhofer field including output phase | 1.53 × 10⁻⁹ |
| SciPy finite, shifted, aberrated two-lens relay at detector | 4.10 × 10⁻¹¹ |
| Direct Fresnel quadrature and two independent coherency matrices, finite lenses, all pupil and detector Stokes components | ≤ 9.45 × 10⁻¹⁵ |
| NumPy spatially varying complex Jones matrix, both coherent detector components | ≤ 5.53 × 10⁻¹⁰ |
| NumPy helical elliptical pupil, direct sum over two independent Stokes points, all four detector components | ≤ 1.79 × 10⁻¹⁵ |
| NumPy tilted, partially polarized illumination, direct coherency matrix, all four detector components | ≤ 1.33 × 10⁻¹⁵ |
| NumPy helical elliptical pupil, unpolarized PSF | 3.22 × 10⁻¹⁵ |
| NumPy partially coherent intensity by direct sum | 4.40 × 10⁻¹⁶ |
| SciPy direct spectral integral of the etalon | 2.63 × 10⁻¹⁴ |
| Dense matrix phase design, convergence and efficiency | 1.74 × 10⁻¹⁵ |
| Discrete phase replay, 32 levels, selected codes identical | 4.27 × 10⁻¹⁵ |
| SciPy calibrated analyzer fit | 3.04 × 10⁻¹⁵ |
| Independent weighted QR reconstruction and reduced χ² | ≤ 5.62 × 10⁻¹⁵ |
| Covariance by perturbing individual readings | 1.22 × 10⁻¹⁰ |
| Analyzer and polarization uncertainty by finite differences | ≤ 4.42 × 10⁻¹¹ |
| LightPipes complex angular envelope after removing a common phase of magnitude 1.34 × 10⁻⁵ rad | 3.07 × 10⁻¹¹ |
| POPPY matrix transform of a truncated asymmetric annulus with 15 Noll terms, PSF | 8.94 × 10⁻¹⁶ |
| POPPY PSF to complex OTF and encircled energy | ≤ 1.03 × 10⁻¹⁵ |
| SciPy simplex spot search, subpixel Strehl | 7.91 × 10⁻¹⁶ |
| [tmm 0.2.0](https://pypi.org/project/tmm/0.2.0/), 240 complex S/P reflection and transmission pairs, max absolute error | 5.40 × 10⁻¹⁵ and 2.57 × 10⁻¹⁵ |
| tmm film absorption (960) and backing absorption (240), max absolute error | 1.78 × 10⁻¹⁴ and 1.00 × 10⁻¹⁵ |
| Mitsuba polarized reflection, 30 cases, maximum absolute Mueller error | 4.44 × 10⁻⁷ |
| Mitsuba GGX visible-facet quadrature, four configurations, maximum absolute error | 7.52 × 10⁻⁶ |

POPPY's FFT-style forward matrix uses the opposite phasor sign in this comparison. Conjugate the pupil before comparing intensities. The [Mitsuba checks](https://mitsuba.readthedocs.io/en/stable/src/api_reference.html#mitsuba.fresnel_polarized) translate phase and polarization conventions before comparing numeric components.

Optional CUDA tests need separate processes for the device and hidden-device cases. The benchmark includes grids with non-power-of-two sides.

```sh
cargo test -p clip-optics --features cuda-fft device_matches_cpu -- --ignored
CUDA_VISIBLE_DEVICES='' cargo test -p clip-optics --features cuda-fft unavailable_device -- --ignored
cargo run --release -p clip-optics --example throughput --features cuda-fft
```

To render the workbench examples offscreen, enable the optional screenshot feature and use a directory outside the repository.

```sh
LSC_OPTICS_SCREENSHOTS=/tmp/lsc-optics-screens cargo test -p clip-workbench --lib \
  --features optics-screenshots optics::bench::wave::screenshots -- --ignored --test-threads=1
```

The car-window examples use the [bundled OPID exposures with attribution](../crates/clip-workbench/assets/optics/README.md).
