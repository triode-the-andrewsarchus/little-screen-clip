# Workbench interaction review

For circuit calculators, instrument routing, the alternate periodic tables, lens projection and enclosure design, see the [instrument walkthrough, sources and screenshots](workbench-instruments.md).

The review covers all 78 destinations after combining Sounds and Word explorer with Word lookup. The initial review and follow-up used the native workbench in a compact 1177 × 736 window. Separate passes checked the wider 1766 × 993 layout, the 960 × 540 fallback and the light theme. The notes below identify the important check for each page. Follow-ups include interaction tests with known inputs, offline helpers and synthetic fixtures. A visual check does not imply a hardware test.

The workbench uses the same application controls for each category. **Ctrl+K** finds a destination by name or purpose. Try “piano tuning”, “checksum” or “speaker enclosure”. Hover over a shortened section name for the full label and shortcut. Checked keyboard selection, reopening at the first result, and using F1–F12 during search. Checked section widths up to 2355 × 1324. The Textures and Wi-Fi tabs remain visible by request. Both are placeholders.

![Tool finder showing keyboard shortcuts, tool descriptions and a suggestion for the current clipboard item](assets/tool-finder.png)

## Art

| Tool | First review focus | Follow-up |
|---|---|---|
| Screen ruler | Screen selection and measuring workflow | Measured both drag directions on an isolated display. Checked the diagram, angle, area, inclusive pixel counts and previous results. |
| Color picker | Area sampling and color history | Captured a pixel and a two-color area. Verified the mean, mode and frequency. Cleared, restored and opened a sample in Color lab. |
| Palette maker | Ramp editing and reference space | Dropped photos on X11 and Wayland. Checked the split preview, swatches, dithering and PNG controls together at the fallback width. |
| Composition | Guide preview and overlay | Dragged and moved a photo crop, undid and redid it. Checked the exported dimensions and compared the result with a separate crop of the original. |
| Color lab | Blend models, contrast and harmony | Checked both picker shapes, contrast and harmony. Swapped A and B and checked that both selected outlines stay clear of the tabs at 960, 1177 and 2355 points wide. |
| Color vision | Simulation, split and blinking | Compared the original, simulation and split views. Verified the temporary switch on Space and return on release. |
| Gradients | Stop editing and export visibility | Reviewed stop targeting, interpolation options, dithering and PNG versus CSS output. |
| Compare | Split, difference and momentary comparisons | Checked the A and B selectors, split, difference and hold-to-blink modes. Different dimensions have an explicit warning. |
| Pixel art | Palette controls, tiles and output | Checked tile selection, palette reduction and frame spacing in the sprite sheet view. |
| Typography | Typeface comparison and coverage | Switched typefaces, edited a sample and checked wrapping, kerning, ligatures and missing glyph feedback. |
| Lighting | IC-Light and shading controls | Tested a custom prompt, sliders and an exact seed. Cancelled and repeated a local GPU render. Compared detail and model modes, held Space to blink, set strength to zero and saved a full-size PNG. Checked the separate shading reference. |
| Textures | Intentional placeholder | Visible planned tool. Generation remains deferred. |

## Time

The countdown defaults to five minutes. Click the dial to set whole minutes, drag past the top to add another hour or edit minutes and seconds directly. If multiple timers finish while you’re on another page, they share a single dismissible notice.

| Tool | First review focus | Follow-up |
|---|---|---|
| Date math | Calendar range and duration | Checked range selection, date offsets and workday controls. Tested leap years and weekend boundaries. |
| World clocks | Shared working hours and time zones | Checked the shared ruler and working hours. Tested both offsets for a repeated hour and restored the previous time after entering a skipped hour. |
| Timers | Running countdown and stopwatch | Dragged through the hour to 63 minutes. Started a named timer with Enter, removed it, restored it paused and resumed. Copied three lap splits and restored all three after a reset. |
| Task log | Session totals and correction | Paused, switched and filtered activities. Undid and redid a manual correction with another clock running. Compared the TSV with all completed sessions. |
| Timecode | Timecode, frames and rounding | Reviewed frame stepping, rounding, alternate-rate comparison and drop-frame boundaries. |

![A running countdown and a paused stopwatch with three lap times](assets/timers.png)

## Networking

| Tool | First review focus | Follow-up |
|---|---|---|
| HTTP | Request and response separation | Sent a loopback request and inspected the response body, status and long header values. |
| TLS | Host and certificate chain | Inspected a local TLS fixture with a custom port and checked certificate details and error handling. |
| URL | Decoded parts and query pairs | Compared encoded and decoded fields, including repeated query keys. |
| Services | Local service results and filters | Used simulated mDNS records to verify changing ports, removing a result and copying filtered rows. No live discovery request on a private LAN. |
| Events | Change history and interface identity | Inspected the initial snapshot. Verified filtering, clearing, receiving a new observation and undoing the clear. Checked the copied order and previous values. |
| Wi-Fi | Intentional placeholder | Visible planned tool. Radio-dependent testing remains deferred. |
| Quick info | Interface status and throughput | Reviewed interface state, link speeds and per-interface graphs in the host and a fixture. |
| Health | Traffic and idle latency | Checked traffic and the inactive latency area. The local check can run without an extra address. |
| Latency | Target labels and bufferbloat | Checked automatic and manual graph limits, single-target labeling and median calculations. |
| Ping | Latency scale and packet loss | Checked continuous bars, time and latency labels, mean and loss statistics with fixture data. |
| Connections | Socket filtering and refresh | Checked independent protocol and state controls and stable table placement during refresh. |
| DNS | Record lookup and results | Checked the grouped record chooser and reverse selection for a literal address. |
| LAN speed | Unconfigured state | Reviewed disabled setup and destination validation. The isolated profile did not run a throughput test. |
| Calculators | Subnet and transfer comparison | Checked the address bit boundary and transfer time comparison at both sizes. |
| Wake-on-LAN | Device chooser and quick wake | Checked that 14 suggestions fit on a tall screen. Scrolled a combined list of 29 devices and selected a late entry while the editor stayed visible. No wake packet sent. |

## Audio

Opening **F9 → MIDI** starts listening to all available inputs. Use **Inputs** to narrow the selection or **Disconnect** to stop. Before any events arrive, choose **Offline performance** to try three instruments without connecting hardware. Each input has a mode selector, also available in **Inputs**. The workbench saves manual overrides for live inputs in `midi-modes.json` beside the user configuration. Each choice belongs to the reported port ID and instrument name together. A renumbered or renamed input starts on Auto. Returning to Auto removes the override. The file excludes raw MIDI and offline display choices.

- **Auto** groups voices when the instrument reports an MPE zone via RPN 6.
- **MPE** combines the note roll and overlays expression by voice, including for instruments that never announce a zone. The number range shows the lowest and highest values across voices. Hover for a per-channel reading.
- **Channels** keeps each channel separate, including on instruments that announced a zone.

Click a colored voice to follow its channel, an input name to isolate it, or a graph to enlarge it. **Recent only** hides idle controls. **Freeze graphs** holds the display while capture continues. Move the pointer to inspect one instant across the graphs. **Voices & MPE** shows the keyboard and pitch in semitones. **Messages** keeps individual events and their original channel numbers.

![MIDI graphs for three offline inputs](assets/midi-graphs.png)

**Controllers** shows a meter for each control. Dots show current positions. The thin line underneath spans the range covered during the selected time interval. Search by name or number, such as `bend`, `74` or `NRPN`. Either half of a 14-bit CC pair finds the combined value. Click a meter to open its history in **Graphs**. The filter and freeze time survive the round trip.

Compare [Graphs](assets/midi-dense.png) and [Controllers](assets/midi-meters.png) at desktop size. These captures use the same 16 simulated inputs, including four MPE keyboards.

The [Live rig routing guide](../crates/clip-workbench/assets/live_audio/README.md) covers optional ports, gain staging and the three bypass controls. This capture uses a private PipeWire graph with generated signals.

![Instrument gain, hardware send and returns, stereo amp and cabinet, master and monitor meters](assets/live-rig.png)

The [multisampler guide](multisampler.md) walks through a capture with the test synth and shows the keymap and loop editor.

| Tool | First review focus | Follow-up |
|---|---|---|
| Multisampler | Capture setup, keymap, editor and export | Captured nine notes with the test synth and noise learning. Edited waveform markers, inspected key coverage, exported the instrument and checked overwrite refusal. |
| MIDI | Live views, controllers, MPE and event log | Switched one instrument between grouped and individual channels. Checked the 16-input layout, a 70-CC input and an NRPN trace with generated events. Saved a display preference in a temporary profile, restarted the app and cleared it without subscribing to devices. |
| Live rig | Input and effects routing | Patched a private PipeWire graph with test signals. Checked either mic alone, matched stereo mics, direct instrument, pedal loop, and separate amp and cabinet bypass during a stereo WAV recording. |
| Tuner | Pitch history and stretch | Checked raw and averaged pitch, sustained input and piano stretch with simulated tones. |
| Spectrum | Frequency and time axes | Reviewed the spectrum, peak hold and waterfall with a synthetic signal and checked the scale under the pointer. |
| Fretboard | Frets, courses and harmonics | Checked the 6-string multiscale view, both 12-string layouts and independent tuning of a triple-course partner. Switched to five positions, adjusted tone while playing and checked Space replay, Shift-click chords, flatwounds and the selected string spectrum. Measured Space to signal onset through a paced virtual ALSA output for a low B and 12-string guitar and bass chords. |
| Stereo | Levels, field and balance | Checked the stereo field, channel balance and correlation display both at rest and with a generated signal. |
| Generator | Source and output control | Checked white, pink and brown sources, the four filter options, Q, the response probe and the filtered waveform against a virtual output. No signal was sent to hardware. |
| Music | Note selection and timing | Checked pitch selection on the keyboard, interval presets, delay subdivisions, samples and buffer time. |

## Language

[Optional language setup](../crates/clip-workbench/src/tools/language_extra/README.md) includes a screenshot of stress and meter aligned with the syllables.

| Tool | First review focus | Follow-up |
|---|---|---|
| Translate | Offline pairs, exchange and script rendering | Checked 22 local directions, swapped input and output, selected bidirectional text, and translated clipboard text with Ctrl+Enter. |
| Scansion | Syllable alignment and verse | Scanned English and Finnish examples with Prosodic, inspected aligned syllables and checked keyboard submission. |
| Text analysis | Checks, repeats and counts | Checked the sample, live writing checks, line selection, frequencies and phrases. Loaded Markdown from the left hand. |
| Word finder | Anagrams and patterns | Checked patterns, blanks, length filters and rack searches. Followed an anagram directly to its definition. |
| Unicode | Encoding and normalization | Inspected combining marks, compatibility forms and joined emoji. Loaded a longer clipboard selection and checked scrolling. |
| Word lookup | Homophones, semantic neighbors and lookup | Looked up night and checked knight and nite alongside pronunciation, meanings, related words and rhymes. |
| Character lookup | Glyph map and selection | Checked the initial halfwidth arrow, symbol map, visual and language weight, and selection history. |

## Calculators

| Tool | First review focus | Follow-up |
|---|---|---|
| Standard | Expression entry, results and plots | Checked the bottom input, grouped exact and approximate copy actions, the Syntax guide and plot readability. |
| Bit math | Bit grid and outputs | Checked the 32-bit selection, pin, custom CRCs and fixed input. The 64-bit detail area scrolls separately. |
| Difference equations | Equations and plots | Reviewed equations, the filter designer, signal lab and sweep. Dragged a sweep probe, switched between stacked and overlaid traces and checked the phase plot in both appearances. |
| Electronics | Components, diagrams and units | Selected a wheel sector, loaded the divider, probed LED curves and RC response and checked the markings and E96 guide. |
| Uncertainty | Ranges and distribution | Inspected density labels, draggable threshold, tail probabilities and median reset. Evaluated each expression in the syntax guide. |
| Programmer | Number systems and factors | Checked integer and base conversions, reusable factors, modular math and combination controls. |
| Herbie | Inputs, run status and feedback | Ran the local engine. Checked domain and precision, side-by-side rewrite feedback and FPCore disclosure. |
| Geometry | Construction and measurements | Reviewed rectangle, circle and polygon construction, point editing, dimension toggles and fit. |

## Developer

In **Generate → Table**, edit the example or use **Clear** to start an empty schema. **Add field** opens the type list. Type a search and press Enter to choose the first match. Click an existing type to change it. Set bounds, precision, null frequency and date format on the relevant fields. Related fields such as first name, surname and email refer to the same generated person. Keeping the seed reproduces the records across CSV, TSV, JSON and SQL. **Shuffle** changes the seed.

![Schema editor and a preview of the generated people table with an added UTC timestamp](assets/generated-table.png)

The timestamp inspector uses one sample for all live readouts. Its default is 10 Hz. Choose **1 Hz** for a quieter display or **VSync** to refresh with the window. **Now** holds the sample at full precision. **Clear** returns to the live clock.

| Tool | First review focus | Follow-up |
|---|---|---|
| Regex | Matches, captures and replacement | Jumped to a Japanese match on line 98, copied only that match and applied and restored replacements. Checked error feedback. |
| Structured data | Conversion and validation | Reviewed the source and result panes, format conversion and validation. |
| Encode | Direction, source and output | Checked the format and direction selectors and text output. |
| Hashes | Digest comparison and files | Compared a full checksum line with a known local file. Tested an empty file, a cancelled large read, and drops on X11 and Wayland. |
| Timestamp | Epoch and local formats | Checked a 19-digit nanosecond timestamp, negative milliseconds, local and UTC dates and elapsed time. Tested live pacing at 1 Hz, 10 Hz and display refresh, freezing with Now and resuming with Clear. |
| UUID | Generation and inspection | Generated and copied seven v7 IDs. Verified uniqueness and order, then inspected a compact v4 ID, malformed input and a previously generated ID. |
| Systemd | Linked units and next runs | Checked both units, local and UTC times, invalid schedules and dates in the past. No units were installed. |
| SQLite | Input, query and result | Checked the source table, SQL entry and query result. |
| Generate | Dataset options and output | Added a timestamp by keyboard, changed field types, undid edits and restored them. Checked consistent profiles across columns, output escaping and SQL insertion into SQLite. |

![Regex with named captures and a replacement preview](assets/developer-regex.png)

## Science

[Searching for Planck](assets/constants.png) selects the Planck constant ahead of the molar and reduced forms. Clear the search to see the selected value in the full list.

| Tool | First review focus | Follow-up |
|---|---|---|
| Elements | Table and selected element | Checked search, family highlighting, selection, zoom and the property panel in the grid and all three alternative layouts. |
| Formula mass | Amounts and composition | Reviewed formula parsing, mass and amount controls, percentage strip and element breakdown. |
| Constants | Search and handoff | Searched for Planck and checked the selected row with the pointer elsewhere in both themes. Checked pins and the handoff to Standard. |
| Astronomy | Solar timeline and events | Reviewed date and location inputs, solar and lunar altitude, twilight bands and eclipse list. |
| Optics | Distortion and focal plane | Loaded a photo, moved the center, compared the distorted grid and photo, held Space for the original and exported a clipped PNG. |
| Waves | Units, waveform and propagation | Reviewed medium selection, frequency and wavelength units, waveform probe and propagation calculations. |
| Speaker box | Driver, enclosure and response | Inspected multi-woofer fits, rotated and opened the assembly, compared acoustic curves and saved and reloaded projects. Checked the moved holes in the exported SVG and the panel schedule. |

## Data

| Tool | First review focus | Follow-up |
|---|---|---|
| Table | Import, filters and preview | Checked the editable table, header handling, apply action and filtered preview. |
| Statistics | Column summaries | Reviewed field selection, descriptive statistics and linked sample plot. |
| Chart | Axes and chart interaction | Checked axis choices, swap and scatter, line and bar views. |
| Distribution | Bins and quartiles | Reviewed bin controls, count scale, box plot and quartiles. |
| Matrix | Correlations and heatmaps | Checked the correlation grid, heat map and paired scatter view. |
| Curve fit | Model, fit and estimate | Reviewed linear and quadratic fits, residuals and prediction marker. |
