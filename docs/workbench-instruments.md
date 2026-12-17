# Workbench instruments

Use **Ctrl+K** to find a tool by name. The [full workbench review](workbench-ui-review.md) covers the other destinations. These notes connect each interaction to its design references and spell out what the visualizations measure. All screenshots are from the native workbench.

| Area | Interaction checked | Result |
|---|---|---|
| [Electronics](#electronics) | Select a formula, edit values on a circuit and probe a curve | Checked all six pages |
| [Uncertainty](#uncertainty-and-expression-entry) | Read the syntax while editing a valid or invalid expression | Evaluated every expression in the guide |
| [Live rig](#live-rig-and-noise) | Follow signal levels, link and unlink hardware returns, bypass effects | Recorded a stereo take on virtual ports |
| [Noise](#live-rig-and-noise) | Tune the filter and change Q while watching the preview | Compared the running filter with the plotted response |
| [Spectrum](#spectrum) | Hover a note to locate its octaves in both plots | Checked A1 through A9 at four sample rates |
| [Fretboard](#fretboard) | Retune a course partner and move a pickup | Checked chords, course playback, winding, string loads and partials |
| [Drums](audio/drums.md) | Play a kit, compare tuning and mic placement, check lug pitches | Tested sympathetic ringing, successive strikes, pedal motion and an offline recording comparison |
| [Charts](#charts-and-meters) | Read axes, labels and overlays in both appearances | Reviewed desktop and compact layouts |
| [Elements](#elements) | Change layouts and find the same element | Checked all 118 targets in every layout |
| [Optics](#optics) | Load, distort, compare and save a photo | Checked folded and off-center images |
| [Speaker box](#speaker-box) | Design, simulate, compare and lay out a cabinet | Reopened a saved design and inspected the exported drawings and cut list |

## Optics

Open a photo, drop it on the workbench or use **Left hand**. Drag on a fitted image to move the optical center. Scroll to zoom around the pointer, then drag to pan. **Split** compares the original with the projection. Hold **Space** for the original and release to return. **Overlay grid** shows how straight lines would bend under the same lens.

![Off-center optical projection clipped at its first fold, with a grid over the instrument photo](assets/optics-clipping.png)

To reproduce the clipped edge, select **Synth**, set **Radial k₁** to −0.450 and **Radial k₂** to −0.250, then turn on **Overlay grid**. Drag the center toward the left side of the image. **Folded edges clipped** appears as soon as the lens would project part of the source back over itself. Adjust **Image scale** to fill more of the frame.

The farthest corner is one unit from the optical center. Before magnification the map is `r′ = r (1 + k₁ r² + k₂ r⁴)`. Lateral color changes k₁ in opposite directions for red and blue. If the radial slope reverses, each channel stops at its first reversal. The preview, grid and exported image all keep the continuous region around the optical center. A lens can regain a positive slope beyond the fold, but those outer pixels would overlap the inner image.

**Save PNG** works at the input resolution. It samples only the inner branch of the inverse, interpolates color with alpha and leaves uncovered pixels transparent. Black around a distorted photo is the viewing surface. The divider, grid, zoom and center marker stay out of the PNG. A check against an independently projected outline covered all 1,769,472 pixels of a centered 1536 × 1152 export. The off-center check used the rounded percentages shown on screen and agreed to within half a pixel at the edge.

The [Sunex simulator](https://www.optics-online.com/DISsim.asp) accepts a photograph in place of a test target. [GIMP](https://docs.gimp.org/3.0/en/gimp-filter-lens-distortion.html) pairs a split preview with optical center controls. [darktable](https://docs.darktable.org/usermanual/development/en/module-reference/processing-modules/lens-correction/) separates distortion, color fringing and scale. [FLOGVIT](https://image.flogvit.com/en/tools/lens-distortion/) uses a reference grid. Here all three views share the same projection.

## Speaker box

1. In **Drivers**, enter the manufacturer's Thiele/Small parameters and mounting dimensions for one woofer. Choose the number of matching woofers and the series or parallel wiring in the top bar. **Scale box** can scale net volume and port count as the driver count changes.
2. In **Box**, choose **Target volume** to find the depth and port length, or **Fixed size** to calculate usable volume and tuning from an existing cabinet. Choose a stock thickness and a window, shelf or cross brace. Enter only additional displacement under **Other solids**. **Fit baffle** sizes the front and centers the openings.
3. Drag the cabinet to orbit, Shift-drag to pan and scroll to zoom. Double-click to fit. Inspect the **Cutaway** and separate the panels with **Explode**.
4. In **Signal**, set input power, source resistance and any high-pass filter. **Pin design** holds a second curve while editing. **Graphs** links all six measurements at the same frequency. **Swap** exchanges the current design with the pinned one.
5. In **Baffle & cuts**, drag a hole or type its center. Resolve collisions and insufficient depth before exporting the SVG or CSV. The SVG is a full-size millimeter drawing. Stock sizes exclude saw kerf. Wedges and hexagons need trimming and bevels. Check each cutout against the actual driver drawing.
6. Save the editable JSON in **Project**. Reopen it from disk, paste its contents or drop the file onto the tool. If a load finishes after you edit the design, the newer design stays in place until you explicitly apply the incoming one.

**Box** offers a rectangular shell, a full sloping back (1 in 3), a half-height sloping back (2 in 3) and a regular hexagonal prism. The front stays flat. Depth is the maximum outside depth. **Opposed pairs** puts matched woofers on the left and right, with any ducts on the front. The count includes both sides. In **Baffle & cuts**, select **Sides** to drag a linked pair or **Front** to place the ports. Side coordinates measure depth from the outside front and height from the top of the box. The SVG contains separate full-size patterns for the two side panels as seen from outside. A hexagon turns to put its flat faces on the sides. Recheck placement when importing an older opposed design. Wire both cones for simultaneous outward travel.

If a straight port collides with a wall, brace or side basket, the preview stops at the obstruction. The entered length stays intact. Check the dimensions in **Box**. Where a solution fits, the suggested button increases **Net volume** at the chosen tuning, or **Depth** at the chosen duct length in Fixed size. It also allows one equivalent port diameter of clearance. **Undo** restores your previous settings.

Nominal driver sizes provide starting estimates for the rim, cutout, effective area, depth and displacement. Enter the actual dimensions and the manufacturer's acoustic parameters before building.

![Hexagonal cutaway with opposed drivers, two ducts and a window brace](assets/speaker-opposed.png)

![Four side woofers in a wedge with a pinned comparison of response and peak cone travel](assets/speaker-cutaway.png)

### Interior and response optimization

Open **Science → Speaker box → Interior**. The side section looks into the cabinet with its front on the left. On wide screens an orbitable cutaway sits beside it. **Pin design** before changing a layout to keep a reference for **Graphs**.

- **Panels** lets you draw up to eight full-width dividers. Drag a panel to move it or drag A and B to change its angle. Enter exact endpoint depths and heights from the outside front and top. A center opening splits the stock into two pieces. Select a panel and press Delete to remove it.
- **Deflector**, **Partition** and **Dual chamber** start with an angled panel, a partial wall or a divider with a central coupling slot. Set passage width and fold pairs before choosing **Labyrinth** or **Transmission line**. Layouts replace existing dividers, straighten the duct and clear conflicting bracing. **Open** removes dividers and straightens the duct. Undo restores the previous design.
- **Transmission line** fixes the outside size and replaces the vent with a short front slot. For a regular folded path, the dashed guide estimates the centerline distance from the back of the driver to the vent inlet. Edit **Path ≈** in fixed size to adjust cabinet depth. The [transmission line reference](https://quarter-wave.com/TLs/TL_Anatomy.pdf) gives background on this arrangement. The spatial calculation uses the actual air passages. Nominal Fb is a lumped estimate and can differ substantially from the resonances of a folded line.
- **Duct** places one or two right-angle bends in a round tube or slot. Turn depth and rise are centerline dimensions. The final leg uses the remaining length. If the duct hits the cabinet, try the suggested bend fit to preserve length and tuning. The CSV lists centerline lengths for round legs and oversize blanks for mitered slot walls. Use the SVG side layout to check angles and trim stock.
- **Lining** applies damping to selected walls. The [Miki porous-layer model](https://apmr.matelys.com/PropagationModels/MotionlessSkeleton/DelanyBazleyMikiModel.html) supplies the dissipative part of a rigid-backed layer's admittance. Thickness, coverage and the modal pressure at each wall affect loss. Polyester, foam and mineral wool use illustrative flow resistivities of 6,000, 12,000 and 25,000 Pa·s/m². These are estimates, especially at low frequencies. The model excludes changes in effective compliance and physical clearance from lining.

**Optimize** runs three rounds of local search in the background. Pick Deeper, Balanced, Flatter, Less excursion or Lower port speed. Set the reference band and check only the variables that can change. The search keeps the same drivers and input power. Target-volume designs can vary cabinet volume by up to 20% when enabled. The search skips invalid geometry and disconnected cavities. Changing the design or search options cancels the previous result.

The table reports the first sustained crossing 3 dB below the band's mean level, RMS ripple about that mean on a logarithmic sweep, and peak excursion and vent speed over the full sweep. The score penalizes lost output and increasing overload. A better score can still exceed Xmax or the vent speed guideline. Compare both curves and switch between **Current** and **Proposed** to inspect the geometry. **Apply design** is undoable. **Discard** leaves the cabinet untouched.

![Comparing a proposed speaker interior with its existing response and cone travel](assets/speaker-interior.png)

### Comparing enclosures

**Spatial** is the default. Choose **Pin design**, change the shape or move an opening, then use **Graphs** to compare both designs under the same listening conditions. **Listener** rotates horizontally from 0° in front to +90° on the right, −90° on the left and ±180° behind. The camera moves independently. The first three rigid-cavity modes can lie above the 5–300 Hz sweep or be weakly excited by a particular layout. **Mode Q** controls standing-wave damping. Its default of 15 is an estimate. The port leakage setting is separate.

The interior solver connects air cells across open faces. Sloping walls, ducts and brace openings change where pressure waves can travel. A reduced modal basis includes the forcing at each piston and duct inlet. The uniform mode uses the exact net volume. A coupled electrical and mechanical calculation solves the branch currents and individual volume flows, including propagation along the centerline of end-corrected vents. The exterior solver estimates diffraction on the rigid cabinet by applying a reciprocal plane wave from the listener direction, averaging the resulting pressure across each aperture and summing the radiated signals with phase. Background reading includes [cabinet modal analysis](https://www.sciencedirect.com/science/article/pii/0003682X9500065H) and [acoustic boundary elements](https://www.mdpi.com/2076-3417/9/8/1642).

**Classic** uses uniform chamber pressure and an infinite baffle. The tool labels this preview while a spatial calculation is running or unavailable. Spatial CSV and pinned comparison wait for valid solutions. SPL is the far-field estimate referenced to 1 m in free space for Spatial, or in half-space for Classic. Relative response uses the corresponding reference in each mode. The low cutoffs use the first upward crossings. Cone travel and vent speed report the largest peak across the array. The input voltage follows the chosen power and array DC resistance.

These are linear estimates for up to eight matched woofers sharing a connected air space. The finite grid approximates angled surfaces and thin braces. A narrow opening can become unresolved. Widen it if the solver reports an isolated pocket. The model treats driver baskets and extra solids as displacement, assumes rigid panels, and uses a lossless duct with an equal-area correction for slots. Bends change the volume occupied in the mesh and the inlet position. Local turbulence and additional bend losses are omitted. External diffraction affects radiated pressure without feeding radiation impedance back into the motors. The model omits room gain, panel vibration, turbulence, thermal limits and power compression. The excursion-based power estimate applies to this sweep and filter only.

Checks include the sealed resonance and Q, an independent fourth-order vented response, series and parallel scaling, both high-pass slopes, reverse volume calculations, panel fit and a drawing with a manually relocated port. The enclosure vocabulary follows [Klippel's parameter reference](https://klippel.de/know-how/measurements/transducer-parameters/parameters-of-the-enclosure.html). [Klippel SIM2](https://docs.klippel.de/db-lab/latest/simulation-auralisation/sim2/sim2.html) and [Micka](https://www.micka.de/en/index.php) informed the choice of plots and comparison controls.

[SubForge](https://subforge.studio/) connects a frequency probe with an exploded assembly. [Solvex Audio](https://nordbassaudio.com/) puts fit checks next to the design. [BassBox Pro](https://www.ht-audio.com/pages/BassBoxPro.html) keeps a response preview per design, [00 Audio](https://simulator.00aud.io/) lets builders compare power and excursion, and [SubBox](https://subbox.pro/en/online-calculator-help/) distinguishes usable air volume from component displacement.

## Electronics

**Ohm’s law** has a wheel of twelve formulas. Select a sector and type the two known quantities. The equation, remaining values and plotted operating point change together. [OhmPlay](https://www.ohmplay.com/en/tools/ohms-law/) pairs numerical entry with the substituted equations and [MechSimulator](https://mechsimulator.com/tools/ohms-law/) places measurements at the circuit.

![Ohm’s law formula wheel and the corresponding current curve](assets/electronics-ohm.png)

**Voltage divider** puts editable values beside the resistor bands. Enter a load or drag on the plot to see how it changes output and dissipation. Clear the load for an open circuit. Bands describe the nominal resistance. [All About Circuits](https://www.allaboutcircuits.com/tools/voltage-divider-calculator/) keeps the schematic beside the values. [KiCad](https://docs.kicad.org/master/en/pcb_calculator/pcb_calculator.html) provides separate code and preferred-value references.

**LED resistor** lets you pick a color, specify the supply, number in series and target current, or enter a custom forward drop. The solid dot is the target. The ring shows the intersection with the load line for the next E24 resistor at or above the ideal value. Drag vertically on the graph to change the target. [All About Circuits](https://www.allaboutcircuits.com/tools/led-resistor-calculator/) and [PickettCalc](https://pickettech.com/PickettCalc) both tie a color choice to a forward drop.

![Red LED with the target point, E24 load line and operating point](assets/electronics-led.png)

The six curves interpolate typical 25 °C data between 1 and 20 mA. Samples are approximate readings from the graphs on page 3 of Kingbright's [RGB](https://www.kingbrightusa.com/images/catalog/SPEC/WP154A4SUREQBFZGC.pdf#page=3), [orange](https://www.kingbrightusa.com/images/catalog/SPEC/WP7113SEC.pdf#page=3), [yellow](https://www.kingbrightusa.com/images/catalog/SPEC/WP7113SYCK.pdf#page=3) and [white](https://www.kingbrightusa.com/images/catalog/SPEC/WP7113VW1C.pdf#page=3) datasheets. Another LED of the same color may behave differently. Check the part's ratings, temperature and tolerance before choosing components.

**RC & reactance** uses the same frequency for the circuit, numerical results and plotted probe. Drag along the plot or set it to cutoff. [Amptronex](https://www.amptronex.com/filter-bode-plot) pairs component controls and response views, the [RC MicroSim](https://dmccreary.github.io/circuits/sims/filter-frequency-response/) links cutoff and the frequency axis, and [Ground Plane Studio](https://groundplanestudio.com/calculators/reactance) compares reactances at a chosen frequency.

**Part markings** shows the marking on the component. **Reference** lets you select a preferred-value series and see the nearest part and error. [PickettCalc](https://pickettech.com/PickettCalc) and [Electronics Tools](https://electronics.tools/) informed the band editor and nearby-value lookup.

## Uncertainty and expression entry

Read the syntax below the histogram even when an expression is incomplete. Each `10~20` is an independent normal input centered at 15 with standard deviation 2.5. These endpoints are two standard deviations from the mean, so samples can extend beyond them. The output interval uses sampled quantiles. Drag the threshold to read tail probabilities.

[Unsure](https://filiph.github.io/unsure/) uses a tilde for estimates. [Squiggle](https://www.squiggle-language.com/docs/Guides/DistributionCreation) distinguishes quantiles from distribution parameters. The short guide makes that distinction explicit. [GeoGebra](https://geogebra.github.io/docs/manual/en/Input_Bar/), [Desmos](https://help.desmos.com/hc/en-us/articles/202529279-Desmos-Graphing-Calculator-User-Guide) and [Uncertainty Calculator](https://uncertaintycalculator.com/) informed the placement of syntax next to the work. The Standard calculator has a **Syntax** reference. Reading a guide leaves the current expression intact.

## Live rig and noise

The [routing guide](../crates/clip-workbench/assets/live_audio/README.md) explains signal order, optional ports and the link control. Tests used virtual PipeWire sources and a stereo WAV capture. No physical pedalboard or microphone was required. For the [running instrument mixer](assets/live-rig.png), the tuner follows the input, the stereo return precedes the amp and cabinet, and monitor level is independent of the recorder.

[Ableton Live](https://www.ableton.com/en/manual/mixing/) pairs gain controls with metering. [Bitwig](https://www.bitwig.com/userguide/latest/the_mix_view/) keeps strips aligned as available height changes. [RME TotalMix](https://www.rme-audio.de/totalmix-fx.html) separates hardware and monitor paths. [qpwgraph](https://github.com/rncbc/qpwgraph/blob/main/docs/qpwgraph-user_manual.md) makes direction visible in the routing itself.

Use **Save routing** in Live rig or Generator to store the shared PipeWire patch, rate and effects selections. Changes are written to the active `config.toml` under `[workbench.live_audio]`.

![Generator after saving a 96 kHz routing setup](assets/generator-routing.png)

**Generator → Noise** offers an unfiltered source and low-pass, high-pass and band-pass modes. Drag the response to tune. The two plots distinguish filter gain from the level of the resulting source. A resonant filter can push peaks above full scale. The [REW generator](https://www.roomeqwizard.com/help/help_en-GB/html/siggen.html) and [Audio Test Bench](https://github.com/Michael-pdlsn/Audio-Test-Bench) informed the source grouping and preview.

![Noise filter with a high Q setting and the resulting waveform beyond full scale](assets/noise-filter.png)

## Spectrum

In **Audio → Spectrum**, hover a note in the color key to highlight that note across octaves. For example, A2 at 110 Hz, A3 at 220 Hz and A4 at 440 Hz all appear violet. Changing **A4** shifts the bands in both plots and shares the tuning reference with the tuner. Hover either plot to read the nearest note, frequency and level.

Each plot has its own FFT size and window. At 48 kHz, **Live** starts at 4,096 samples (85 ms, 11.72 Hz per bin) and **Waterfall** at 16,384 samples (341 ms, 2.93 Hz per bin). Try 1,024 for attacks or 32,768 for closely spaced bass notes. The size menu shows the duration and bin spacing at the selected sample rate. The waterfall labels show elapsed time from the newest displayed row.

Hann works well for general listening. Blackman–Harris reduces spectral leakage at the cost of wider peaks. Rectangular works best when a whole number of cycles fits in the window. The plots combine stereo channel power so opposite-polarity signals remain visible. Short FFTs overlap and keep the loudest level in each bin per meter update. Changing the live transform clears peak hold. Changing the waterfall transform starts fresh rows. Either change resumes a frozen display.

![The A key highlights the A peaks across the spectrum and spectrogram](assets/spectrum-octaves.png)

The [ColorChord display](https://github.com/cnlohr/colorchord/blob/949eddff626cc44b5e1cc21167d0c91fa2fe9145/ecc3/test/test.c#L194) inspired the repeating colors. Each semitone has a distinct hue. Height shows level in the live trace, and stronger colors show louder sounds in the spectrogram. The top reading identifies the strongest spectral peak, which can be a harmonic. A curve fitted to the neighboring FFT bins improves the frequency estimate for isolated bass tones. Closely spaced tones can still merge.

## Fretboard

In **Audio → Fretboard**, choose guitar or bass and a string count. **12 (6×2)** is a six-course guitar, **8 (4×2)** and **12 (4×3)** are four-course basses. The letter after each course number identifies a physical string. Every string can have its own open note, cents offset, gauge and winding. Layouts keep separate edits and undo histories while the workbench stays open.

Open **Saved guitars** or **Saved basses** to load an instrument. Your setups appear above the factory instruments. Each factory row shows the number of physical strings, scale length in inches and pickup or course arrangement. Try S’master for the combination of middle and slanted bridge coils, G-Stretch for compact humbuckers, or Pocket P for a split pickup with flatwounds.

![Guitar menu with ten setups, their scale lengths and voices](assets/fretboard-presets.png)

Factory settings are editable starting points. Some dimensions and layouts follow published specifications for a [three-single-coil guitar](https://www.fender.com/products/player-ii-stratocaster), a [short-scale offset](https://audioculture.co.nz/articles/ten-guitars-nz-made-guitars), a [multiscale seven-string](https://www.schecterguitars.com/Reaper-7-Multiscale) and an [extended-range bass](https://dingwallguitars.com/bass/ng-adam-nolly-getgood-signature/). Pickup position, electrical values and setup are estimates. Factory recall keeps your handedness and A4 reference.

Choose **Save as…**, type a name and press Enter to save your own version. Personal setups include all strings, pickup settings, fret count and spacing, handedness and A4 reference. An asterisk marks changes. Choose **Save as…** again to replace, copy or remove a personal setup. You can use the same name in both libraries. They live under `[workbench.guitars]` and `[workbench.basses]` in the active `config.toml`. Earlier bass entries in the guitar table still appear under Bass. The key and scale stay put when switching instruments.

**Comp** starts on at 50% for fretboard playback. Drag down for more pick definition and faster recovery between notes. Drag up to catch peaks earlier and hold the sound more evenly. Double-click to return to 50%. Open the arrow to watch the settings track **Amount**. Edits to threshold, ratio, attack and release shift their respective curves, so you can keep a longer attack as you turn up compression.

| Amount | Threshold | Ratio | Attack | Release |
| --- | --- | --- | --- | --- |
| 0% | −16 dBFS | 1∶1 | 24 ms | 90 ms |
| 50% | −28 dBFS | 3∶1 | 12 ms | 140 ms |
| 100% | −40 dBFS | 7∶1 | 6 ms | 190 ms |

The release setting controls the initial recovery. A sustained phrase builds a slower tail. The design takes cues from [Yamaha’s linked control](https://usa.yamaha.com/audio/portable-pa/products/mixers/mg/specs.html), the [Cali76 Compact Bass timing examples](https://origineffects.com/wp-content/uploads/2016/05/Origin-Effects-Cali76-Compact-Bass-Owners-Manual-Guitar-Pedal.pdf) and [Universal Audio’s description of optical recovery](https://help.uaudio.com/hc/en-us/articles/215779663-A-History-of-the-Teletronix-LA-2A-Leveling-Amplifier). The control ranges and timing curves are specific to the workbench.

**Auto makeup** compensates for part of the gain reduction. You can also set makeup, wet blend and final level manually. The detector’s 80 Hz high-pass helps keep low strings from dominating the gain reduction. Press Space while adjusting to hear another pluck.

Choose **Amp** and **Cab** independently. Both menus offer guitar and bass choices for any instrument. Try **Divide** with **4×10 + horn** for a driven bass with a clean low band, or **dUg DP-3X** with **Cab** off for a direct pedal sound. Models marked **+ cab** already include a cabinet. Turn **Drive** up to push the amp harder. Each decibel of added input takes a decibel off the output. Perceived volume can still change as the amp saturates. Double-click to restore the starting gains. Under **EQ**, edit either input or output independently to set a new center for Drive. Both gains stop together at the first limit. Low, mid and high stay independent. The arrows by **Volume** and **Tone** open their circuit controls in place.

Press Space to audition the selection. **Bypass** lets you hear the direct pickup signal on the next pluck. For custom files, enter the paths and choose **Load**. Use 48 kHz NAM models and 48 kHz mono or stereo WAV impulse responses up to two seconds long. When a custom IR amplifies some frequencies, the preview attenuates both channels equally to keep its loudest frequency at unity gain. These controls stay independent of the live rig and the saved instrument. MIDI voices and hand-picked chords share one amp input. The harmonics graph stays at the pickup output.

Use **Open** to drag by semitones or type a pitch such as F#2 or Bb1. Enter 46 or 0.046 for a .046-inch string. **Multiscale** interpolates the two scale lengths across courses. The neutral fret stays straight. **True spacing** uses equal-tempered fret distances. The even view spreads the higher frets out for reading.

The tuning menu lists open pitches from low to high. **All 4ths down** lowers E, A, D and G by one semitone. **All 4ths up** raises B and high E by one semitone. **All 5ths** spans C2 to B4 and **M3** spans E2 to C4. **Open major** offers one voicing per key. Seven- and eight-string guitars extend these voicings below the six standard courses. The 12-string guitar keeps its octave and unison pairs. Tuning changes keep the current gauges, so check the calculated tension after large pitch changes.

![A 12-string bass with one partner of the highest course retuned independently](assets/fretboard-courses.png)

Choose a key and pattern, then toggle intervals to customize the notes. Each interval keeps its color across strings, octaves and key changes. Coral marks the root (**R**). Hover a note to find the same pitch elsewhere, right-click to set the root, or click to inspect a string at that fret. The layout takes inspiration from [Grunfy Scaler](https://www.grunfy.com/scaler.html).

The open-string loads use the [D’Addario string tension reference](https://device.report/m/ea91805d4f5c447cae5692fbbbbd79a09aa73e602d19d68a1aa8ac541b24c20f). In inches and pounds, tension is unit weight × (2 × scale length × frequency)² / 386.4. The **Wrap** menu selects **Plain** steel, **Round** nickel roundwounds or **Flats** stainless flatwounds. The wound-string tables interpolate the XL and Chromes unit weights separately for guitar and bass by cross-sectional area. Older saved instruments with Wound selected load as Round. Outside the table it scales the nearest weight by area. Different constructions can give different loads at the same gauge.

![A G major chord with the spectrum focused on the high G](assets/fretboard-harmonics.png)

Click a position and press **Space** or **Pluck** to hear it. **Shift-click** adds or removes notes. Picking a different fret on the same string replaces its previous fret. A plain click returns to one position. **Play whole course** starts enabled for paired and triple strings. Turn it off to play partners individually. The blue outline marks the string shown in the spectrum. Gold outlines mark the other strings that will sound.

**MIDI** listens to all inputs while the fretboard is open. The number shows connected inputs. Click it to mute MIDI and release the notes. MIDI velocity scales pluck force. The allocator favors the lowest playable fret on a free course, then a sustained note, then the oldest held note on a playable course. With **Play whole course** enabled, the main string determines the requested pitch. Out-of-range notes are ignored. Note releases and the sustain pedal are tracked separately for each port and channel.

Enable **Play on click** to hear each selection immediately. Each pluck gives every physical string its own random offset within ±1.5 cents. The offset stays constant while the note rings and leaves the stored tuning, tension and plotted frequencies unchanged. The pickup mix, tone and volume respond while the strings ring. Drag either dial vertically to adjust it and double-click to reset.

Under **Pickups & harmonics**, the strip on the left marks the open nut and a finger shows a fretted stop. The saddle on the right marks the bridge. Drag **N** (neck), **M** (middle), **B** (bridge) and **P** (pluck) along the vibrating string. Choose a pickup type in the Middle row to change the three-way switch to five positions. The center position then selects the middle pickup alone, and the adjacent positions combine it with the neck or bridge. Set Middle to Off to restore the neck and bridge combination. The instrument saves the pickup selection and both dials.

Pickup positions stay in millimeters from the bridge as you fret higher. The pluck position stays at the chosen fraction of vibrating length. Try a 50% pluck to suppress even harmonics. Hover a bar to read the harmonic number, note, frequency and level relative to the strongest partial.

### Pickup placement and wiring

Open the arrow beside a pickup type and drag the colored ends in the diagram. Positive angles move the treble end toward the bridge. The main distance field measures from the middle of the bridge. The diagram and the string strip account for the individual saddle offsets of a multiscale bridge. **Split P** places the two halves over different groups of courses. Use negative stagger to reverse them. **Course spacing** is shared by all pickups.

![Active split pickup with a 20 mm stagger and adjustable winding](assets/fretboard-split.png)

Changing the type loads representative coil values. Set the winding count first, then enter measured DC resistance, inductance and capacitance. The winding estimate scales resistance with turns and inductance with turns squared. **Gap** is the pole-to-string clearance. Magnetic pull estimates the force gradient at a 2.5 mm gap. Even a pickup outside the selected signal path exerts a small pull. Pluck again to hear changes in pitch.

The arrows by **Volume** and **Tone** expose the pot values, tone capacitor, cable capacitance and amplifier input resistance. The [pickup circuit](https://schematicsforfree.com/files/Audio/Circuits/Musician/Instruments/Guitars/The%20Secrets%20of%20Electric%20Guitar%20Pickups%20by%20Helmuth%20E.%20W.pdf) uses a voltage source with series winding resistance and inductance, shunted by coil capacitance. Selected pickups feed a parallel bus. Active mode adds an ideal buffer with 1 MΩ input and 1 kΩ output, with adjustable gain. The dial positions use linear resistance tapers.

### How the preview works

**Force** sets the pick load in newtons. At a fixed force a tighter string moves less. The model projects a 1.2 mm wide pluck onto the string’s vibration modes, then samples their velocity at each [pickup aperture](https://till.com/articles/PickupResponse/). The illustrative widths are 6 mm for a single coil, 13 mm for a P-90 and two 7 mm apertures 18 mm apart for a humbucker. Level is relative to the strongest partial. The chart shows settled frequencies and the estimated pitch rise at the attack. Hover a bar for its offset from an exact harmonic.

![The low B on a five-string bass with a .130-inch flatwound at 34.8 lb](assets/fretboard-low-b.png)

The string keeps its open tension as the fret shortens the vibrating length. Bending stiffness raises upper partials above exact multiples of the tuned frequency. The model uses the [stiff-string relation and bass measurements from Kemp](https://doi.org/10.1007/s42452-020-2391-2), estimating steel core diameter separately for wound guitar and bass strings. The underlying bass string losses use the paper’s simulation targets at 600 Hz and 8 kHz. The audible decay also includes the measured trend for upper harmonics to fade faster on shorter strings. It allows up to 192 partials to cover the attack on a low B. Guitar uses up to 128. Both stop at 20 kHz and playback excludes modes too close to the output Nyquist frequency.

The initial pull stretches the string. Its extra tension falls as the note loses energy, following the [energy-based approach to pitch glide](https://doi.org/10.1121/1.3651097). The [frequency-dependent losses](https://euphonics.org/wp-content/uploads/2022/03/Guitar_II.pdf) use illustrative coefficients for each construction. Core geometry, magnetic coupling and damping vary by set. The [magnetic effect of pickup height](https://pubs.aip.org/asa/poma/article/58/1/035035/3403020/The-influence-of-single-coil-pickup-height-on) is approximated as a local change in stiffness. The string model omits two-axis motion, body resonances and fret buzz. Amp and speaker coloration depend on the selected NAM and cabinet IR. Use it to compare settings rather than predict an exact instrument recording.

Guitars and basses use separate pick-release and decay curves. The guitar also has a brief attack transient. Active pickups include preamp input loading and AC coupling, with a lower cutoff for bass. See [DI calibration and listening limitations](fretboard-di.md) for the recordings, measurements and reproduction steps.

## Elements

Select an element and move across **Phases** to inspect pressure and temperature. The pressure scale is logarithmic. The [data notes](../crates/clip-workbench/src/tools/science/chemistry/phase/SOURCES.md) distinguish measured fits from estimates and document the supported ranges. Formula mass accepts an ordinary period as a hydrate separator. For example, type `CuSO4.5H2O`.


Switch between the grid, Benfey spiral, Hyde loops and Moran hexagons. Search, selection, properties and family filtering are shared. Double-click an element or choose **Locate** to zoom to it. Pan by dragging and use **Fit** to see the whole table. All layouts use the current 118 named elements. The cells show relationships, with no size encoding for atomic mass or radius.

![Periodic table with regular, flat-topped hexagons and a shared element inspector](assets/elements-hex.png)

The [Royal Society of Chemistry](https://periodic-table.rsc.org/) and [Ptable](https://ptable.com/) keep the selected element as the focus. The [Science History Institute archive](https://digital.sciencehistory.org/works/9p290b30x) and [interactive Benfey table](https://www.periodictable.education/tables/benfey/) show the periods as a continuous spiral. The supplied J. F. Hyde diagram places silicon at the junction of three lobes. [Jeff Moran's spiral](https://www.periodicspiral.com/) and [development notes](https://www.periodicspiral.com/story/) explain the hexagonal walk. These layouts use generated geometry and upright text. Tests check every cell center, sampled interiors and the equality of radius and edge length at multiple zoom levels and screen sizes.

## Charts and meters

[Datawrapper](https://www.datawrapper.de/academy/dark-mode-in-embedded-datawrapper-visualizations) adapts charts to the host appearance. [Office's chart guidelines](https://learn.microsoft.com/en-us/office/dev/add-ins/design/data-visualization-guidelines) keep axes legible while letting the grid recede. [REW](https://www.roomeqwizard.com/help/help/html/overlays.html) shares cursor readings across traces and [Audacity](https://manual.audacityteam.org/man/themes.html) distinguishes levels across themes. Workbench plots use neutral surfaces in both appearances and reserve color for traces, selections and warnings.

Review passes used the running application at 883 × 552, 1177 × 736, 1766 × 993 and 3532 × 1987, plus focused widget tests. Desktop checks included changing parameters by dragging, switching appearances, following live meters and saving a design to a new file. File drops on X11 and Wayland loaded a photo in Optics and a two-driver project in Speaker box. Undo and redo restored the expected designs, and an invalid file left the current design intact. The screenshots above use the project’s own photographs and isolated fixtures.

## Hardware

Open **Hardware** after **Data**, press F13, or use Ctrl+K to find an individual tool.

- **Keyboard tester** starts only after you click **Start test**. The reference layout shows US key positions. Keys outside that layout appear below it. While testing, the workbench routes physical presses and releases to the tester, including Escape and function keys. Desktop shortcuts can still intercept events. Click **Stop test** or switch windows to release capture.
- **Webcam** uses `v4l2-ctl` from v4l-utils to find capture devices and discrete sizes. Choose a camera and resolution, then **Start preview**. FFmpeg supplies the frames. **Take picture** stops the camera and freezes the frame for PNG export. Changing cameras or leaving the page drops the preview.
- **HackRF** uses `hackrf_transfer` in receive mode with antenna power and the RF amplifier disabled. Press **Start RX** and click the spectrum or waterfall to tune. The center line marks the selected frequency. The shaded region shows the passband. LNA and VGA change receive gain. The plot reads digital levels in dBFS. **Listen** enables mono audio. Choose WFM for broadcast FM, NFM for narrow FM, AM for envelope detection, USB or LSB for single sideband, or CW for a 700 Hz beat tone. Squelch mutes the audio below the selected channel level. Leaving this page ends reception.

![The keyboard tester distinguishes held keys from previously tested keys](assets/hardware-keyboard.png)

## Calendar and countdowns

Drag across any of the three months in **Time → Date math** to set a range in either direction. In **Timers**, starting a countdown saves its deadline in `countdowns.json` beside the user configuration. A single worker stays in the desktop session while countdowns are active. It sends expiry alerts through the desktop notification service and exits when there are no active timers. A paused timer retains its remaining duration. Delivery requires a running session and a notification service.
