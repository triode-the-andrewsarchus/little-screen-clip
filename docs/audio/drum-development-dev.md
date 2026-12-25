# Drum workbench development

Each pass should check the result in the running workbench or on rendered audio. Keep the WAVs, external measurements and screenshots outside git.

- [x] Replace point-independent resonances with a spatial membrane, mallet interaction, paired heads and position-sensitive pickups. Recheck against the recorded kits and test repeated strokes.
- [x] Show captured displacement from the audio solver with slow playback, freeze, scrubbing and a selectable strike point. Make microphone placement visible and adjustable from the kit.
- [x] Expand plate construction, bell and edge geometry, cutouts, stick choice, nonlinear wash and the hat pair. Provide contrasting, editable instruments. Check bell, bow and edge against recordings.
- [x] Build a mixer with meters, channel isolation, pan and separate source-to-mic bleed. Verify routing, mono and phase relationships.
- [x] Refine focused tuning and strike analysis. Check dynamics, changing tension and microphone placement with matched hits.
- [x] Model inter-drum travel time and two-way wire contact. Compare snare and timpani spectra and decays with recordings.
- [x] Check kit performance, MIDI articulations, preset recall and pad editing in desktop captures and tests. Physical e-kit input remains unverified.
- [x] Compare China and splash recordings, bell vs bow and pedal actions. Recheck simulated attacks and room tails.
- [x] Bring per-lug tuning into the sound model. Test against rotated and even tension patterns and check the Tune view at 1080p.
- [x] Show both moving hi-hat plates and their gap, and check controller motion while playing.
- [x] Arrange a kit by dragging, swapping or mirroring pieces. Follow changes through overhead timing, close-mic spill, room paths and sympathetic drive. Test undo and old kits.
- [x] Check differences between the bell, bow and edge of a ride, the lateral attack in paired overhead recordings and the high-frequency balance of kick beaters.
- [x] Give the room pair independent placement, early reflections and a diffuse tail. Check decay, routing isolation and stereo timing.
- [x] Compare the same articulation across a range of velocities and playing positions, plus doubles, rolls and flams. Check Space, MIDI, looping, held notes and chokes.
- [x] Couple the stick to a ringing cymbal over a finite contact time. Check the attack against bell, bow and edge measurements and expose the contact trace.
- [x] Refine kick beater mass, contact patch and sustained pressure. Check open rebounds against buried strokes.
- [x] Give each close microphone an independent polar pattern and azimuth. Verify underside bleed, off-axis rejection, proximity and polarity.
- [x] Keep kit names, save targets and separate undo histories accurate across A/B changes and save failures.
- [x] Make it possible to capture a passage for playback, comparison and stereo WAV export. Verify with an offline loop and check that capture remains bounded.
- [x] Verify that visiting instrument controls leaves the kit untouched, including fractional tuning and cymbal dimensions.
- [x] Compare pedal-only hi-hat closures and ride bell transients against the recorded examples. Check rebound, pressure and stick hits independently.
- [x] Add movable head dampers and compare decay and directional response at different strike and pad positions.
- [x] Show beater and wire motion, selectable hardware and slow playback for repeated hits. Verify the previous hit changes the next contact force.
- [x] Show estimated head and lug ranges and sensitivity to wire tension. Flag unusual dimensions and overhead clearance.
- [x] Project drum shells, pedals and microphone geometry into an angled kit view.
- [x] Add stereo channel and bus compression with gain reduction metering.
- [x] Compare measured stereo impulse responses to the adjustable room simulation.
- [x] Compare held-out cymbal articulations and independent kick, snare, tom, timpani, taiko and rototom sets. Record remaining differences in drum-calibration-dev.md.
- [x] Add brush strikes and continuous sweeps.
- [x] Add direct-microphone decay measurements with pinned strike comparisons.
- [x] Compare quiet ride and bell tails by frequency band, and retest the upper register of small splashes.
- [x] Compare snare tails with the wires engaged and released, including brush strokes and sympathetic rattle.
- [x] Compare a pressure stroke with recorded snare buzzes and inspect individual rebounds.
- [x] Compare paired top and bottom snare microphones.
- [x] Check hand chokes against cymbal recordings and verify MIDI pressure, release and device removal.
- [x] Measure callback timing and reduce unnecessary work while preserving sympathetic motion and microphone delays.
- [x] Compare high-frequency body resonance on the unwired snare, kick and toms.
- [x] Compare sustained wash and attack contrast on repeated crashes and rides.
- [x] Keep the strike position for each piece when moving around the kit.
- [x] Reduce playback gaps during direct playing. After skipping silent modes and adapting the queue to render times, the private PipeWire test ran 12 repeated snare hits and a separate seven-note MIDI sequence with no reported gaps. Previously both produced two gaps.
- [x] Route MIDI directly to the audio producer and preserve spacing within rolls. With a verified virtual ALSA controller and private PipeWire sink, the median delay across 18 snare hits fell from 110 to 92 ms and the maximum from 232 to 109 ms. These include the monitor buffer and exclude physical pad and speaker latency. Verified a held choke releases on unplug and Stop all disarms MIDI.
- [x] Use native PipeWire for drum playback when available. With a 128-frame graph and a dedicated monitor callback on the virtual sink, 18 isolated MIDI snare strikes measured a median 36 ms from injection to capture, versus 72 ms on the desktop fallback. The same 144 BPM groove and doubles also played through a 256-frame recorder with median follow-up hit latency dropping from 92 ms to 51 ms. These are end-to-end software timings and vary with system load.
- [ ] Improve worst-case latency when other work competes for CPU. A stress run during compilation reported two gaps. Keep checking close doubles, simultaneous hits, and the unarmed first strike.
- [x] Keep the Focus plots live during rapid pad changes. Verified the contact, waveform and spectrum in a 144 BPM groove with Follow pads enabled.
- [x] Compare a recorded drum hit with the current model directly in Focus. Checked a 15-channel DRSKit snare recording, switched from channel 13 to channel 2 and compared their spectra and decay at 1080p.
- [x] Compare strike dynamics on closed and open hats and on the snare wires.
- [x] Compare the two kick microphone paths with simultaneous inside and outside recordings.
- [x] Match the cross-stick body and rimshot attack against labeled snare sessions.
- [x] Compare hi-hat pedal closure and splash, including release after sustained pressure.

- [x] Separate hi-hat tip and shoulder contacts in Focus, slow replay and MIDI. Measure the delayed wash and check pedal damping during a ringing shoulder hit.
- [x] Check loud and soft kick decay for both rebound and buried beater techniques.
- [x] Couple plate attack to shaft flex, contact loss and transferred impulse. Verify the force, velocity, stick and plate motion during replay and compare audio with the cymbal references.
- [x] Check cold starts separately from continuous playing. A private PipeWire sink at 48 kHz reported gaps on 3 of 20 single starts and 2 of 20 pairs spaced about 320 ms apart. With a 768-frame initial render margin the same runs gave 0 and 0. Median key to monitor time for the second hit went from 76 to 83 ms. The margin does not raise the threshold to start playback and decays with the existing pressure estimate. MIDI arms with the original low latency target. These short tests include compositor, injection and capture jitter, and do not guarantee glitch-free performance.
- [x] Tune a head toward a recorded partial. At 1080p the mid tom landed at 111.4 Hz against an EXA target of 111.7 Hz. The DRSKit snare target of 172.6 Hz fell between dominant low modes in a head-only sweep. Allowing wire adjustment gave 172.3 Hz with the strainer at 0.40. Verified that Undo restored both original head values and 0.55 wire tension.
- [x] Compare intermediate hat openings with labeled tip strikes and check fast pedal closure.
- [x] Compare sympathetic snare response against paired wires-on and wires-off kick recordings. Check decay after five repeated kicks with microphone spill disabled.
- [x] Give kick pillows separate contact on each head. At 1080p with the held beater, the same strike dropped 20 dB in 190 ms with no contact and 110 ms touching both heads at 25%. Taking the pillow out restored the 190 ms decay.

## Render queue checks

- [x] Keep the pads playable during loops. The old loop queue added 3,072 frames unconditionally. The producer now measures render time and late wakes, keeps at least 384 extra frames during loops, and progressively releases extra protection after a gap. The simulation still runs at 48 kHz.
- [x] Check air-pressure history at the largest legal stage separation and through two full microphone buffer wraps. A fixed 20-second pattern took 38.4 billion retired instructions in the offline render harness, down from 40.3 billion before caching the projected mode gains and pressure.
- [x] Inject 12 snare notes at each stage of a quiet repeat loop in a private PipeWire session with a virtual 128-frame sink. Median input-to-monitor onsets before, during and after the loop were 41, 41 and 42 ms. The old loop median was 78 ms over ten detectable onsets. Both the loop and a separate 144 BPM groove with 64 doubles at 32 ms spacing finished without reported gaps in the final runs. Earlier, more aggressive settings dropped audio. These are desktop runs with software graphics and scheduling jitter. They exclude physical controller and interface latency.

## Concert percussion

- [x] Compare the relative level of timpani partials with reserved configurations, vary bowl depth and verify centre and off-centre strokes.
- [x] Test air loading and relative decay of the two lowest rototom modes at multiple diameters.
- [x] Compare nagado strikes at two pitches and check the hide selector at 1080p. At 166.9 Hz the 4 to 5 kg/m² batter change raised estimated tension from 17,436 to 21,795 N/m and moved the upper guide from 179 to 160 Hz. Undo restored both values. The resonant side stayed at 4 kg/m² throughout.

## Comparing a performance on two kits

- [x] Replay simultaneous strikes at their recorded sample offsets. On an unchanged kit the first 26,000 stereo frames of a 120 BPM backbeat matched exactly, including simultaneous kick and hat, then snare and hat.
- [x] Verify selected strike coordinates, pedal starting position, grip release, live tuning edits and takeover by a new strike. At 1080p, record three keyboard hits on A and play their timing on B in an isolated PipeWire session.

## Close microphone pairs

- [x] Reconstruct the direct signal of the kick, snare and ride from both capsules at matching gain and polarity, including a muted second mic. At 1080p flipping the snare changed reinforcement from +2.2 dB to −4.6 dB on the same 20 ms attack. The predicted and actual values swapped. Verify the 5 and 80 ms windows and a kick with the second mic off.

## Stereo microphone placement

- [x] Check direction, relative level, signed rear response, arrival differences and saved kit round trips for A/B, X/Y, ORTF, NOS and Blumlein. The 30 one-second shell comparison renders retained identical WAV bytes using the default pair.
- [x] At 1080p switch from A/B to ORTF, center on the snare, drag the bar, select Blumlein and play the floor tom through the image display. Centered ORTF gave 3.66 ms on both snare paths. Switching to Blumlein preserved coincident arrivals and gave the off-axis China a polarity warning.

## Critical listening

- [x] Switch the whole kit to raw sound while playing, retain ongoing mic and room histories, and keep the master mute, trim and selected output protection. Check the source label, strike analysis, pin and matched-peak replay in Focus.
- [x] Check stick contact on both wired and unwired snares, upper bass from the kick across a nodal circle and tip contact in open and closed hats. Compare against isolated recordings and the same performances at matched level.


## Physical geometry and editing

- [x] Compare the smooth cymbal solver with free-disc modes and an eight-inch measured profile. Rotate a cutout, alter residual stress and test both dense and asymmetric perforations. Check ringing through a bank change and through a rapid recall.
- [x] Check that a buried beater and another strike share the moving head. Replay simultaneous strikes and pedal changes in order. Exhaust the event budget and keep the stereo take with a visible warning.
- [x] Inspect instrument, microphone and rug placement at 1920 × 1080 and 3840 × 1200. Check the floor bounce, off-axis gain, pressure nodes, time of flight, decay, bus switching and the standing-wave crossover.
- [x] Compare incremental routing with a new engine after removal, replacement, retuning and rapid mic moves. Verify that a removed instrument cannot bring back an old tail. Check a cold start with a solved, vented hat and a pedal close as the first input.
- [x] Keep room and resonance plots through unrelated edits. Change a lug and switch to a drilled plate to force a real update. Omit absent comparison instruments. Reject stale tuning and ring results after changes to the measured sound.
- [x] Compare 23 recorded performances and recheck 120 reference renders after the editor changes. See [full performances](drum-calibration-dev.md#full-performances-with-the-room-enabled) and [full-engine measurements](drum-calibration-dev.md#full-engine-cost-with-physical-geometry) for the limits of those checks.
