# Difference equations

Press **F4** and select **Difference equations**. The starting system is a coupled oscillator. Drag **k** to change the frequency, or choose one of 12 systems from **Presets**. Edits update the plot automatically.

![Difference equations in the workbench](assets/difference-equations.png)

## Explore a system

- **Signals** shows each variable on the same timeline. Scroll to zoom, right-drag to pan and double-click to fit. Drag across the plot to select an interval. In stacked view, drag the first point to change its initial value. Alt-drag a sample to try to reach a target value by changing the sweep parameter.
- **Find** highlights intervals that satisfy an expression such as `a[n+1] > a[n]`. Click the match count to cycle through regions. **Pin** preserves a reference trace while you edit. **Family** overlays seven runs across the sweep range in stacked view.
- **Measurements** covers the selection or the entire run. Choose a value to sweep that measurement.
- **Phase & spectrum** uses equal horizontal and vertical units for phase portraits. The direction field and pink return curve show one update from the initial values of the other variables. The spectrum uses a periodic Hann window over the last 2,048 samples of the selected interval, or the entire interval if shorter. It subtracts the window mean and reports frequency in cycles per step.
- **Sweep** plots a measurement, an attractor diagram or a two-parameter heatmap. Drag in the plot to change the parameters. The heatmap needs two distinct parameters. Hover a cell to inspect the simulated values. If extreme values compress the middle half of the data, the map labels its colors as percentiles. Missing measurements leave gaps.

## Write a recurrence

Long equations wrap automatically without changing the formula. Try the Logistic Map preset. The equation `x[n+1] = r * x[n] * (1 - x[n])` uses an initial value and an adjustable parameter `r`. Open an equation’s **…** menu to drag constants or promote one to a parameter. Choose **Range** to change a parameter’s minimum, maximum or step. Use `x[n-1]` for a delay and `cond(test, yes, no)` for branching. Equations can reference other variables at the same step if those dependencies are acyclic. Display limits only affect the graph.

## Switch views

The toolbar switches between five views in the same workspace. Select **Equations** to return to the editor and plots.

- **Filter designer** builds a system from a filter and stimulus. **Live link to equations** updates the equations as you edit. Turn it off to experiment before choosing **Apply to equations** or **Apply and export**.
- **Signal lab** auditions and measures the selected output.
- **Export** copies CSV or generated C, Rust or Python to the clipboard.
- **Project JSON** copies or loads the standalone calculator’s document format. You can switch views without losing a draft. **Discard edits** restores the current equations as JSON.

![Inline filter designer](assets/difference-filter.png)

Use **Project JSON → Open file** or **Save file** with an absolute path. Files include the sample rate and time-axis preference. Only the opened or saved file may be replaced, and external edits are checked before saving. Loaded WAV samples and playback state stay in memory.

Use **Seconds / Hz** to switch the signal timeline and spectrum to physical units. Filter designs use the project rate and enable timed axes on application.

## Signal lab

Choose the waveform with **Output**. **Analyze from** sets where pole and zero analysis begins. In fixed-point mode, choosing an independent time-driven `x` as the source preserves its full precision when measuring another output. **Send WAV to** and **Send tone to** choose which equation the external signal replaces. Double-click the sample rate to restore the playback device’s rate. If the device is unavailable, the existing rate stays in place.

In **Waveform**, choose the source. **Play output** uses a short fade and a peak limit of 0.25. Signals shorter than a quarter second repeat for about one second. Under **WAV files**, load an input to replace the selected source in the lab or save the output as a new mono float WAV at its original computed level. WAV import mixes channels to mono and accepts up to 262,144 frames, 16 MiB and 4,194,304 total simulated state samples. Use **Equations** to restore the original stimulus.

**Simulate fixed point** compares a signed fixed-point run with the floating reference. Select word and fractional bits, saturation or wrapping, and rounding or truncation. The run quantizes scalar intermediate results at the selected width. The overflow count covers all equations. This models finite precision using floating-point operations and does not emulate a specific DSP instruction set.

**Measure response** in the filter designer applies the model and opens **Tone sweep**. For each test frequency the lab drives the selected input with a sine, skips 2,048 samples and analyzes 1,024 samples with an FFT. Click the response plot or enter a frequency in **Inspect** to select the nearest FFT bin. On the harmonics plot, **Inspect** sets the fundamental. The sweep uses its own sine stimulus regardless of the waveform source. Phase uses the fundamental. Group delay estimates the negative phase slope in samples. THD uses in-band harmonics below Nyquist. A very slow transient, phase changes over half a turn between bins or aliasing can bias these estimates.

![Measured sweep of a biquad](assets/difference-response.png)

Linear single-input recurrences and cascades show poles, zeros and the radial margin to the unit circle. These describe the floating linear equations. Coupled feedback, nonlinearity and delays beyond 64 steps are outside this analysis. Autonomous scalar first-order maps show a finite-time Lyapunov estimate in natural logarithms per step, using the last 80% of the run.

## Limits

Workbench edits live in the current popup session. Use 10–16,384 samples. Imported projects support up to 128 equations, 128 parameters and 512 sweep steps.


## Reading the filter designer

Click or drag on the magnitude chart to tune the cutoff. The orange guide marks the frequency setting. Resonance and cascaded stages can move the −3 dB point away from that guide. You can also drag in the biquad pole diagram to tune its final stage.

The Chamberlin chart shows the lowpass output. The equations expose the highpass and bandpass states too. The transistor ladder chart linearizes the feedback loop at zero input and includes drive. For other designs with distortion enabled, the plot and stability indicator describe the clean reference. A nonlinear system can produce harmonics that depend on the input level.

To see those harmonics, choose a stimulus, apply the design, then open **Phase & spectrum → Spectrum (FFT)**. The filter output is selected automatically. Compare the output with the input variable `x`. The FFT measures the selected signal, so its level depends on the stimulus.
