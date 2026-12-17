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
- [x] Compare held-out cymbal articulations and independent kick, snare, tom, timpani, taiko and rototom sets. Record remaining differences in drum-calibration.md.
- [x] Add brush strikes and continuous sweeps.
- [x] Add direct-microphone decay measurements with pinned strike comparisons.
- [x] Compare quiet ride and bell tails by frequency band, and retest the upper register of small splashes.
- [x] Compare snare tails with the wires engaged and released, including brush strokes and sympathetic rattle.
- [x] Compare a pressure stroke with recorded snare buzzes and inspect individual rebounds.
- [x] Compare paired top and bottom snare microphones.
- [x] Check hand chokes against cymbal recordings and verify MIDI pressure, release and device removal.
- [ ] Measure callback timing and reduce unnecessary work while preserving sympathetic motion and microphone delays.
