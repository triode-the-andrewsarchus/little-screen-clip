# Electronics and measurements

Start with the file type and units. Artwork uses physical coordinates, recordings use time, and a frequency sweep has its own horizontal axis. For multiple files, select compatible entries together on the desktop and choose the comparison or analysis action.

## Gerber layers

Use **Fit view** to see the full board layer. Check the decoded units, coordinate format and polarity before zooming in. Drag to pan and double-click to fit. This example contains a single trace, so the extent is the bounds of that artwork.

![Gerber layers in Files](screen:viewer-gerber)

Files also recognizes Gerber photoplots saved as `.pho`. A photoplot depicts one fabrication layer. To check changes, compare it against the corresponding layer in another revision.

## PADS boards

Select **Top** or **Bottom** to follow traces on one side. Through pads, drills and vias stay visible on both. Turn off **Pours** and **References** to see where a trace meets a pad, or right-click a layer to isolate it. **Show all** restores the layers. When parts sit well outside the board, **Fit board** frames the outline and **Fit view** includes the surrounding workspace.

![A two-sided PADS layout with separate copper layers](screen:viewer-pads)

Native layouts show the saved copper. Empty pour boundaries can mean the design has no saved fill. Files lists net names in **Details** but does not assign a net to each trace or verify clearances. For an exported ASCII board, Files uses the KiCad importer when available.

## KiCad layouts

Compare the board outline with the copper geometry. Use layer controls to isolate the trace and inspect the net and footprint counts. A board can contain an outline and routing even when it has no placed footprints. See [EDA previews](../eda_previews-user.md) for companion files.

![KiCad layouts in Files](screen:viewer-kicad)

## Plotter paths

Choose a pen and toggle **Show pen-up travel moves**. The extra segments describe how the pen gets to its next starting point. Only the pen-down parts mark the drawing.

![Plotter paths in Files](screen:viewer-plot)

## Compare artwork

Switch between **A**, **B**, **Overlay** and **Changes only**. The bend moved in the revised file. Check which name is assigned to each side before interpreting added and removed areas. Adjust **Edge tolerance** to see how small offsets affect the result. Use **Decoded fields** or **Sources** for a different comparison.

![Compare artwork in Files](screen:viewer-compare)

## Inspect firmware memory

Select any colored range to see its target address, size and first bytes. **Fit selection** zooms to that range. Drag across the map to pan and use **Fit all** to return. A double slash marks a shortened gap between banks. **True scale** restores the full distance.

The Intel HEX and Motorola examples below contain the same calibration data. Filter for `2080` to find the second range. The record totals differ because these files encode the data differently.

![Intel HEX address map](screen:viewer-hex)

![Motorola S-record address map](screen:viewer-srec)

UF2 blocks carry target addresses. A non-flashing block contributes no bytes to the map. Files lists each target family separately when a file contains several images. Check for incomplete or unverifiable data before interpreting a match.

![UF2 block map](screen:viewer-uf2)

## Compare firmware by address

Select two firmware files and choose **Compare**. **Addresses** aligns valid single-target images by their declared locations. Select a changed range to jump to its first byte. A pair of dots means that side supplies no byte there. The values `00` and `FF` both count as present.

In this example, compare the HEX file with **Revised.uf2**. The version and a calibration value changed. Switch B to **Same data.uf2** to see identical mapped bytes in a different container. Check the entry point and target family separately. **Decoded fields** compares the descriptions, and **Sources** works in file offsets.

![Compare Intel HEX and UF2 by target address](screen:viewer-firmware-compare)

## Compare kernel builds

Select two kernels in Files and choose **Compare**. In **Build changes**, A is the starting build and B is the revision. In this example, `.text` grows by 40 bytes while `.rodata` shrinks by 56. Select **Symbols** and filter for `start_kernel` to find a function that grew by 64 bytes. Clear the filter and include address-only moves to see where `mount_root` went.

![Compare two kernel builds](screen:viewer-kernel-compare)

The largest size changes appear first. Section sizes include zero-filled memory. Symbols can overlap, so adding their sizes can count the same bytes twice. Open **Decoded fields** for the actual file size. A missing symbol table leaves that comparison unavailable.

### Find a symbol

In **Symbols**, enter a name or an exact hexadecimal address such as `0xffffffff81000060`. A separate `System.map` file gives addresses and types without lengths. Repeated names are paired in address order when comparing two maps.

![Inspect a kernel symbol map](screen:viewer-system-map)

### Inspect the early filesystem

Open **File tree** to see the two layers or choose **Sizes** and drill into the second layer. In **Bundled modules**, find `ext4.ko`. Compare two initramfs files to see which modules changed size, appeared or disappeared. Files matches module paths below the kernel version directory. **Built-in drivers** lists names recorded in the build metadata.

![Inspect a layered initramfs](screen:viewer-initramfs)

In the comparison below, the second archive adds a USB console module and the filesystem module grows by 960 bytes. Switch to **Decoded fields** to see how changing the archive layout and compression also affects the file size.

![Compare modules across two early filesystems](screen:viewer-initramfs-compare)

### Follow a boot menu

Select **Linux** to read its kernel path, module path and command line. Try **Rescue** to compare its options. These examples contain inert data and do not boot.

![Explore Limine boot entries](screen:viewer-limine)

## Read a linker map

The example has flash and RAM far apart. Select the RAM block in the upper band and choose **Fit selection**. Inspect the sections below it or filter by symbol name. The detail panel preserves the linker line. Only some tables give a size for each symbol.

![Linker regions and sections](screen:viewer-linker-map)

## Inspect peripheral registers

Select **CONTROL** and hover over a numbered bit to see its field. Click bit 0 to select **ENABLE**. Each line places the least significant bit on the right. Unassigned cells have no field declaration. The reset values and access modes come from the SVD file. Files never queries the device.

Use **Filter records** to find a name or address, then **Locate** to center it in the hierarchy. A partial view can contain unexpanded arrays or inherited definitions.

![Microcontroller registers and bit fields](screen:viewer-svd)

## Follow a device tree

Select the serial port to inspect its bus address and clock reference. The source and compiled samples describe the same board. Compare the source label with the numeric handle in the compiled tree. A bus address is relative to its parent.

![Device tree source](screen:viewer-dts)

![Flattened device tree](screen:viewer-dtb)

An include can refer to labels defined elsewhere. Files reads the current document alone. Includes, macros and overlay changes can leave a partial view.

![Device tree include fragment](screen:viewer-dtsi)

## Inspect FPGA configurations and scans

Select a range to see the stored metadata or configuration size. Check the declared part before comparing builds. These views describe the container and leave the configuration payload opaque.

![Xilinx configuration file](screen:viewer-bit)

![Altera SRAM object file](screen:viewer-sof)

In a Serial Vector Format file, the horizontal axis counts commands. Select a step to inspect the declared scan width and vector text. Long vectors show a prefix. No JTAG operations run.

![Serial Vector Format commands](screen:viewer-svf)

## Inspect a raw binary

Click the colored chart to select a byte range. The white line shows Shannon entropy in bits per byte, sampled at each window center and across the boundary between neighboring windows. A constant block measures zero. A window containing every byte value equally often measures eight. The histogram below counts each byte value across the whole file. Hover over a bar for the exact count.

A high reading alone cannot identify compression or encryption. Raw offsets start at zero because a generic binary has no declared load address. Recognized measurement captures still open in their own viewers.

![Binary entropy and byte classes](screen:viewer-binary)

## Inspect Linux configuration

In **Overview**, follow the service links and switch between groups to find ordering and activation settings. **Source** opens the saved text. The graph describes the file as opened, so reopen it to see changes after saving.

![Read a service definition](screen:viewer-systemd-service)

Read each udev rule from left to right. Select a match to see the full list of tests, including any USB identifiers. The right side shows assignments that would apply if the tests passed. Files does not probe devices or apply rules.

![Inspect device rules](screen:viewer-udev-rules)

## Explore a profile

Select a block to see its weight on that path. The flame graph uses the primary measurement. In **Hotspots**, switch from CPU time to allocated bytes in the measurement menu. **Self** counts samples that ended in a function. **Inclusive** also counts samples in its callees, counting repeated appearances in a recursive stack once.

![Inspect a pprof flame graph](screen:viewer-pprof)

Linux perf recordings can contain only addresses. Files uses recorded names and offsets when available. An address can refer to different code in another build.

![Explore a Linux perf recording](screen:viewer-perf-data)

## Compare profiling runs

Select two captures and choose **Compare**. **Hotspot changes** ranks the largest absolute differences first. Look for `decode` in this example and switch from CPU to allocation weight. A positive **B − A** means the second run recorded more. **New** and **Absent** mean a name was recorded on just one side.

Compare the same workload and capture length. Higher total CPU weight could mean a function ran more often. For traces, **Mean per event** helps distinguish a longer event from more events. Names are grouped across threads. Only matching measurements and units can be compared.

![Compare CPU and allocation hotspots](screen:viewer-profile-compare)

## Read an event timeline

Select **Decode** in the Chrome capture and examine the work that overlaps it. Nested spans overlap too, so adding their durations can exceed the length of the trace. The event count includes instant markers.

![Explore a Chrome trace](screen:viewer-chrome-trace)

Perfetto tracks can also include scheduling slices. A slice ends when the next recorded task takes the CPU.

![Explore a Perfetto trace](screen:viewer-perfetto)

Windows ETL markers keep the recording’s clock ticks. Use **Hotspots** to compare event counts. A marker alone gives no execution duration.

![Inspect Windows events](screen:viewer-etl)

## Inspect crash metadata

Find the signal or exception and check the reported address against the saved mappings. Select an address range to see its details. Files reads metadata from the dump without opening the listed modules, showing saved process memory or reconstructing stacks.

![Inspect a Linux core](screen:viewer-elf-core)

![Inspect a minidump](screen:viewer-minidump)

## Oscilloscope traces

Drag across part of the waveform to measure it. Scroll to zoom and middle-drag to pan. **Fit** shows the full interval. Select **Spectrum** to compare frequency content. Use **Add equation** for a derived trace and check the input channel units. The sample includes both volts and amperes.

![Oscilloscope traces in Files](screen:viewer-scope)

## Logic captures

Compare the clock and data lanes. Find a transition, zoom in and read the time between edges. **Transitions** lists changes. **Add decoder** lets you interpret assigned lanes as a protocol. Check the lane mapping before reading decoded values.

![Logic captures in Files](screen:viewer-logic)

## Power recordings

Use **Show** and **Hide** to compare current, voltage and range channels. Watch the visible interval when reviewing charge and energy. This example contains raw counts. A dash means a physical total is unavailable. Raw counts need calibration before they can be interpreted as amperes or volts.

![Power recordings in Files](screen:viewer-power)

## Saved analysis

The session opens a recording together with its analysis settings. Find **clock.vcd** in the source list and add an equation. On the desktop use **Save analysis** to keep the setup. Keep the original recording with it. If the source moves, use **Relink recording** to identify the matching file.

![Saved analysis in Files](screen:viewer-analysis)

## Optical fields

Switch between **Intensity**, **Log intensity** and **Phase**. Compare the center of the beam with its edge. The logarithmic display reveals the faint outer region. Check the pixel position and physical coordinates in the readout. **Copy field** preserves numerical samples while **Copy image** takes the displayed visualization. See [Optical wave lab](../optical-wave-lab-user.md).

![Optical fields in Files](screen:viewer-optical)

## Circuit simulation

Inspect the [SPICE netlist](strip:spice) before opening a simulation on the desktop. Check the selected analysis and component values, then compare the output traces. See the [solver guide](../spice_solver_evaluation-user.md) for supported cases. The web example stops at the circuit preview.

![SPICE circuit file strip](strip:spice)
