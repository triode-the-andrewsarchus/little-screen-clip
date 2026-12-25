# Workbench instruments

| Area | Interaction checked | Result |
|---|---|---|
| [Electronics](workbench-instruments-user.md#electronics) | Select a formula, edit values on a circuit and probe a curve | Checked all six pages |
| [Uncertainty](workbench-instruments-user.md#uncertainty-and-expression-entry) | Read the syntax while editing a valid or invalid expression | Evaluated every expression in the guide |
| [Live rig](workbench-instruments-user.md#live-rig-and-noise) | Follow signal levels, link and unlink hardware returns, bypass effects | Recorded a stereo take on virtual ports |
| [Noise](workbench-instruments-user.md#live-rig-and-noise) | Tune the filter and change Q while watching the preview | Compared the running filter with the plotted response |
| [Spectrum](workbench-instruments-user.md#spectrum) | Hover a note to locate its octaves in both plots | Checked A1 through A9 at four sample rates |
| [Fretboard](workbench-instruments-user.md#fretboard) | Retune a course partner and move a pickup | Checked chords, course playback, winding, string loads and partials |
| [Drums](audio/drums-user.md) | Play a kit, compare tuning and mic placement, check lug pitches | Tested sympathetic ringing, successive strikes, pedal motion and an offline recording comparison |
| [Charts](workbench-instruments-user.md#charts-and-meters) | Read axes, labels and overlays in both appearances | Reviewed desktop and compact layouts |
| [Elements](workbench-instruments-user.md#elements) | Change layouts and find the same element | Checked all 118 targets in every layout |
| [Optics](workbench-instruments-user.md#optics) | Load, distort, compare and save a photo | Checked folded and off-center images |
| [Speaker box](workbench-instruments-user.md#speaker-box) | Design, simulate, compare and lay out a cabinet | Reopened a saved design and inspected the exported drawings and cut list |

## How the fretboard preview works

**Force** sets the pick load in newtons. At a fixed force a tighter string moves less. The model projects a 1.2 mm wide pluck onto the string’s vibration modes, then samples their velocity at each [pickup aperture](https://till.com/articles/PickupResponse/). The illustrative widths are 6 mm for a single coil, 13 mm for a P-90 and two 7 mm apertures 18 mm apart for a humbucker. Level is relative to the strongest partial. The chart shows settled frequencies and the estimated pitch rise at the attack. Hover a bar for its offset from an exact harmonic.

The string keeps its open tension as the fret shortens the vibrating length. Bending stiffness raises upper partials above exact multiples of the tuned frequency. The model uses the [stiff-string relation and bass measurements from Kemp](https://doi.org/10.1007/s42452-020-2391-2), estimating steel core diameter separately for wound guitar and bass strings. The underlying bass string losses use the paper’s simulation targets at 600 Hz and 8 kHz. The audible decay also includes the measured trend for upper harmonics to fade faster on shorter strings. It allows up to 192 partials to cover the attack on a low B. Guitar uses up to 128. Both stop at 20 kHz and playback excludes modes too close to the output Nyquist frequency.

The initial pull stretches the string. Its extra tension falls as the note loses energy, following the [energy-based approach to pitch glide](https://doi.org/10.1121/1.3651097). The [frequency-dependent losses](https://euphonics.org/wp-content/uploads/2022/03/Guitar_II.pdf) use illustrative coefficients for each construction. Core geometry, magnetic coupling and damping vary by set. The [magnetic effect of pickup height](https://pubs.aip.org/asa/poma/article/58/1/035035/3403020/The-influence-of-single-coil-pickup-height-on) is approximated as a local change in stiffness. The string model omits two-axis motion, body resonances and fret buzz. Amp and speaker coloration depend on the selected NAM and cabinet IR. Use it to compare settings rather than predict an exact instrument recording.

Guitars and basses use separate pick-release and decay curves. The guitar also has a brief attack transient. Active pickups include preamp input loading and AC coupling, with a lower cutoff for bass. See [DI calibration and listening limitations](fretboard-di-dev.md) for the recordings, measurements and reproduction steps.

Tests used virtual PipeWire sources and a stereo WAV capture. No physical pedalboard or microphone was required.

Review passes used the running application at 883 × 552, 1177 × 736, 1766 × 993 and 3532 × 1987, plus focused widget tests. Desktop checks included changing parameters by dragging, switching appearances, following live meters and saving a design to a new file. File drops on X11 and Wayland loaded a photo in Optics and a two-driver project in Speaker box. Undo and redo restored the expected designs, and an invalid file left the current design intact.
