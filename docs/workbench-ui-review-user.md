# Workbench interaction

For circuit calculators, instrument routing, the alternate periodic tables, lens projection and enclosure design, see the [instrument walkthrough and sources](workbench-instruments-user.md).

The workbench uses the same application controls for each category. **Ctrl+K** finds a destination by name or purpose. Try “piano tuning”, “checksum” or “speaker enclosure”. Hover over a shortened section name for the full label and shortcut. Checked keyboard selection, reopening at the first result, and using F1–F12 during search. Checked section widths up to 2355 × 1324. The Textures and Wi-Fi tabs remain visible by request. Both are placeholders.

## Time

The countdown defaults to five minutes. Click the dial to set whole minutes, drag past the top to add another hour or edit minutes and seconds directly. If multiple timers finish while you’re on another page, they share a single dismissible notice.

## Audio

Opening **F9 → MIDI** starts listening to all available inputs. Use **Inputs** to narrow the selection or **Disconnect** to stop. Before any events arrive, choose **Offline performance** to try three instruments without connecting hardware. Each input has a mode selector, also available in **Inputs**. The workbench saves manual overrides for live inputs in `midi-modes.json` beside the user configuration. Each choice belongs to the reported port ID and instrument name together. A renumbered or renamed input starts on Auto. Returning to Auto removes the override. The file excludes raw MIDI and offline display choices.

- **Auto** groups voices when the instrument reports an MPE zone via RPN 6.
- **MPE** combines the note roll and overlays expression by voice, including for instruments that never announce a zone. The number range shows the lowest and highest values across voices. Hover for a per-channel reading.
- **Channels** keeps each channel separate, including on instruments that announced a zone.

Click a colored voice to follow its channel, an input name to isolate it, or a graph to enlarge it. **Recent only** hides idle controls. **Freeze graphs** holds the display while capture continues. Move the pointer to inspect one instant across the graphs. **Voices & MPE** shows the keyboard and pitch in semitones. **Messages** keeps individual events and their original channel numbers.

**Controllers** shows a meter for each control. Dots show current positions. The thin line underneath spans the range covered during the selected time interval. Search by name or number, such as `bend`, `74` or `NRPN`. Either half of a 14-bit CC pair finds the combined value. Click a meter to open its history in **Graphs**. The filter and freeze time survive the round trip.

The [Live rig routing guide](../crates/clip-workbench/assets/live_audio/README.md) covers optional ports, gain staging and the three bypass controls. This capture uses a private PipeWire graph with generated signals.

The [multisampler guide](multisampler-user.md) walks through a capture with the test synth and shows the keymap and loop editor.

## Language

[Optional language setup](../crates/clip-workbench/src/tools/language_extra/README.md).

## Developer

In **Generate → Table**, edit the example or use **Clear** to start an empty schema. **Add field** opens the type list. Type a search and press Enter to choose the first match. Click an existing type to change it. Set bounds, precision, null frequency and date format on the relevant fields. Related fields such as first name, surname and email refer to the same generated person. Keeping the seed reproduces the records across CSV, TSV, JSON and SQL. **Shuffle** changes the seed.

The timestamp inspector uses one sample for all live readouts. Its default is 10 Hz. Choose **1 Hz** for a quieter display or **VSync** to refresh with the window. **Now** holds the sample at full precision. **Clear** returns to the live clock.

## Science

Searching for Planck selects the Planck constant ahead of the molar and reduced forms. Clear the search to see the selected value in the full list.
