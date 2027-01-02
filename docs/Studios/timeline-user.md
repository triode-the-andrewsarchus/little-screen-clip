# Timeline editor

Open an Audacity project in Files, choose **Timeline** under **F9** in the workbench, or use **Timeline** in the [audio or MIDI editor](media-user.md). From the audio editor you can bring across the current edit or separated stems, return to the arrangement, and add another take.

## Try an edit

The sample is silent. Click **Splice** in the ruler to select its range. Click halfway through the **Room tone** region, press **S**, then drag the right half later. Use **Ctrl+Z** twice to put it back. In the local guide the edits last only for the example session. Use the desktop for playback, recording, plug-ins and saving.

![Audacity timeline with a silent region and a range label](screen:viewer-timeline)

## Arrange and label

- **Navigate** with the wheel over the ruler to zoom. Middle-drag to pan. **F** fits the arrangement. Click to cue, **Space** plays or pauses, and **L** loops the selected range or the arrangement.
- **Move** a region by dragging its body, even between audio tracks. Drag an edge to trim. Shift-drag the middle to slip the audio under fixed edges or an edge to stretch. Drag an upper corner to fade. **G** toggles snap. Hold **Alt** to bypass it temporarily.
- **Copy a section** by dragging across the ruler. Close the piano roll to direct edit shortcuts to the whole arrangement. Use **Ctrl+C**, **Ctrl+X**, **Ctrl+V** or **Ctrl+D**. **Ctrl+Shift+V** and **Ctrl+Shift+D** link audio gain, pitch and source envelope between copies. Notes stay independent.
- **Label a point or range** with **Ctrl+B**. Enter a title, pick a label track and press **Enter**. Right-click a label to rename, move or delete it, or to set its low and high frequency bounds. The list at the top of the editor lets you choose between overlapping labels.
- **Recover an Audacity cut** by clicking its red line or selecting the parent region. The inspector lists each cut, including ones outside the trimmed edges. **Restore** inserts the hidden audio and shifts the right half to make room. If another region is in the way, move it first or choose **Extract to muted track**. Extraction leaves the original cut intact.
- **Change tempo** in the transport. Notes and labels keep their beats. Select an audio region and choose **Stay** to keep its times in seconds, **Move** to follow the start beat at the same speed, or **Stretch** to follow both ends at the same pitch.

## Divide time in the piano roll

Choose **+ Track → Instrument**, then **Piano roll**. The name at the top of the roll switches the track you edit. All rolls share the timeline ruler above.

1. Drag over the small cells above the keys. Press **5** to divide that span into five. Select just the last division and press **3**. The three new cells together occupy the old fifth cell.
2. Drag an inside boundary to give adjacent cells unequal lengths. Double-click a bracket to set weights. Enable **Retime notes with weights** to move notes along with the boundaries. The grid can apply to all keys or just one drum or pitch.
3. Set velocity and gate in **Edit**. Use **Fill** to add missing notes in the selected cells or **B** to paint as you drag. Turn off Paint to drag out one longer note. **Clear** removes the subdivisions and keeps the notes.
4. Drag notes to move them or either end to resize. Shift-drag to select, Ctrl-drag to copy and right-drag to erase. **Q** snaps starts. Arrows nudge notes. **Ctrl+↑** or **Ctrl+↓** moves one period of the current tuning.

## Follow pitch and tension

Open the scale menu to highlight a root and mode. Right-click a piano key to change membership in a custom scale. Scale highlighting leaves pitches alone. Under **Tuning** or **MPE**, choose an equal division or import a Scala `.scl` file, then set the reference key and frequency.

Open **↔** to choose a comparison. **Last placed** follows entry order even when you work backwards. **Previous in time** follows the earlier onset. Check other tracks to see their notes faintly behind yours. Choose **Reference** on one to compare with its sounding pitch.

Hue identifies the interval, stronger saturation suggests more tension, and lightness distinguishes scale notes. The tension estimate describes the interval. How it feels also depends on the surrounding music. Hover to read the direction, exact cents and reference pitch. A pitch bend moves the note ribbon. The color can change on a straight note when the reference bends underneath it. With **Shape notes by tension** enabled in **↔**, the two edges also draw closer together as tension rises. The center stays on pitch. The reference roll uses the accent color so you can pick it out among the other tracks.

In the lower lane, **Velocity** shapes the attack and **Lift** sets note-off velocity. Select a note to draw **Pitch bend**, **Pressure** or **Timbre**. Hold **Shift** to snap bends to semitones. Right-click a point to remove it. Set the MPE bend range to match the receiving instrument.

## Play and record

Open **I/O**, select a track and choose **Arm**. For audio choose an input and channels. On an instrument, choose MIDI, the lower or upper MPE zone, or a local OSC connection. **Monitor armed instrument** lets you play through the track and its effects with the transport stopped. **Panic** stops external notes and instrument monitoring.

Drag a time range first to punch into it. Press **R** to start and again to keep the take. If two controller streams could change each other's notes, the take gets an adjacent instrument track. If the project is full, make room and choose **Try placing again** in **I/O** before closing. An unplaced take lives only in memory.

Choose the external send track separately in **I/O**. Program changes and controller events follow that track. SysEx requires explicit permission for the connection. Local OSC uses `/midi` with type `,m` and `/sysex` with type `,b`.

## Shape the sound

- In **Sample pads**, drop audio on a pad or double-click it. Tap near the top to hit harder. Add layers and choose **Split velocity evenly**, or set each layer's key and velocity ranges. Use the same nonzero choke group for sounds that cut each other off. Drag pads to swap sounds while leaving the pattern in place.
- Select a region and choose **Clip envelope** to draw gain on its waveform. Drag a point to move it, hold **Alt** for free timing, or right-click to remove it. The points follow the sound through trimming, stretching, and reversing. Linked copies share the edits. Press **A** to finish.
- Choose **Volume** or press **A** for track automation. Add or drag points on the track. Right-click removes a point. The inspector sets interpolation, EQ, level, pan and the output bus. A pre-fader send ignores changes to the track fader. A post-fader send follows them.
- Choose **+ Plug-in** to add a device. Instruments can overlap in key or velocity. Effects process audio down the strip. Drag the strip boundary to resize it. Pop out an editor, pin it to keep it visible across track changes, or choose **Dock**. A parameter lock overrides the value for the selected notes and releases it at the end of the gate.

## Save and export

**Ctrl+S** saves a Little Screen timeline (`.lscdaw`) with its audio and settings. Reconnect plug-ins explicitly after opening it. **Ctrl+Shift+S** saves a new file. The source Audacity project stays untouched.

Use **Timeline** to export a copy. Audacity 3 and 4 copies keep compatible edits and combine volume automation into clip envelopes. Audacity 3 stretches all regions on future tempo changes. Audacity 4 moves the start of every region and respects the stretch setting. Check source notices for bypassed effects and unsupported tracks. Close a project in Audacity before opening its latest save here.

**Keep a native copy if you need stereo cuts.** Audacity can discard cut lines while joining channels when it opens a stereo track. Extract important cuts to muted tracks before exporting. Select a recovered region to see any cuts inside it.

For a finished mix, export **WAV** at your chosen rate and depth. Use a time selection for just that span. **MIDI** exports notes, controllers, tempo, meter and markers. When several parts need independent MPE zones, the receiving player must respect MIDI port assignments.
