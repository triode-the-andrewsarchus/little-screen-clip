# Drums

Open **Audio → Drums** or run `clip-workbench --tool drums` in its own window.

## Start with a sound

1. Pick a kit. Strike a head or cymbal anywhere on its surface. Move from the center toward the rim to hear the attack change. Right-click to damp it. Each piece remembers its own strike point for the session. Press its letter to play there again, or Space to repeat the selected stroke. **Percussion** switches to timpani, taiko and rototom.
2. Start **Repeat selected** on the kick or a tom. Nearby hits can vibrate the snare head and make its wires buzz. Turn **Sympathy** down to zero to hear the same hit without that coupling. **Mic bleed** controls how much the other close mics pick up. It leaves the drum vibrations alone.
3. Choose **Copy A → B**, switch to B and change one thing. Try releasing the kick beater, opening the port, taking the wires off a snare or drilling a cymbal. Switch between A and B without restarting the beat. The gold lines mark resonances of the other setup. The output plot shows stereo peaks over the last two seconds in dBFS.
4. Use **Save kit** to store a named setup in `drum-kits.json` next to the user configuration. Presets remain available. Select an existing custom name to update it. Each side keeps an independent history. To recover the setup overwritten by **Copy A → B**, switch to B and undo. A dot before the name marks unsaved edits. To delete a saved kit, load it, open **Save kit…** and confirm **Delete…** with the name unchanged. Both working copies stay open.

### Build a custom kit

Open **Kit pieces…** in the top row. Click a piece on the left to focus it, or use **−** to remove it. Leave at least one piece in the set. Pick a drum or cymbal in the middle or a percussion instrument on the right to add one. **Duplicate** copies the selected construction, including custom cymbal work, and gives it a new location, pad assignment and independent mixer strip. Select **Kit → Arrange** to move it.

A kit has 13 original positions and 16 flexible positions. Extended factory layouts use some of the flexible positions. The three original **Percussion** positions still hold timpani, taiko and rototom. Added percussion and copies appear on the main stage. Removing a piece leaves other shortcuts and mixer strips in place. The primary snare and hi-hat keep the special articulation buttons and the primary hi-hat owns CC4. Edit an additional hi-hat's opening in Build.

For two differently tuned snares, duplicate the first, then edit the copy in **Build**. For a pitched part, add a vibraphone, open **Focus** and click individual bars. The note buttons above the instrument also play the selected note. Strike again while it rings to hear overlapping notes. Right-click to damp the instrument. **Space** repeats the selected strike. On a handpan or tongue drum, choose a scale and play the center and eight surrounding fields.

**Friction gong** · In **Kit pieces… → Add percussion**, choose **Gong**. Click to strike or drag across the face in Kit or Focus to rub. Move in a slow arc, then try the same arc closer to the edge. **Velocity** controls pressure. In **Build → Response**, adjust **Ball diameter** and **Grip**. A larger ball usually favors a lower tone. Right-click to damp. Releasing the pointer lets the gong keep ringing. A recorded performance preserves the path, speed and pressure. See the [recording comparisons](drum-calibration.md#recording-comparisons) for the measured differences.

**Pad mapping** shows the starting MIDI note for each added piece. The two bongo heads, nine tuned fields or thirteen chromatic bars use consecutive incoming notes. Changing the pad number leaves the acoustic tuning alone. The workbench looks for a free range on addition. If the mapping overlaps, the original pads take priority, followed by the lowest numbered slot. Use **Find free range** or move an existing assignment to make space.

| Piece | Listen for |
| --- | --- |
| Gong | Try a soft center strike and a hard off-center strike. Change gauge, crown, boss, rim depth and Bloom to separate the low bend from the high wash. |
| Bongos and djembe | Compare the two skin tensions on bongos. On the djembe, change the bowl, throat and stem while leaving the skin alone to hear the low air resonance move. |
| Cabasa | Change bead size, row count and travel. A long gesture produces successive bead impacts on the ringing cylinder. |
| Cajón | Change the port and box volume, then move toward a corner and raise the snare response. Tapa thickness changes the panel modes. |
| Claves and wood block | Move the support away from a node or detune the second clave. On the block, try changing roof thickness at a fixed slit depth. |
| Cowbell | Change wall thickness and taper, then vary the mouth and flare to separate the two wall families. |
| Handpan, RAV-style steel tongues and wood tongues | Choose root and scale. Compare field overtones, body coupling and the cavity port. The three constructions use different partial ratios and decay times. |
| Xylophone and vibraphone | Compare bar undercut with resonator tube trim. Set the vibraphone motor to zero to hear the bare decay, then adjust speed and shutter depth. |

### Compare different layouts

| Kit | What to try |
| --- | --- |
| Small hours | One rack tom, one floor tom and an unported 18-inch kick with the beater released. Play Jazz swing and listen for the kick between ride notes. |
| Pocket trio | Kick, snare and hi-hat only. Use Ghost pocket to check how much the wires respond to the kick. |
| Roadhouse | One rack, two floors and two crashes. Compare both crashes in Cymbal tour. |
| Twin engine | Two 22-inch kicks. Start Double kick and change the beater or tuning on just the left drum. Switch to Studio maple to hear alternating strokes on one head. |
| Concert six | Four single-headed racks and two open floors. Start Tom run, then change shell depth while keeping the lug settings fixed. |

Use **A** for the main kick and **Z** for the left kick. MIDI notes 36 and 35 play those same drums. On a single-kick kit both notes drive one head. With two crashes, 49 and 57 play different cymbals. On Concert six the toms descend through notes 50, 48, 47, 45, 43 and 41. **Pad mapping** shows the assignments for the loaded kit. Replaying recorded strokes on a smaller layout skips missing instruments.

Use **Bypass all mics** beside **Mixer** to hear the simulated instruments directly. This sums their body and attack signals in mono before mic placement, spill, room effects and channel processing. Master level, mute and peak protection still apply. The kit keeps vibrating, including sympathetic response. Set **Sympathy** to zero to isolate a strike. The mic mix stays live in the background, so you can switch back during a hit. Choose any listening position in **Microphones** to return to the mic path.

New recordings capture what you hear. **Play take** plays the already recorded sound. Replay the hits to compare the other signal path. The mic pair display and individual channel meters still show microphone signals. Bypass is a listening choice shared by A and B and leaves saved kits unchanged.

Set the hi-hat opening, strike the hat and hold Shift to close it. Release quickly for a splash. For a partial close use the **Open** control or a MIDI pedal. Enable **MIDI** for all inputs. The kit accepts common GM drum notes, note velocity, polyphonic pressure to choke and CC4 for continuous hi-hat pressure. With CC4, the pedal sets the gap even when the pad sends a closed-hat note. Notes 65–67 are local extensions for the three percussion pieces. **Stop all** turns off the loop, MIDI and audio.

Arming MIDI starts the audio renderer before the first strike. Pads, pressure and pedal messages go directly to that renderer, even while you drag a mixer control. Switching MIDI off or unplugging a controller releases its pedal and grip. The MIDI number counts connected inputs.

For a cymbal choke, press **Grab** while the plate rings. The next strike releases the hand. On a pad, polyphonic pressure controls the strength of the grip, including during a new strike. Release with pressure zero. If you squeeze two zones, the strongest pressure wins until released. The **Grip** readout shows the active MIDI value.

On Linux the kit requests a stereo PipeWire stream at 48 kHz with a 128-frame period. Your session manager chooses the output and can grant a different period. If no working stream appears at startup, the kit uses the shared desktop player. **Stop all** closes the kit stream. Strike a piece to reconnect after changing devices.

If **Playback gaps** appears, the audio device ran out of queued drum sound. The counter resets when you stop playback with **Stop all**. Recording taps the renderer before the playback queue, so a playback gap does not cut a hole in the saved take.

## Compare recorded takes

Open **Takes** and press **Record**, or use **Rec** in the header before playing or starting a loop. Recording starts with the first strike or audible sample from the drum master, including any tails already ringing. **Finish A** or **Finish B** keeps up to 60 seconds on the side where you armed it. A take contains the actual stereo mix, including any changes you make during the performance. Playback stops the running loop. Changing the kit afterwards leaves recorded audio alone.

Drag across the waveform to select a shorter section for playback and export. Double-click it to restore the whole take. **Save WAV** writes 48 kHz stereo floating-point audio to a new file. Takes stay in memory only. **Retake** replaces that side's audio when sound is captured. Cancelling while waiting for a hit preserves the previous recording. If capture falls behind, the take ends at the last uninterrupted frame.

Use **Play take** to hear the original mix. For a controlled comparison, record a passage on A, switch to B and choose **Play A hits**. Change the tuning, mics or mix while it plays, or switch A and B during playback. Try the same comparison starting from B with **Play B hits**. A live strike or starting a loop takes over. Both stereo recordings stay intact. Closing the drawer lets replay finish. Use **Stop hits** in the header to end it early.

The new performance starts from rest. It uses only the strikes, pedal and grip movements in the waveform selection. Earlier ringing tails and changes to kit settings during recording stay in the original audio. If the event buffer fills, the stereo take remains available and the other side displays **Audio only**.

## Dial in a kick pedal

Select **Kick → Build**. Set the beater material, assembled weight and the diameter of the part of the beater that touches the batter head. A rounded face can touch a much smaller area than a flat one. **Rebound** lets the head ring freely. With **Bury beater**, raise **Foot pressure** to hold the head at the point of impact. Listen for a shorter ring and a rise in pitch as the beater supports the head. In Focus, the gold ellipse shows the nominal contact patch on the last strike. It fills while the impact is compressing the tip. Before you strike, the inspector estimates free ring with the pedal released. Afterward it shows the last hit’s measured −40 dB time.

To compare dynamics, choose **Soft to loud** and start the loop. The quiet free-ring estimate assumes a gentle hit and a released pedal. A stronger hit loses energy faster. Use **Focus → Decay** to compare actual simulated hits.

The range draws on [published beater weights](https://dynamicbeaters.com/pages/common-beater-weights) and [interchangeable beater faces](https://www.dwdrums.com/products/dwsm110-control-bass-drum-beater/). The simulator estimates the mass acting at the head as 72% of the assembly weight to allow for the pivoting shaft. Foot pressure controls a local resistance around the resting load. It is a relative setting. The latest 48 kHz close-mic comparisons gave 230 ms buried and 470 ms released to drop 20 dB. The corresponding DRSKit medians were 255 and 430 ms.

## Place a kick pillow

Under **Kick → Build → Response**, choose **Batter** to rest the filling against the playing head, **Front** for the resonant head or **Both**. Set the contact on each face independently. Start at 25% and compare the decay with **Out**. Try releasing the beater and listening to the outside mic to hear how the front head rings. The separate **Muffling** control sets overall damping regardless of the pillow.

The pillow represents stationary contact over a broad area. Pressure is relative. The model omits loose stuffing moving inside the shell and the change in air volume. Gel pads work differently because they add mass at a specific point on the head.

For a narrower contact, select a head under **Felt strip**. Drag the strip across the head diagram or adjust **From center**. Moving felt toward the rim usually leaves more of the bass note. A strip across the center can also suppress one direction of a vibration more than another. Width and offset apply to both faces when **Both** is selected.

## Damp a head

Select a drum, then use **Build → Response → + Gel 1**. Drag the numbered pad on the vibrating mesh. Move it near the rim to tame ringing, or toward the center to change the main pitch too. Add a second pad to reach modes that barely move under the first. Each mass can be adjusted from 0.5 to 10 g. **Remove** lifts that pad. The free ring estimate excludes the pads, which act on local motion during playback.

## Try a concert drum

In **Focus → Percussion**, choose the instrument, then use **Build** to compare its construction. Copy the starting point to B first to compare just one change.

- **Timpani** — Strike about a third of the way in from the rim to hear the selected pitch. Switch to the centre and vary depth to hear the mode that compresses the air in the bowl. The short central note can lie below the selected pitch.
- **Rototom** — Compare an open and a muted frame with the same two-ply head. Strike off centre and listen for the second mode outlasting the fundamental. The practice mute damps both.
- **Taiko** — Select the mass per square metre of hide separately for each side. Heavier hide needs more tension at the same pitch and changes how the bachi rebounds. The lug targets represent positions around the head, including for a tacked hide. The ranges are simulation guides, never structural ratings.

## Compare strokes

With a regular stick on the hi-hat, open the pedal about a quarter and alternate **Tip** and **Shoulder** at the edge. The shoulder rocks the plates together, so the sound swells after the initial tap. Keep that stroke selected and click across the plate to hear how it changes. Close with Shift during the wash. Then try a tip stroke with the pedal fully open. Listen for the upper plate ringing on its own as the rims separate. MIDI note 26 plays a shoulder stroke and follows the current CC4 position. Without pedal control it plays closed.

Press a bar beside **Velocity** to play the current articulation. Drag across the eight steps to hear how a light tap builds into an accent. Space repeats the chosen stroke, including side stick, rimshot or a pedal chick.

Use the loop menu for a hands-free comparison. **Soft to loud** climbs to the chosen velocity in eight hits. **Center to edge** uses surface hits at eight radii. **Double strokes** alternate pairs with a softer rebound. **Flams** let you set the delay from grace note to accent. **Crescendo roll** alternates 32 hits and leaves a beat to hear the tail. These are listening exercises informed by the [PAS rudiments](https://pas.org/wp-content/uploads/2024/04/pas-rudiments.pdf).

## Set up drum pads

In **Focus**, turn on **Follow pads** to switch the mesh and analysis to the last pad you played. This turns on MIDI input. Leave it off to study one piece as you play the rest of the kit. Kit, Mixer and Pad mapping keep your selection in place.

Open **Pad mapping**. Press **Learn** beside an articulation, then hit the matching pad. An existing assignment swaps places with the one you just changed. Use **Play** to hear a row without sending MIDI. The curve shows how stick velocity maps to the model. Lower the minimum velocity to keep ghost notes and raise it to suppress false triggers. A pedal that opens the hat when pressed needs **Reverse CC4 pedal**. **Save kit** stores the assignments and response controls. The [Addictive Drums MIDI mapping guide](https://support.xlnaudio.com/hc/en-us/articles/16593408783389-MIDI-Mapping-Window) informed this workflow.

For a snare rimshot, open **Build → Playing**. Try **Deep**, **Classic** and **Ping** to hear the bead move from near the center toward the hoop. **Rimshot tip** gives the radius as a percentage and the readout below shows how far the tip reaches inside the rim. Drag to fine-tune and release to audition. Save the kit to keep this placement. It applies to rimshots from the pads, MIDI and grooves too. The ordinary **Rim** position only strikes the head.

The default acoustic mapping uses 37 for side stick, 38 for an ordinary snare hit and 40 for a rimshot. In a rimshot the stick hits the head and excites the hoop. Side stick damps the head and excites the hoop directly. Note 44 plays a foot chick. Notes 42 and 46 select closed and open hi-hat sounds until the device sends continuous pedal data. The extended map uses 26 for the hi-hat edge.

## Inspect one strike

In **Focus**, the waveform, decay and spectrum follow the selected instrument. **Mics** measures its close microphones before bleed and EQ. **Raw** measures the instrument before any microphones. The source stays fixed for the whole trace even if you switch during a strike. Pin a hit, toggle **Bypass all mics** and strike again to compare.

Use **Hear hit** for the latest strike and **Hear pin** for the gold trace. Both buttons play the captured sound at a common peak level. They preserve differences in the attack and the ringing tail without playing the model again. Let a strike ring before replaying it. Capture ends at the next strike, a gap in the data or ten seconds. Starting another strike stops playback.

Strike the mesh and scrub the timeline. The vertical cursor connects surface motion with the simulated stick force and direct waveform. The first spectrum can appear after 21 ms. Longer windows resolve lower frequencies more precisely. **Pin hit** holds the displayed measurement in gold. Change one setting, then press Space for another hit at the same position and velocity. Compare the gold and teal traces at the same scale. Switch **Waveform** to **Decay** to compare sustain. Each line shows the level relative to that strike’s loudest 10 ms block. Dots mark the last block above −20 and −40 dB. Hover to see absolute and relative levels. A ≥ means the sound was still above that threshold at the end of the available measurement. The trace runs until the next strike, a selection change or the end of the sound, up to ten seconds. A pinned hit continues collecting its own tail. The last crossing can move later if the sound swells again.

In **Focus**, drag across **Contact** to inspect a fast impact. On cymbals the gold shaft shows exaggerated flex and lift during the first ten milliseconds. The direction and speed follow the modeled tip, including the shaft's bending motion. Peak force is the largest sample average. Impulse in mN·s measures total momentum transferred over the displayed contact history. A short, hard strike can peak much higher than a long, soft one with similar impulse. These are estimates from the model.

In mic mode the scope sums the top and under mics including their gains, delays and relative polarity. It excludes other mics, channel processing and solo controls. The spectrum uses a Hann window on the first 8,192 samples at 48 kHz, extended to 16,384 for buzz strokes. Hover for level and frequency. The strongest partial can differ from the perceived pitch. A faster retrigger uses the largest complete power-of-two window before the next stroke.

### Compare a recorded strike

Drop an isolated drum recording onto Drums or use **Focus → Open hit…**. The recording replaces the gold pin. Choose a microphone with **Ch** and use **Hear pin** to audition it. Playback targets a peak near −12 dBFS. **Match peaks** scales each waveform and each spectrum independently so a quiet recording stays visible. Turn it off to compare digital levels. Readouts always use the original gain. Matching dBFS across two different signal chains says little about actual sound pressure.

The analyzer reads the first ten seconds, up to 32 channels. It starts with the loudest peak and finds one common onset for all channels, preserving mic delays and polarity. Trim long lead-ins and other hits first. Short recordings are zero-padded for the attack spectrum. Only a simulated hit has a contact-force trace.

### Tune toward the recording

For a drum with a membrane, **Target partial** lists up to five low peaks from the gold trace in order of strength. Pick one by ear. The loudest component could be an overtone or the room. The gold marker shows your target. The readout compares it with a nearby body tone in your last complete strike, or with the nominal tuning if you changed the pitch or have no measurement yet.

Choose **Tune & strike** to try the match. The workbench tries up to five isolated surface strikes per strainer setting using the selected signal path and plays the result with the rest of your kit. It moves both heads together and keeps individual lug offsets. It skips settings that exceed the tuning controls or put a lug in the estimated extreme zone. Use **Undo** to restore the previous tuning.

On snare, turn on **Include wires** to try up to four nearby strainer settings in the responsive range. Changing wire tension can bring a peak within reach when head tuning alone makes the strongest low tone jump above or below your target. It also changes the buzz. Leave it off to keep the current wire tension.

The trials are estimates. They omit ringing from earlier hits and sympathetic vibration from other pieces. If no clear body peak appears near the expected pitch, the tuner uses the initial frequency ratio. Matching a single peak cannot match the whole timbre. Try changing heads, damping and mic placement while watching the decay and higher partials.

## Arrange the kit

On **Kit**, choose a camera or right-drag to orbit. Ctrl+right-drag pans and the wheel zooms. **Reset view** returns to the drummer’s position. Shift operates the hi-hat pedal.

Choose **Arrange** to move pieces. Click to audition, drag into open space to reposition, or drop onto another piece to swap positions. Ctrl+drag changes height. **Mirror** switches handedness for the current kit or percussion group. The grid marks 25 cm.

Turn on **Mics** to drag close and overhead microphones. Ctrl+drag changes close-mic distance or overhead height. Drag along a linked overhead bar to set its spacing. In **Room**, Ctrl+drag changes height in the 3D and top views.

To check bleed, choose a source in **Room** and a close mic on another drum. Enable **Solo mic** and strike the source. Solo follows the receiver as you change mics, including the individual left and right overhead and room channels. Turn it off to return to your mixer solos.

The two lines show the paths to the overhead pair. Dragging previews the arrival times. Releasing moves the piece and both close mics together. Listen to the changes in stereo timing, spill and sympathetic vibration with the same repeating groove. The modeled room also follows the positions. Recorded ambience uses one fixed stereo response.

Close-mic pan follows a move unless you've set a different pan on the mixer. **Pan to kit** sets all close strips in the group to follow their positions. **Reset positions** leaves the instruments and tuning intact. Positions travel with saved kits and A/B comparisons.

## Place the microphones

For kick, choose **Microphones → Inside** and **Add outside mic**. Listen to each mic separately, then return to **Mix** and blend the outside level. Move the inside capsule toward the beater for a shorter direct path. The signed time estimates when the outside mic receives the hit relative to the first mic. The capsule follows the drum depth when resizing. Switching back to **Beater side** restores the external distance. Moving across the batter head flips the relative polarity switch to keep the pair reinforcing or cancelling as before. You can still reverse the outside channel independently.

In **Snare → Build → Response**, set **Center gap** to zero for a continuous bed. For a split bed, try 16 strands and a 17 mm gap. Open **Focus** to see the two groups. Compare a direct stroke and a nearby tom with **Sympathy** on. Opening the gap moves the contact points. It may change the buzz only slightly.

For a clearer wire sound, solo the snare's **Under** mic and move it near the strand bed. The wires run along the 90° diameter. Set a short distance and vary **Azimuth** at a fixed radius to hear the difference between the bed and open film. Listen to both mics together and compare **Reverse polarity** for low-end cancellation.

Choose the snare, open **Microphones** and select **Hi-hat** under **Spill from**. Compare cardioid and supercardioid. **Reduce spill** tries positions around the rim and tilts the capsule. It keeps the drum center within 3 dB of the front response and leaves the mic distance and radius alone. The number beside the button describes angular rejection of the selected source. Distance loss, source loudness and the receiving fader also affect what you hear. This follows the snare placement exercise in [Shure’s microphone guide](https://content-files.shure.com/Pubs/microphone-techniques-for-drums/microphone_techniques_for_drums_english.pdf#page=6).

The polar diagram points right. Figure 8, hypercardioid and supercardioid have a rear lobe with reversed polarity. Each mic captures bleed independently. The underside receives an inverted direct head signal before the polarity switch, while its spill follows the direction of each source. The **Proximity** switch adds an estimated bass rise to close direct sound. The amount depends on pattern, angle, distance and head size. Omni has no proximity boost. See [DPA’s explanation](https://www.dpamicrophones.com/mic-university/background-knowledge/proximity-effect-in-microphones-explained/). These are ideal first-order patterns and a low shelf, without measured capsule response curves or shell diffraction.

## Mix a kit

Open **Mixer** and play a loop. Each strip listens to one microphone pair or stereo bus. Use **Edit mic** to set the top and underside balance or **Place microphones** to move them. **M** mutes the channel, **S** solos it and **Ø** reverses its polarity. Solo several channels to hear them together. Check **Mono** while changing the under-mic polarity or aligning the overheads to hear cancellations.

**Protect output** is on by default. It softens sample peaks above −1.4 dBFS. The master meter follows the signal you hear. The **Pre** warning shows the highest overload before protection in the last two seconds. Turn protection off for a linear floating-point output, and allow headroom when listening through a device that clips above 0 dBFS. The master level, mute and protection still apply with **Bypass all mics** enabled.

Use **Strike** under a strip to bring up its two direct microphone waveforms beside Output. Try **5 ms** for arrival time, **20 ms** for the attack and **80 ms** for the body. Both traces share a scale. Adjust either mic level after the strike to hear the difference on the next hit and see the balance update immediately. After moving a mic, strike again to capture its new position.

**Sum** shows how much the mic signals reinforce or cancel each other in the displayed interval, compared with the power of two uncorrelated signals at those levels. **Flip** previews the other value and reverses the second mic when clicked. Both values exclude bleed, EQ and compression. Check longer and shorter windows before choosing a polarity. A louder initial tap can come with a thinner body.

Factory kits start with the kick pulled back, the snare lifted and low cuts on the kit and stereo pairs to keep bass spill under control. In **Mixer → Balance**, choose **0 dB · No low cuts** to hear those channels without that shaping. **Studio balance** restores the starting faders and cuts. Both leave pan, mutes, compressors, tone shelves, the three percussion strips and the master alone. **Reset all faders to 0 dB** also resets the master and percussion faders and leaves the filters as set.

To hear the kick through the snare mic, solo the snare strip, then strike the kick. Adjust **Kick** under **Bleed into this mic**. The **Kit bleed** control sets the strength of other instruments. At zero, an external mic still picks up its own drum’s room reflections and tail. Existing tails decay after a send closes. Use **Direct** quality to remove modeled room returns. The overhead and room sends work independently of close-mic mutes. Each channel has a low cut and two broad shelves. Channel settings follow the saved kit, while solos are temporary.

### Insert effects and gated room sound

Select a mic, overheads, room or master strip in **Mixer**. Under **Insert FX**, add up to four stereo processors. Signal flows from tone and compressor through the numbered order to the fader. Use the arrows to change order, the checkbox to bypass one processor, and **Bypass FX** to compare the whole chain. Select the processor name to edit it. Mix blends each step with its own input. Changes are part of kit saves and A/B snapshots.

For an 80s tom fill, start with **Concert six**, then choose **Mix presets → Gated room · 80s**. Solo **Room** to set the cutoff, then bring the dry kit back in. The return runs through fast compression and plate ambience. The final attack gate detects new strokes in the incoming room signal, before compression and reverb. Raise Hold for a longer burst or shorten Release for a sharper cutoff. The ordinary noise gate instead stays open while the input exceeds the threshold. **Chains → Gated room** applies those inserts to one strip without recalling the mix.

The processor families draw on [Superior Drummer 3’s mixer](https://www.toontrack.com/product/superior-drummer-3/). They are original DSP implementations. The preset draws on [Hugh Padgham’s description of the compressed listen mic](https://musictech.com/features/interviews/hugh-padgham-on-gated-reverb-effect-and-evolving-technology/) and the [ArtOfDrumming demonstration](https://www.youtube.com/watch?v=hf7Na9fpdI8&t=208s). In five processed hits around 208.6–213.1 seconds, stereo difference energy began dropping sharply around 250–350 ms. The simulated Concert six mid-tom room return falls about 14 dB below its initial level at 300–350 ms and 39 dB at 400–450 ms in 50 ms windows. This checks the envelope shape. The recording’s stereo difference also contains other microphones, so it cannot establish an exact isolated-return match.

### Set up stereo overheads

In **Mixer**, choose **Edit bus** on **Overheads**. Try a snare and a cymbal on opposite sides of the kit. The **Overhead image** rows let you strike each piece and compare which capsule receives it first and which picks up the stronger direct signal. The marks use the source position, capsule distance and pickup pattern. Ø means the capsules hear opposite polarities. The timing scale follows microphone spacing. The level scale covers ±18 dB and larger differences still appear numerically.

Solo **Overheads** and move **Reflections** down to zero for the direct pair. Bring it up to hear the scattering around the kit. Raising the bar increases the reflected share. Moving the capsules apart widens the reflections. The modeled decay and damping shape this sound even with the room strip muted. Saved setups from before this control was added start at zero.

Choose a starting geometry, or set the pattern, spacing and angle yourself. The pair looks down at the kit. The angle is the full angle between its two axes. Directional patterns can favor one side even when both mics receive sound at the same time.

| Setup | Capsules | Spacing | Angle |
|---|---|---:|---:|
| A/B | Omni | 90 cm | Parallel |
| X/Y | Cardioid | 0 cm | 90° |
| ORTF | Cardioid | 17 cm | 110° |
| NOS | Cardioid | 30 cm | 90° |
| Blumlein | Figure 8 | 0 cm | 90° |

Drag the front view to move both mics together. **Center on** shifts the pair sideways, keeping height and spacing. Try matching the paths from the snare, then checking the kick. The small diagram shows arrival before alignment and gain due to angle alone. The mixer includes distance loss in its level comparison. These are geometric estimates, so resonances, reflections, bleed and bus processing can all change the sound you hear. **Align first arrival** moves both overheads in time together for each source, preserving their difference.

The A/B spacing is a starting choice. For the directional setups see [DPA's stereo microphone guide](https://www.dpamicrophones.com/mic-university/audio-production/stereo-recording-techniques-and-setups/) and [Shure's drum recording examples](https://www.shure.com/en-US/insights/five-techniques-for-stereo-miking-drums).

### Place the room pair

Open **Room** and select a room microphone. If a fixed recording is active, the display previews the virtual pair. Click **Use modeled pair** to hear it. Start with a room preset, solo the Room strip in **Mixer** and play a loop. Use **Top** for horizontal moves and **Front** or **Side** to adjust height. Check the result in **3D**. **Fit kit** brings the instruments back into view.

In **Placement**, choose **Mic**, **Source**, **Kit** or **Rug**. **Stereo bar** keeps the pair together when the kit moves. **Independent** lets you move one stand at a time and aim each microphone at a chosen instrument. The rug and independent stands stay where you put them when the kit moves. Check **Paths** and **Arrivals** to see which reflections reach the selected capsule. Try sliding the rug over a floor bounce while keeping the drum and capsule still.

The **Studio** room uses a drywall front wall to control bass sustain. Try **Brick studio** for the original longer decay. Saved rooms keep their wall materials.

**Unit pressure** shows the transfer before mixer sends, effects and faders. It includes the overhead alignment setting. Choose a different drum’s close mic to inspect spill. Only the direct path and a possible floor bounce are active on that route, even at Detailed quality. An internal kick capsule has no wall reflections. On an instrument’s own close mic, the direct signal comes from the capsule’s face. The source selector changes the reflected component.

### Find a kick resonance

1. Select the kick and a room microphone. Start with **Studio** quality, turn on **Standing waves** and open **Modes**.
2. Choose **Nearest mode** to find the room resonance closest to the estimated drum pitch. This selects a pressure pattern and leaves your tuning alone.
3. Play equal strokes and move the mic from a high-pressure region towards a node. Listen for a change in the sustained bass. Move the kick and repeat. A mode needs both a source that excites it and a receiver that can hear it.
4. Change one room dimension or the kick tuning. Check the new pitch difference, then disable **Standing waves** to compare. **Direct** switches off all modeled returns, including the late field.

**From surfaces** estimates decay from the room and its treatments. **Manual** sets the decay target directly. **Reflections excite other drums** lets a reflected pressure wave set another drum ringing even with the microphone faders down. Use **Ring check** to isolate the effect.

The model uses a rectangular room. [Image sources](https://www.umiacs.umd.edu/~ramani/cmsc828d_audio/AllenBerkley79.pdf) describe early reflections and a [feedback delay network](https://acris.aalto.fi/ws/portalfiles/portal/44331990/ScatteringFDN.pdf) approximates the diffuse tail above the low-frequency modes. **Live**, **Studio** and **Detailed** increase the number of paths available to close, overhead and room microphones. The display predicts the response of the modeled room. Furniture, obstructions and the measured acoustics of your actual space are outside the model.

## Compare cymbals

Pick a piece, then choose a design in **Build → Cymbal**. This replaces plate construction and mounting. It leaves your mics, pedal position, stick and damping alone. Try the same Bell, Bow and Edge strikes with Copy A → B. A zero-diameter bell makes a flat ride. The turned lip is a fraction of the radius, taper is the reduction in gauge at the edge, and Bottom / top changes the relative thickness of the lower hat.

Drag the handle at the base of the bell sideways to set its diameter. Drag the left handle vertically to reshape the bow or the right handle to raise the lip. The cross section exaggerates height and gauge. Click the curved plate in Focus to strike it.

Open **Cymbals** for detailed construction. **Calibrated** recalls the fitted sound while keeping your drawing. **Simulated** uses the modes of the designed surface. Editing the shape selects the simulation automatically. Give the solver a moment to finish after you release a control.

- Under **Cutouts**, start with a pattern or use **Punch** to add a single opening. **Move** selects and drags one cut independently. **Erase** removes individual cuts or painted impressions.
- Under **Finish**, use **Hammer** for one impression or drag to paint a group. On hi-hats, turn off **Match top surface** to give the bottom its own treatment.
- Open **Modes** and compare two positions with **Strike**. Try opposing points at the same radius on an asymmetric plate. Right-click to choke. Save a copy in B before changing construction to compare the same passage with both designs.

On a solid crash, play a strong edge hit, then tap halfway between the bell and edge while it rings. MIDI note 49 plays the edge and 57 plays the bow.

Try the same pattern on a solid China or splash. Tap just past halfway out, then strike the outer lip. MIDI notes 52 and 55 play near the edge. Use the kit or Focus view to explore the bow.

Select a crash and change **Holes**. Strike a cutout in the kit or the close-up to hear the nearest edge. The same geometry guides pad and pattern strikes. The holes move with the plate during slow replay. **Perforated · quiet** reduces sound pressure while the plate still moves and the stick rebounds. The drawing uses fewer, larger openings to keep the practice pattern readable. The model estimates the response of the pattern as a whole. It does not calculate stresses around individual edges.

Choose **Hi-hat → Build → Pedal & bottom cymbal**. Start with a plain edge. In Focus, press **Foot chick** and drag the rim motion plot back to the first few milliseconds. The curves follow one point on each rim. Gold dots on the mesh mark the 16 sections as they meet. Increase **Seat tilt** to hear a more gradual closure. **Air release** lets you compare a plain bottom, [four vent holes](https://zildjian.com/products/a-zildjian-quick-beat-hihats) and a [rippled edge](https://meinlcymbals.com/en/products/pa15swh-m169107.html). These change the air pulse and contact sound separately from plate cutouts. The model approximates air escape and rocking of the stand. It does not solve airflow or predict the exact response of a particular product.

On a hi-hat, teal shows the top plate and blue shows the lower plate. The gap follows the live pedal, with extra separation for visibility. The moving grid replays recorded vibration. **Foot chick** presses the pedal and **Release pedal** returns it to the saved opening. Hold Shift to close temporarily. Neither MIDI performance nor these controls change the stored kit. Change **Open** in the pedal settings to set its resting position.

The plate model approximates bending modes with a fixed hub and free edge. It redistributes energy between modes more strongly at larger displacements. Top and bottom hats exchange momentum at contact. The presence of stochastic high-frequency wash means a spectrum also includes sound beyond the wireframe modes. Profiles are listening experiments, not reproductions of specific castings. See the studies on [tapered cymbals](https://perso.ensta.fr/~touze/PDF/2019_BaoCT_TaperedCymbals_JASA.pdf), [bell size and radiation](https://www.jstage.jst.go.jp/article/transjsme/86/881/86_19-00237/_article/-char/en) and [hi-hat contact](https://www.jstage.jst.go.jp/article/ast/44/5/44_E2293/_article).

The moving plate feeds its velocity back into stick compression. Compare a wood tip and a felt mallet in **Focus**. Contact time counts the samples under compression. A snare side stick or pedal chick has no stick-tip force. The display shows estimated forces, with no absolute force calibration. Fast rolls use a shorter complete FFT window before the next hit. The duration beside the level shows how much of the hit was analyzed.

The mallet law uses the nonlinear exponent and stiffness from [Samejima, table 1](https://www.jstage.jst.go.jp/article/ast/42/6/42_E2087/_article). For wood we checked the time scale against [motion-driven splash simulations](https://www.mdpi.com/2624-599X/5/1/10). These estimate 0.35 ms for a soft stroke and 0.25 ms for a hard stroke. Our default splash at 78% radius and velocities 0.18 and 0.95 produced 16 and 11 samples of contact at 48 kHz (0.33 and 0.23 ms). This compares the behavior of two models with different plates and stroke speeds.

## Match your kit

Set dimensions and construction first. Changing diameter rescales pitch at constant ideal tension. When changing the head material at a fixed lug target, the estimated tension changes instead. **Tune** shifts the target by semitones while preserving the relative tuning of the two heads within the available range. In the tom view, choose an interval to tune the two higher toms from the floor tom. Click the pitch readouts to audition the run.

To hear an uneven head, select **Batter** or **Resonant** and raise two opposite lugs by 60 cents. Use **Hear tap** beside each lug, then strike at right angles to the pair. Compare the beating in **Focus** with **Even head**. “Split” estimates the separation of the head's first two dipole resonances in isolation. The audition always plays the assembled instrument from the playing side. Lug offsets are stored with each kit, in cents relative to its head targets. Changing lug count clears the pattern.

The model follows the symmetry principle described in [Worland's work on nonuniform tension](https://doi.org/10.1121/1.4783456). It estimates mean tension from squared tap frequencies, interpolates between lugs and projects the variation onto each angular pair of waves. A rotated pattern rotates the axes that ring at different pitches. The calculation approximates the transmission from the lower head and omits coupling between different angular orders. A tap measurement is a tuning proxy, not a direct measurement of stress at a bolt.

For a real drum, pause playback. In **Tune → Lug Balance & Live Mic**, choose a PipeWire input and select a head. Collapsing this section stops capture. Mute the opposite head, click a lug and press **Listen once** or **Keep listening**. Wait a moment for the noise reading, then tap near that lug. The tuner looks for a sustained peak near the target and shows the difference in Hz. **Match this lug** copies a reading within ±300 cents into the model. **Next opposite** walks the drum in opposing pairs.

For a hands-free pass, turn on **Advance on target** and choose **Keep listening**. Leave about a second between taps. The highlighted lug changes when the measured pitch is within 2 Hz of the target. If the pitch is off, the mic clips or the note is unclear, adjust and try that lug again. The mic stops after one pass. Recheck the first pair since adjusting other lugs can move them. For **Whole drum**, let the instrument ring freely. Give double-headed toms at least a second between strikes so the tuner can hear the note settle. A detected peak can be an overtone, particularly on timpani. Treat corrections as guidance. [Drumtune PRO](https://www.drumtunepro.com/) and [Tune-Bot Studio](https://tune-bot.com/instructions-tune-bot-studio/) informed the lug display and target comparison.

The wireframe replays the first 64 ms of the selected strike, extending to 341 ms for a press stroke. Drag the timeline to freeze it, change the replay speed or exaggerate the motion. **Focus** gives that instrument the whole stage. The mesh shows relative displacement, with an exaggerated vertical scale. The force readout is a model estimate.

In **Microphones**, drag the capsule on the kit to move around the head. In the side view drag the capsule up or down to set the distance and the handle to change the angle. Raise the under-mic level to see both. Drag the overhead pair horizontally to change spacing. Check mono while changing polarity and moving overheads. Alignment advances each instrument's overhead pair to its first close arrival, preserving the stereo delay between capsules. The under mic uses a depth delay and different balance of attack and body. These are virtual listening positions, with no stored microphone impulse responses or room survey.

## Design and model

The playable overhead view draws on the supplied video. [Tune-Bot](https://tune-bot.com/tuning-guide/) informed the separation of lug pitch and overall pitch. [MODO DRUM](https://www.ikmultimedia.com/products/mododrum/) and [Superior Drummer](https://www.toontrack.com/blog/how-to-achieve-a-realistic-programmed-drum-sound-with-bleed-in-superior-drummer-3/) informed the construction and bleed controls. [Shure's microphone guide](https://www.shure.com/en-US/docs/education/Microphone-Techniques-for-Recording) provides practical placement context.

The renderer uses a spectral approximation to the wave equation. Ordinary heads have 32 circular Bessel mode families with a fixed rim. Each non-axisymmetric family has independent sine and cosine states so a second strike can arrive from another direction while the first is still ringing. A Hertz contact spring exchanges momentum with the stick at 48 kHz. The estimated extra tension follows the energy in the membrane. Holding the kick beater adds loss at the contact patch. The wireframe reconstructs the displacement from captured oscillator states. The close mic uses a spatially averaged projection of these same modes. The lowest coupled pair contributes to the under mic with different signs. The inferred positions and directivity are approximations.

[Timber](https://github.com/mikeday/timber) is a useful Rust comparison with a finite-difference disc. [Avanzini and Marogna](https://avanzini.di.unimi.it/downloads/publications/avanzini_taslp10.pdf) describe tension modulation in a modal model. The reduced model combines circular membrane mode ratios, empirical assembled pitch, an air spring between heads, a vent resonance, shell modes, a short pitch glide, stochastic stick noise and wire excitation. Crashes and splashes use [free-edge plate modes](drum-calibration.md#free-edge-plate-study) for both the sound and moving surface. The ride, China and hi-hats retain fitted modes. All use material, profile and cutout adjustments plus a diffuse wash. Pedal movement changes damping and mode spacing. Contact and residual motion contribute to the sound on release. The pressure proxy from each radiating body excites its neighbors before microphone mixing. The kit and the three auxiliary instruments occupy separate groups.

Pressure travels between instrument centers at 343 m/s, using the kit plan's 1.8 m scale and the cymbal height offset. Each source uses the same pre-microphone history for flight time and bleed. Adjusting gain or moving a mic cannot excite a drum.

To hear a single press stroke, strike the snare where you want the tip to land, then choose **Buzz** → **Short**, **Medium** or **Long**. Space repeats the stroke. Use **Repeat selected** for a steady pulse. In **Focus**, pin one press, try a second length, then drag across **Contact** or **Waveform** to inspect the current stroke on the mesh. The gold shaft lifts with the simulated tip. The gap is exaggerated. Brushes have their own sweep and tap controls.

Use **Snare wires** beside **Side stick** to flip the throw-off during playback. Re-engaging restores your strand count, wire material and tension. Selecting a new strand count also engages the wires.

The snare uses four representative lines of fixed-ended string cells across the resonant head. Each can separate, collide and push back on the head through a projection onto the coupled low modes. Tension, strand count and wire material change wave speed, inertia, damping and the unresolved high-frequency texture. The reduced model draws on [Bilbao’s snare drum study](https://www.pure.ed.ac.uk/ws/portalfiles/portal/11222120/1.3651240.pdf). It approximates the cavity with modes and the fine helical resonances with filtered noise driven by contact impulses.

Relevant acoustics include [coupled drumheads](https://huskiecommons.lib.niu.edu/allgraduate-thesesdissertations/974/), [strike intensity](https://pubs.aip.org/asa/jasa/article/150/1/202/606515/The-evolution-of-drum-modes-with-strike-intensity), [hi-hat contact](https://www.jstage.jst.go.jp/article/ast/44/5/44_E2293/_article) and [preferred timpani modes](https://wtt.pauken.org/chapter-3/preferred-modes). The model simplifies contact, radiation and losses. Material names, shell dimensions, hole patterns and wire varieties give comparative estimates. Predicting an exact instrument would require its measured geometry, individual head and wire properties, tension field and acoustic environment.

## Comparing against recordings

See the [expanded calibration and reserved comparisons](drum-calibration.md) for the latest results. These reference recordings stay outside the project. The app synthesizes every hit locally.

* [TU Berlin anechoic array database](https://depositonce.tu-berlin.de/items/b194da8b-e98c-4761-9100-2b0bb6ba93e8), [technical documentation](https://api-depositonce.tu-berlin.de/server/api/core/bitstreams/8d25bc14-a882-4f45-be0d-7e0c0035221c/content) and [instrument notes](https://api-depositonce.tu-berlin.de/server/api/core/bitstreams/d774aa3c-50f6-4170-bc14-67d7ab1b44be/content). The 19 hand-crank and 18 pedal timpani recordings have 32 calibrated, frequency-compensated microphone channels. Compare capsules 13, 1, 29 and 19 at different elevations. Capsule 13 faces the head at 2.06 m. The SOFA metadata says D2 with A at 430 Hz. The dominant measured partial directly above the head is near 142 Hz. The comparison render targets that observed peak, without equating it with the score pitch. Mallet and strike location affect the overtone balance. A single close-mic model only approximates the directional differences.
* [M. Cheshire, Kick Drum Microphone Taxonomy, AES 159th Convention](https://github.com/Matthew-Cheshire/kick-taxonomy-aes-159th). Four strikes for each of 46 configurations using 32 microphones, with the kick-out position centered on the port. The same drum and tuning help isolate microphone variation. The supplied files are loudness-normalized.
* [DrumGizmo DRSKit 2.1](https://www.drumgizmo.org/wiki/doku.php?id=kits:drskit), recorded in 13 channels. For the snare and toms use the Shure SM57, for kick the audience-side AKG D112, for hi-hat and ride the Beyerdynamic MCE 86 II and for left crash the left Røde NT5 overhead. The WAV channel index comes from each instrument's XML. The mixer lists the channels in a different order. The recorded kit includes two floor toms and uses a thin crash as its ride, so pitches and tails can differ substantially.

For each hit find the first sample exceeding 5.5% of peak amplitude. Compute Hann-windowed spectral peak, power centroid and fraction of power above 1.5 kHz in dB for 0–30 ms and 30–220 ms. Report the start of the last 10 ms block above −20 and −40 dB relative to the loudest block. These durations depend on room noise and recording length. They are not reverberation times. Compare medians across takes. The figures describe timbre and decay, without measuring absolute SPL or perceptual realism.

### What changed after measurement

The first render put too much energy into broadband cymbal noise. The engine now rolls off the higher plate modes, colors the stick and wire noise separately, and uses a different transient and sustain envelope for each cymbal family. The initial toms lost energy too quickly. Their losses now account for head type, detuning, depth and damping. Comparing held and rebounding kick strokes prompted a separate beater-contact control. Timpani have a fast initial decay and a quieter pitched tail, with additional upper modes excited by hard mallets.

The following historical comparison predates the spatial solver. The table compares the original synthesized sound, the revised sound and the full reference groups. Frequencies are power centroids in the 30–220 ms window. Times are the last block above −20 dB. The original kick had a single articulation. The released-beater comparison uses the new control.

| Piece | Recorded hits | Initial Hz | Revised Hz | Recorded Hz | Initial ms | Revised ms | Recorded ms |
|---|---:|---:|---:|---:|---:|---:|---:|
| Closed hat | 24 | 12,701 | 8,647 | 8,330 | 20 | 120 | 110 |
| Half-open hat | 18 | 13,831 | 6,402 | 6,536 | 130 | 720 | 595 |
| Open hat | 18 | 13,351 | 5,005 | 5,072 | 280 | 1,700 | 1,765 |
| Ride tip | 15 | 11,457 | 2,114 | 2,045 | 430 | 1,720 | 1,790 |
| Crash | 11 | 11,942 | 2,988 | 3,160 | 350 | 1,480 | 1,240 |
| Kick, beater held | 28 | 56 | 57 | 82 | 150 | 230 | 255 |
| Kick, released | 29 | — | 58 | 61 | — | 420 | 430 |
| Snare | 29 | 5,623 | 840 | 870 | 130 | 140 | 50 |
| High tom | 27 | 136 | 148 | 132 | 160 | 550 | 460 |
| Mid tom | 30 | 102 | 111 | 93 | 160 | 560 | 1,280 |
| Floor tom | 30 | 76 | 86 | 101 | 200 | 750 | 650 |

With the spatial solver and wire contact enabled, the three simulated snare velocities give a median 195 Hz body peak, 890 Hz centroid, 50 ms to −20 dB and 130 ms to −40 dB. The 29 reference hits give 193 Hz, 870 Hz, 50 ms and 230 ms. The quieter part still ends sooner. Soft and hard felt on the 142 Hz timpani give a 142 Hz peak with 330 and 450 ms to −20 dB. The soft-felt result remains darker than the pedal timpani recording above the head.

### Plate and pedal comparison

The additional [CrocellKit 1.1](https://www.drumgizmo.org/wiki/doku.php?id=kits:crocellkit) comparison used 113 strikes across ten articulations. Each instrument contributed up to twelve files spaced across the archive order. Use the center overhead for both Chinas, both splashes and left crash, and the corresponding close channel for ride, bell, pedal, snare rim and rimshot.

| Sound | Simulated body centroid | Recorded body centroid | Simulated time to −20 dB | Recorded time to −20 dB |
|---|---:|---:|---:|---:|
| China | 1,942 Hz | 2,909 / 1,990 Hz | 1,230 ms | 1,145 / 1,830 ms |
| Splash | 5,018 Hz | 5,296 / 5,989 Hz | 630 ms | 830 / 610 ms |
| Ride bell | 3,347 Hz | 3,342 Hz | 560 ms | 460 ms |
| Pedal | 5,571 Hz | 3,847 Hz | 70 ms | 70 ms |

Thin and folded cymbals now develop a band of unresolved partials as energy transfers away from the initial strike. The loudest 10 ms windows for China and splash start at 130 ms and 20 ms. Recorded medians are 70 / 120 ms and 0 / 80 ms. The pedal has an initial stand and air pulse near closure. Its strongest attack peak is 197 Hz against 234 Hz in DRSKit and 56 Hz in CrocellKit. The pedal body centroid lies between CrocellKit and the 6,240 Hz DRSKit result. The bell still takes longer to fall 20 dB, then falls to −40 dB sooner than the recordings. A similar centroid can also conceal very different individual peaks. The comparison uses the same recordings used in development and does not establish an exact acoustic match. The later [percussion study](drum-calibration.md) includes taiko and rototom recordings.

### Reproduce locally

The optional script uses Python with NumPy and SciPy. Reading the TU Berlin ZIP files also requires h5py. Run from the repository root. The ignored Rust test creates a new directory for its output and refuses to reuse an existing one. It renders four seconds at 48 kHz at three velocities, with sympathetic excitation and bleed off. It uses the close mic except for crash, China and splash, which use overheads.

```bash
export DRUM_RENDER_DIR="$(mktemp -d)/drum-renders"
cargo test --release --locked -p clip-workbench render_drum_comparisons -- --ignored
python3 scripts/compare_drums.py sim "$DRUM_RENDER_DIR"
# Provide a flat directory of CrocellKit WAVs with their original filenames.
python3 scripts/compare_drums.py crocell /path/to/crocell-hits
python3 scripts/compare_drums.py kick /path/to/kick-taxonomy-aes-159th
python3 scripts/compare_drums.py timpani /path/to/2_Timpani_recordings.zip
python3 scripts/compare_drums.py timpani /path/to/2_Pedal_timpani_recordings.zip
```

For DRSKit, unpack version 2.1 into a separate directory and set `DRS` to the directory containing `DRSKit_full.xml`. The following Bash commands collect links to the 293 comparison strikes without copying the audio.

```bash
hits="$(mktemp -d)"
for name in Snare Snare_rim Kdrum_with_contact Kdrum_without_contact Tom1 Tom2 Tom3 \
            Hihat_closed Hihat_open Hihat_semi_open Hihat_foot Ride_tip Ride_tip_bell Crash_left_shank
do
    ln -s "$(realpath "$DRS")/$name/samples/"*.wav "$hits/"
done
python3 scripts/compare_drums.py drs "$hits"
```

## Reading the physical controls

Green marks a typical working range. Amber marks unusual settings. Red flags an extreme estimate or a physical conflict such as an overhead above the ceiling. All three regions remain playable. Range estimates cannot certify a real head, hoop or shell. Check the manufacturer's load limits before adjusting a real instrument. Mix, position and performance controls without an inferred limit retain ordinary sliders.

The [tune-bot guide](https://tune-bot.com/tuning-guide/) provides reference tunings. The guide scales tap frequencies inversely with diameter and estimates relative hoop load from film mass, lug count and diameter. The model assumes a modest 15% load allowance for metal shells. Actual reinforcement, thickness and bearing edges matter, as [Remo explains](https://remo.com/support/faq/marching-kevlar-heads-for-drumset-use). A thin snare-side head enters red above 400 Hz or sooner for large diameters. Offsets change the indicated range according to the tightest lug. The number in N/m is ideal membrane tension.

Wire tension is relative to the strainer. A very tight set of wires reduces wire response and drum sustain. The onset of choking depends on the number of strands and the support of the resonant head. This is a listening estimate. Compare with wires off, then bring them just above the loose region. See [Sound On Sound on tuning and damping](https://www.soundonsound.com/techniques/engineers-guide-tuning-and-damping-drums). The cymbal diameter ranges approximate common sizes in the [Paiste catalog](https://www.paiste.com/en/support/s-dealers/product-data).

Click the kick beater, a pedal or the snare wires to find their controls. **Slow on hit** automatically replays the attack. Live motion follows the audio engine during the decay. The snare bed shows four representative vibrating strands interpolated across the chosen number of wires.

## Compressing the kit

In **Mixer**, use **Comp** on a strip and select **Edit mic** or **Edit bus**. The gold meter shows gain reduction with marks at 3, 6 and 12 dB. The stereo detector listens after tone shaping and before the fader. Bleed enters the receiving mic's compressor. Overheads, room and master each have independent settings. The master hears the summed kit.

Use **Amount** for linked changes to threshold, ratio and timing, or adjust them separately. Longer attack preserves more stick impact. Start with a low threshold and a short attack on Room, then lower **Blend** to mix the compressed sound with the original room. Try the 80 Hz detector filter if each kick makes the whole kit duck. It preserves the audio bass. Use the strip toggle to compare at matched loudness. Compression starts bypassed and is saved with the kit.

Under **Mixer → Room → Edit bus**, choose **Adjustable room** for simulated walls, a movable pair and adjustable decay. The three recorded spaces use [OpenAIR stereo impulse responses](../../crates/clip-workbench/assets/live_audio/README.md#drum-room-responses). Wheldrake Wood gives short outdoor reflections. The two Nashville pairs compare a wide position and a more distant balcony. They replace the simulated Room bus, including its early reflections. The close and overhead microphones keep their local reflection paths. Each instrument retains its room send and feeds the same fixed source position. The responses include their own arrival delays and the room insert works on the resulting stereo signal. Switching spaces during playback fades between returns over 30 ms. Each newly selected recording starts with an empty convolution history.

In **Kit**, use **Angled** to see shell depth or **Top** for circular playing surfaces. With **Mics** visible, drag either overhead left or right for spacing and vertically in Angled for height. The kick faces the player. Its port is on the far head. Drum sizes and stand travel are compressed to keep the kit playable. The dimensions in the inspector drive the sound.

For a **wire brush**, choose the narrow or wide fan under **Build → Playing → Stick**. Click a head or cymbal for a tap. Drag on the kit or its enlarged mesh for a sweep. Move faster to accent the scrape and change Velocity to adjust pressure. For a closer look at contact, enable **Slow on hit** before tapping.

## Find a sympathetic ring

In **Focus**, select the drum you want to strike and turn on **Ring check**. The test renders one stroke from rest using the current articulation, strike point, strength and kit settings. It runs separately from live playback. Changing the strike, vibration or pickup repeats the test after you pause. Changing the loop tempo or downstream mixer processing leaves the result in place.

Each row follows a different instrument for 800 ms, using either its close mics or its raw vibration. Click a row to audition the response alone at a raised listening level. Stop a running groove first if you want silence around the audition. The close pair includes its local early reflections. Both measurements exclude mixer inserts, mic bleed and the late room return. Use **Bypass all mics** to check for vibration that a muted close pair or opposing capsule polarities might hide.

Try the kick, press **Hold levels** and turn **Sympathy** down. The gold column shows how much each response changed. To compare tunings, hold levels and recall a second setup with the same striking instrument. Changing the struck instrument or switching between mics and raw sound clears the comparison.

Levels compare each neighbor's RMS from 110 to 390 ms with the source's first 80 ms. The frequency is the strongest peak in the ringing sound. It may be an upper partial or wire noise. A dash marks a response below −96 dB. These are relative model measurements.
