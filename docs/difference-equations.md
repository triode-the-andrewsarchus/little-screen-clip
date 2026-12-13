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

The toolbar switches between four views in the same workspace. Select **Equations** to return to the editor and plots.

- **Filter designer** builds a system from a filter and stimulus. **Live link to equations** updates the equations as you edit. Turn it off to experiment before choosing **Apply to equations** or **Apply and export**.
- **Export** copies CSV or generated C, Rust or Python to the clipboard.
- **Project JSON** copies or loads the standalone calculator’s document format. You can switch views without losing a draft. **Discard edits** restores the current equations as JSON.

![Inline filter designer](assets/difference-filter.png)

Workbench edits live in the current popup session. Use 10–16,384 samples. Imported projects support up to 128 equations, 128 parameters and 512 sweep steps.


## Reading the filter designer

Click or drag on the magnitude chart to tune the cutoff. The orange guide marks the frequency setting. Resonance and cascaded stages can move the −3 dB point away from that guide. You can also drag in the biquad pole diagram to tune its final stage.

The Chamberlin chart shows the lowpass output. The equations expose the highpass and bandpass states too. The transistor ladder chart linearizes the feedback loop at zero input and includes drive. For other designs with distortion enabled, the plot and stability indicator describe the clean reference. A nonlinear system can produce harmonics that depend on the input level.

To see those harmonics, choose a stimulus, apply the design, then open **Phase & spectrum → Spectrum (FFT)**. The filter output is selected automatically. Compare the output with the input variable `x`. The FFT measures the selected signal, so its level depends on the stimulus.
