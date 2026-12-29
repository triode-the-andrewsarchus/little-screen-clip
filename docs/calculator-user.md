# Standard calculator

Press **F4** and select **Standard**. Type in the bottom input and press Enter. Up and Down recall previous inputs. Open **Syntax** beside Calculate to read or copy commands without replacing the current input. Select a row to copy its answer, edit the expression or open **Use result** for follow-up commands. When the engines agree, the tape shows one answer. Expand **Engine results** when you need the individual formats.

| Try | Purpose |
|---|---|
| `A = 12` then `A^2` | Assign and reuse a value |
| `factor x^4 - 1` | Factor a polynomial |
| `diff sin(x^2) wrt x` | Differentiate |
| `integral sin(x)/x, x=-1..1` | See a known disagreement with Sage 10.10 |
| `plot sin(x)` | Plot one full period on the default interval −π to π |
| `plot 10^x x=-2..2` | Set an explicit interval and try a logarithmic Y axis |
| `det [1 2; 3 4]` | Compute a determinant |
| `10 km to mi` | Convert units with Sage |

Simple expressions preview an approximate result while typing. Try `sin(30°)` for degrees or `sin(pi/6)` for radians. Use `ans` for the latest reusable result.

**Auto** detects LaTeX commands and math delimiters. Switch to **LaTeX** or **Plain** to choose the parser explicitly. Try `\frac{1}{2} + \sqrt[3]{-8}` or `plot \sum_{k=1}^3 k t`. Write products as `x\,y` or `x \cdot y` to keep adjacent letters unambiguous. Use `x` or `t` for differentiation. The constants `i` and `e` can serve as local sum indices. For negative numbers, an odd root such as `\sqrt[3]{-8}` gives the real root. Even roots and fractional powers can have complex values that the real preview omits.

**Tools** opens an inline panel. **Number format** sets decimal places, significant figures, scientific or engineering notation for approximations. **Constants** inserts a numeric value into your expression. Units shown are descriptive. In **Complex plane**, enter pairs like `1,2 ; -3,4` or choose polynomial roots and enter coefficients such as `1 0 1`. Apply a transform such as `z^2`, `conj(z)` or `exp(i*pi/4)*z` to the points.

The live tape is local to this popup. **Tools → History** searches the tape or optionally remembers up to 256 inputs and result summaries in `calculator-history.json` in your user configuration directory. Choosing a row restores its input for editing. Opening history never reruns calculations. Clear tape leaves saved history alone. Erase saved history or disable saving to remove archived entries.

Use `#1` for the first calculation. Up to 20 recent reusable expressions are available. References replay the math against each engine, with variable bindings expanded when the row is submitted. The calculator withholds flagged results from reuse. Clear tape also stops workers and clears assignments.

The tape shows decimal approximations alongside exact values when available, including lists and solution sets. Use **Copy** for raw engine text, **Copy LaTeX** for the engine’s TeX source when available and **Copy ≈** for a decimal. One-variable real solution sets are compared independently of the order in which the engines return their roots.

Hold Ctrl or Command and scroll over a graph to zoom at the pointer. Drag to pan and double-click to restore the bounds. Scroll without a modifier to move through the tape. The gear menu controls X and Y scales independently. Linear is the default. Logarithmic and exponential scales use base 10. Logarithmic axes omit nonpositive values. When a logarithmic X axis would start at or below zero, the initial view shows three decades ending at the upper bound.

Move the pointer within 18 screen points horizontally of a local minimum, maximum or zero crossing to snap the crosshair to it.

## Interactive plots

Try `plot a*sin(b*x)`. Unassigned parameters start at 1. Each curve has its own sliders. Choose **Measure** and click twice to see the change in X and Y, secant slope and estimated signed integral for each curve. A third click starts a new interval. Unresolved estimates can indicate a discontinuity or insufficient sampling.

## Combining curves

Start with `plot sin(x)`, then enter `onplot cos(x)` and `onplot 0.5*sin(2*x)`. Each new row keeps every curve from the most recent plot, even if you entered other calculations in between. Colors identify each function in the legend and on the graph.

Use `onplot #1, x/3` to start a different combination from the plot in row 1. Selecting a plot and clicking **Add curve** fills in the row number. The original plot stays available, and the new plot inherits its interval and axis scales.

Neutral dots mark intersections between curves. Move the pointer within 18 screen points of one to snap to it and read its coordinates. The plot checks every pair of curves again after panning, zooming or changing scales. Crossings closer together than the sample spacing can be missed.

## Reading results

Yellow flags a conflict, warning or failed sample check. A two-to-one split names the matching engines. Red means three pairwise disagreements. Errors, missing engines and inconclusive results abstain. Unmatched symbolic forms without enough comparable values remain visible for inspection.

Checks run automatically. Hover over a mismatch or inconclusive warning beside an answer to see the method used. Successful checks stay quiet. For example, `integral sin(x)/x, x=-1..1` triggers the mismatch shown above with Sage 10.10.

Comparison uses text equality, numeric agreement (absolute tolerance 1e-10 plus relative tolerance 1e-8), or matching finite samples in one variable. For supported solve results, the calculator substitutes real roots back into the equation. This checks candidates and cannot establish completeness. Sample checks compare slopes for first derivatives and antiderivatives, and two Simpson estimates for supported finite integrals. These heuristics can miss narrow peaks, singularities and domain restrictions. Agreement never proves correctness.
