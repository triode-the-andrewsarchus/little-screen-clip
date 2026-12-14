# Multisampler

Press **F9 → Multisampler** or **Ctrl+K**, type “multisampler” and press Enter. For a first run, select **Test synth**, check **Learn noise**, then choose **Capture C3 · v96** with the default range. The button follows the selected note and velocity. This generates a stereo tone with hiss entirely in memory. **Play** and **Audition loop** use your output device.

![Reviewing a captured test note](assets/multisampler.png)

## Build an instrument

1. **Choose the source.** Guided prompts you to play one note at a time. MIDI sends note-on and note-off to the chosen output and channel. In either mode, use **Scan ports** to select the audio input from your interface. For a stereo synth, connect both outputs and enable Stereo. Match the sample rate to PipeWire. The first inputs default to MIC1 and MIC2 from [live routing](../crates/clip-workbench/assets/live_audio/README.md).
2. **Lay out the grid.** From and To use MIDI note numbers with C4 at 60. **Every** sets the spacing in semitones. Click a key or a velocity cell to select a take. Enter velocities such as `40, 80, 120` to create three rows. Each cell holds one take. Guided mode labels the requested pitch and velocity and relies on you to play them.
3. **Set timing.** Hold controls MIDI note length or the maximum guided hold. Tail allows time for decay. Expand **Onset and silence** to set the attack threshold in dBFS. Silence controls how long to wait before ending a quiet take. If the first attack disappears, lower Trigger. If the recording ends between pulses in a slow tremolo, increase Silence.
4. **Optionally learn noise.** Stay silent for two seconds at normal gain. The same profile is used for subsequent takes. Choose Relearn after a gain change. Use original switches one take back to its raw audio. Reduction affects future captures. Listen for damage to soft notes and cymbal tails before recording a full keyboard.
5. **Capture missing** works through the empty cells. Wait for “Waiting for onset” before playing in Guided mode. Stop or leave the tab to interrupt the batch, then choose Capture missing to resume during the same session. Clipping pauses the batch. Select a cell to retake it. Swap last take recovers the previous recording from the most recent replacement.
6. **Review** the waveform. Scroll to zoom, drag the waveform to pan, or choose **Zoom to loop**. Drag a marker or edit its frame number. Loop end and Out are exclusive. Find loops leaves unsuitable takes as one-shots. Listen with Audition loop and adjust Blend to crossfade the seam. Undo and redo apply to the selected take’s markers.
7. Select **Export** beside the note map and review the key and velocity ranges. Choose an existing folder and an unused instrument name, then save the takes. Only captured cells in the current grid are saved. Neighboring notes and layers cover missing cells. All formats creates a single folder with WAV, SFZ, SoundFont 2, Decent Sampler and Bitwig files.

Takes stay in memory until you close the workbench or discard the session. Export saves the selected sound and mappings. It does not save the editor history, alternate takes or noise profile. A large session may need shorter samples or fewer layers to fit the capture budget. Export before changing instruments.

See [analysis and benchmarks](../crates/clip-workbench/src/tools/multisample/analysis/README.md) and [format details](../crates/clip-workbench/src/tools/multisample/export/FORMATS.md). The [SampleRobot 6 manual](https://activation.samplerobot.com/Manuals/SampleRobot_6_Pro_Manual.pdf) informed the capture settings and loop review workflow.
