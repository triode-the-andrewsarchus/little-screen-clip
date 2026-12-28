# Radio

Open **Radio** with **F15** or find **Antenna coverage** or **HackRF** with **Ctrl+K**. You can plan a link without connecting a receiver.

## Antenna coverage

1. Find a place with **Ctrl+F**, then choose **Use center**. For a precise site, edit the coordinates or switch on **Place on map** and click the Earth.
2. Open **Terrain assets…** or **Assets & Licenses…** to install local elevation tiles. Turn off **Use terrain** for a smooth Earth comparison.
3. Set the frequency in MHz, both antenna heights above local ground and the search radius. The preset buttons change only frequency. For example, to compare 146 and 915 MHz on the same route, leave the remaining settings unchanged.
4. Enter transmitter power in dBm and antenna gains in dBi. **Path extras** includes losses such as cables. **Sensitivity** is the minimum signal for your receiver and mode. **Fade reserve** sets aside additional margin for fading.
5. Choose **Calculate coverage** to simulate reception across a 1–200 km radius. A receiver marker is optional. Use **Fit site** to return after panning. Change a setting and calculate again to refresh the map.

The progress bar tracks completed bearings and then map coloring. **Cancel sweep** stays above the settings as you scroll. It stops the calculation without displaying a partial result. You can change the settings and start again. For a faster first look at a large area, turn off **Fine sampling**.

Blue falls below the requested margin. Orange is just above it. Yellow and green have at least 10 and 20 dB to spare, respectively. Transparent gaps within the disk have no complete terrain profile. The coverage percentage excludes these gaps. For a directional antenna, set the horizontal half-power **Beamwidth** below 360° and enter **Azimuth** clockwise from true north.

### Check a point-to-point link

Click the map with **Place on map** off, or choose **Add receiver** under **Point-to-point link** and enter its latitude and longitude. **Fit link** frames both ends. **Remove RX** clears the receiver while keeping the coverage map.

The direct link updates automatically, even while a coverage sweep is running. You can check a path between 1 m and 200 km without calculating a coverage map. The receiver can be outside the colored disk. Its position stays fixed when you move the transmitter. The model uses the exact receiver coordinates, so a direct estimate near a ridge can differ from the closest colored cell.

Set **TX height** and **RX height** above the ground at each end. Scroll to **Link budget** to set **TX power**, **TX gain**, **RX gain**, losses, receiver sensitivity and reserve. Both ends use the selected frequency. Read the estimated dBm and margin above the profile. A negative margin means the signal falls short of your requirement. The straight line joins the antenna tips. The terrain trace includes Earth curvature. Long paths beyond the horizon are particularly uncertain.

The example puts a synthetic ridge east of a transmitter at 20.5° N, 0.5° E. The initial receiver is behind the ridge. Click west of the transmitter and compare the margin. Try raising the transmitter. The example runs in isolation and may use the CPU.

![Antenna coverage over a sample ridge](screen:tool-antenna-coverage)

### Reading an estimate

For the coverage disk, **Fine sampling** traces 2,048 bearings at intervals of up to 30 m along each radial. The quicker setting uses 512 bearings and up to 90 m. At 200 km, neighboring rays are about 614 m apart in fine mode and 2.45 km apart in quick mode. The terrain source can be coarser than the sampling interval. Narrow obstacles between rays may be missed.

The simulation estimates free-space loss and diffraction over terrain with standard atmospheric bending. Buildings, foliage, reflections, interference, weather, antenna tilt and local ground properties are outside the model. Confirm important links with measurements. The plotted receiver power is in dBm. HackRF digital levels in dBFS require calibration before comparison.

## HackRF

The panel is a receive-only radio. Select the input, tune the center frequency and inspect the spectrum. The waterfall preserves earlier sweeps so a sustained signal and a short burst leave different traces.

![HackRF in the Radio section](screen:tool-hackrf)
