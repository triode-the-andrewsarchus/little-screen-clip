# Difference equations

Open **Calculators → Difference equations**. The starting system is a coupled oscillator. Drag **k** to change the frequency, or choose one of 12 systems from **Presets**. Edits update the plot automatically.

![Difference equations in the workbench](assets/difference-equations.png)

## Explore a system

- **Signals** shows each variable on the same timeline. Scroll to zoom, right-drag to pan and double-click to fit. Drag across the plot to select an interval. Drag the first point to change its initial value. Alt-drag a sample to try to reach a target value by changing the sweep parameter.
- **Find** highlights intervals that satisfy an expression such as `a[n+1] > a[n]`. Click the match count to cycle through regions. **Pin** preserves a reference trace while you edit. **Family** overlays seven runs across the sweep range in stacked view.
- **Measurements** covers the selection or the entire run. Choose a value to sweep that measurement.
- **Phase & spectrum** shows phase portraits, return maps and frequency spectra.
- **Sweep** plots a measurement, an attractor diagram or a two-parameter heatmap. Drag in the plot to change the parameters. The heatmap needs two distinct parameters.

## Write a recurrence

Try the Logistic Map preset. The equation `x[n+1] = r * x[n] * (1 - x[n])` uses an initial value and an adjustable parameter `r`. Open an equation’s **…** menu to drag constants or promote one to a parameter. Choose **Range** to change a parameter’s minimum, maximum or step. Use `x[n-1]` for a delay and `cond(test, yes, no)` for branching. Equations can reference other variables at the same step if those dependencies are acyclic. Display limits only affect the graph.

**Filter designer** builds a system from a filter and stimulus. **Export** copies CSV or generated C, Rust or Python to the clipboard. **Project JSON** copies or loads the standalone calculator’s document format. Workbench edits live in the current popup session. Use 10–16,384 samples. Imported projects support up to 128 equations, 128 parameters and 512 sweep steps.
