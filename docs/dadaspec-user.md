# Native Dadaspec audio previews

Dadaspec is an optional mirrored stereo mel spectrogram. The upper half shows
left-channel energy with bass at the center; the lower half shows the right
channel with bass at the center. Mono is mirrored. Bass contributes red, mids
green, and highs blue. Each channel and color band is normalized independently:
these are perceptual thumbnails, not absolute-level measurements.

## Choosing the view

- **Files List, Columns, and Music:** View → Audio → Dadaspec. The preference is
  saved as `[file_manager] audio_dadaspec = true`; Waveform and Spectrum remain
  separate choices. The same preference selects Dadaspec in Shelf audio previews and constellation hover cards.
- **Rolling audio:** enable **Dadaspec** in the rolling strip header. This displays
  the frozen stereo snapshot; Refresh or Ctrl+R captures a new snapshot as before.
- **Sample rack layer editor:** enable **Dadaspec** above the trim canvas. It
  defaults to the Files audio-view preference and keeps trim/pan/zoom controls.
- **Little screen and its workbench mirror:** set `[audio] dadaspec = true` in
  `config.toml`, then use `clipctl reload` (or restart the daemon).
  This also supplies the initial choice for rolling audio previews. Reopen the
  workbench to load its mirror default after editing configuration; rolling views
  also have their own toggle.
  Existing waveform geometry remains the default.

Audio Studio in both desktop applications, including video audio, uses the
existing waveform. MIDI piano rolls, digital-decoding signal plots, and
frequency-analysis views retain their respective note/frequency displays.
