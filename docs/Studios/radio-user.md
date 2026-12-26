# Radio, packets and traces

These viewers work with recorded files. You can explore the supplied examples without an attached radio, bus or reader.

## RF sweeps

Choose a trace and place markers A and B on opposite sides of the dip. The best observed match depends on the visible frequency band. Zoom in, compare the readout and use **Copy band as CSV** on the desktop to take the selected measurements.

![RF sweeps in Files](screen:viewer-touchstone)

## Compare RF sweeps

The second sweep shifts the response by 45 MHz. Compare **Fit sweeps** with **Fit overlap**. Only the overlap contains measurements from both sources. Move the marker through the dip and use **Swap A/B** to check the direction of the difference.

![Compare RF sweeps in Files](screen:viewer-rf)

## Radio channel lists

Type part of a channel name into **Find channels**. Compare the filtered list with the frequency map. **Fit map** returns to the displayed range. A saved channel is a programming entry, so its presence says nothing about current activity.

![Radio channel lists in Files](screen:viewer-radio)

## GNU Radio flowgraphs

Select a block and inspect its inputs and outputs. Compare **Direct links** with **Upstream** and **Downstream** to trace the signal path. Check the sample rates along it. The viewer reads the saved graph without running its blocks.

![GNU Radio flowgraphs in Files](screen:viewer-flowgraph)

## I/Q recordings

Choose **Fit recording**, then compare the activity trace with the waterfall. Change **Burst threshold** and watch which intervals qualify as bursts. Check the recording metadata for the sample rate and center frequency before reading the frequency scale.

![I/Q recordings in Files](screen:viewer-iq)

## Packet captures

Choose a protocol, then narrow the results by address or port. Select a packet and compare its decoded fields with the corresponding bytes. Clear the display filter to return to the capture. Filtering leaves the file intact.

![Packet captures in Files](screen:viewer-packets)

## CAN bus logs

Select a bus or choose a frequent identifier under **Top IDs**. Compare its frames across time. **Errors only** restricts the list to recorded error frames. On the desktop **Attach DBC** supplies additional signal names and scaling when you have the matching description.

![CAN bus logs in Files](screen:viewer-can)

## Infrared pulses

Choose a signal and inspect the carrier frequency and duty cycle. Read the pulse start, duration and level from the selected interval. **Fit** shows the whole train. The gaps between pulses help distinguish a repeated pattern.

![Infrared pulses in Files](screen:viewer-infrared)

## NFC tag memory

Compare the number of bytes read with the total capacity. Choose a block and inspect the byte values beside the character column. Unread positions are unknown. A recorded zero is a known value.

![NFC tag memory in Files](screen:viewer-tags)

## One-wire records

Inspect the ROM separately from the saved storage pages. The example shows a ROM checksum mismatch. Treat that as a warning about the recorded bytes and check the source before relying on the identifier.

![One-wire records in Files](screen:viewer-onewire)
