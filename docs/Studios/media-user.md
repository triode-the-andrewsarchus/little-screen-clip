# Audio, MIDI and video

Open a file from its [preview strip](../File%20Manager/file-strips-user.md) to work with one source. The sample controls are live on the local server. Use the desktop to hear sound, send MIDI, copy selections or write an export.

For more than one source, open the [timeline editor](timeline-user.md). The **Timeline** button takes the current recording or MIDI file into an arrangement.

## Audio

Start in **Inspect & Slice**. Drag across a loud part of the sweep and zoom in on its edges. **Snap 0-Cross** moves the cut to a nearby zero crossing. **Loop** repeats the selection on the desktop. Use **Multi-region** to keep several cuts, or **Transients** to locate attacks. Check whether the copy and save buttons refer to the whole track or the selected region before exporting.

![Audio in Files](screen:viewer-audio)

## MIDI piano roll

Read left to right for time and bottom to top for pitch. Each bar lasts as long as the note. Switch from **All Tracks** to one of the 24 tracks to isolate a part. The header shows tempo, duration and note count. **Copy MIDI** preserves performance data. Use the desktop synthesizer to hear the notes.

![MIDI piano roll in Files](screen:viewer-midi)

## Sample instruments

Select an instrument, then a region. Compare **Soft tone** with **Bright tone**. Both can cover the same notes while responding to different key velocities. The root note is where the sample plays at its recorded pitch. Switch between **Mapping** and **Pads** to inspect the arrangement. See [multisample readers](../multisample_readers-user.md).

![Sample instruments in Files](screen:viewer-instruments)

## Pad assignments and tuning

The four MPC banks run from A to D. Pad 01 is at the lower left of each bank. Select a colored pad to see which sample layers respond at each velocity. The sample names stay in the map and Files sends no MIDI.

![Inspect an MPC pad bank](screen:viewer-mpc-program)

Select a tick on the Scala ruler. The upper number is the degree and the lower one is its distance from the root in cents. Drag **Root** to see how the selected frequency changes. The ratios in the source stay unchanged.

![Explore a tuning](screen:viewer-scala-tuning)

## VCV Rack patches

Choose **Fit Rack** to locate the entire patch, then follow the cables from the oscillator through the filter and amplifier to the output. **Panel Artwork** changes how the modules are drawn. This view shows the saved patch without running its plug-ins.

![VCV Rack patches in Files](screen:viewer-rack)

## Video player

The counter gives the playhead position and total duration. Click along the timeline to seek. The sample cycles through solid colors and may take a few seconds to start. On the desktop use **Space** to play or pause, the arrow keys to seek and **F** for fullscreen. A [video strip](strip:video) provides a quick overview before you open the player.

![Video player in Files](screen:viewer-video)

An Insta360 video opens on its first ordinary video track. If the camera recorded separate lens views, Files shows the recorded view without stitching or stabilization. When a track exceeds the playback limit, open the file to inspect its track headers. Insta360 photos open in the image viewer.

## Streaming playlists and fragments

A local audio playlist can play a selected track. An HLS playlist opens an offline timeline instead. Select a segment to read its sequence number, duration and byte range. In a master playlist the bars show peak bandwidth for each variant. Links and encryption key locations never trigger requests.

![HLS segments and discontinuities](screen:viewer-hls)

A DASH manifest groups the available encodings into adaptation sets. Select a bar for its codec, resolution and media template. The segment run records show repeated entries together, including open repeats in live streams.

![MPEG-DASH representations](screen:viewer-dash)

In an M4S file each bar spans a range of bytes. Choose a track fragment or sample run to inspect timing in track ticks. Initialization files can supply a timescale and codec. Files reads each item independently, so a fragment can lack those details.

![Fragment headers and sample runs](screen:viewer-fragment)

## Subtitle cues

Use **Prev** and **Next** to inspect each cue and compare its start and end with the coverage bar. The sample has four cues and a peak of two at once. Look for the overlap, then switch to the text to inspect the timing and placement instructions.

![Subtitle cues in Files](screen:viewer-subtitles)

For layers, pads and kits across many files, see [Audio Constellation](../File%20Manager/constellation-user.md). For instruments, analysis and effects in the workbench, see [Audio and instruments](../Workbench/audio-user.md).
