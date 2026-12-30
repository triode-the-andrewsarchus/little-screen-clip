# Standard calculator

Press **F4**, choose **Standard**, type in the bottom field and press **Enter**. The preview shows how the calculator reads your expression and, when possible, an approximate value. **Syntax** lets you select and copy examples without replacing your input.

## Try a calculation

| Enter | Result |
|---|---|
| `sin(30°)` or `sin(pi/6)` | `1/2`. Angles without a unit use radians in trigonometric functions. |
| `100/2 + 10%` | `55`. The increase applies to the whole quotient. |
| `sqrt(100) + 10%` | `11`. A percentage on its own, such as `20%`, means `0.2`. |
| `1/2 kg to g` | `500 g` |
| `det [1 2; 3 4]` | `-2` |
| `median([1,3,2])` | `2` |
| `binomcdf(1,4,0.5)` | `0.3125`, the probability of at most one success in four trials |
| `binompdf(0,1,1-10^-20)` | `1/100000000000000000000`, the probability of no successes in this trial |
| `comb(6,2)` | `15` unordered pairs |
| `0xFF & 0x0F` | `15`, the bitwise AND of two integers |
| `-5 >> 1` | `-3`, an arithmetic right shift |

For binomial and Poisson distributions, `pdf` asks for the probability of an exact integer count. `cdf` includes all counts at or below the cutoff. Binomial trial counts must be nonnegative integers. The cumulative functions report a range error if a positive probability is too small to display numerically.

Start a fresh tape with **Clear tape**. Enter each of the following on a separate row.

1. `2 m to cm` gives `200 cm`.
2. `ans + 1 m` adds to the latest reusable quantity and gives `3 m`.
3. `#1 + 10 cm` uses the first row again and gives `2.1 m`.

The tape keeps up to 20 recent reusable expressions. It expands assignments when you submit a row. References retain the units, even when you chose a different display unit. Flagged answers are withheld from reuse. Select a row to **Edit**, open **Use result** or copy **Exact**, **LaTeX** or **Decimal** text when available. The arrow keys **Up** and **Down** recall inputs.

## Functions and equations

Enter `length = 2 m`, then `length + 30 cm` for `2.3 m`. A definition such as `f(x) = x^2 + 1` lets you evaluate `f(3)` or `f'(3)`. To replace the definition explicitly, use `f(x) := x + 1`. A parameter belongs to its function. For example, `d(t) = 3 m/s*t` followed by `d(10 s)` gives `30 m`. The `t` in the formula refers to the argument.

| Try | Purpose |
|---|---|
| `x^2 + y where x = 3, y = 4` | Use values for just this row. The answer is `13`. |
| `x^2 = 4 where x > 0` | Keep the positive real root, `2`. |
| `10*J/(196x^2) = 4*kW/s where x > 0` | Solve for a time. Re-enter the answer `25/7 ms` as `25/7 ms to s` to get `1/280 s`. |
| `factor x^4 - 1` | Factor a polynomial. |
| `diff sin(x^2) wrt x` | Differentiate. Use `sin'(0)` to evaluate a derivative at a point. |
| `integral sin(x), x=0..pi` | Integrate over an interval. |
| `dsolve(y'' + y = 0, y(0)=1, y'(0)=0)` | Solve an initial value problem with Sage or Giac. |

For a dimensional or constrained solve with one checked rational root, **Use result**, `ans` and the row number reuse that root with its units. After the time example, `ans + 1 ms` gives `32/7 ms`. If there are several roots, no roots or only an approximation, this kind of solve stays out of the reusable entries.

A `where` inequality must refer to the variable being solved for. The calculator filters real roots it can check. A result with complex or unresolved roots can be inconclusive. For a differential equation, specify each initial value once. Sage expects the function value followed by consecutive derivatives at the same point, or two function values at distinct points.

## Units and output formats

Use `to` to convert the whole expression, as in `(5 ft + 2 in) to cm`. The calculator checks dimensions before asking the available engines to evaluate the math. If you want a quantity in a denominator, group it explicitly, as in `25/(7 ms)`.

A power on a unit applies to that unit alone. Both `2 m^2` and `2 m^(2)` mean two square metres. Use `(2 m)^2` to square the whole length and get four square metres. You can re-enter results such as `2 m^(1/2)` and `2 1/(m*s)`. Conversion targets and custom definitions use integer powers from −12 to 12.

| Try | What to look for |
|---|---|
| `1.75 h to mixed` | `1 h 45 min` |
| `3.5 kg to frac` | `7/2 kg` |
| `20 degC to degF` | `68 °F` |
| `pi rad to dms` | `180° 0′ 0″`. This format treats a bare number as decimal degrees. |
| `1024 B to b` or `1024 B to d` | `1 KiB` or `1.024 kB`. With a duration, `24 h to d` gives `1 d`. |
| `m_e * c^2 to MeV` | The electron rest energy, about `0.511 MeV` |
| `255 to hex` or `360 to factors` | `0xFF` or `2^3 * 3^2 * 5` |

For integer calculations, use `0x`, `0b` or `0o` for hexadecimal, binary or octal literals. The plain input accepts `&`, `|`, `~`, `<<`, `>>` and `bitxor(a,b)`. Shift counts range from 0 to 4096. Base conversions such as `to bin` require an integer without units. You can also format a single checked integer solution. For example, `x^2=4 where x>0 to hex` gives `0x2`. A fraction or a set of several roots cannot be converted to an integer base.

Check the preview if a short name has several meanings. For example, `pt` means a typographic point, `pint` is a volume, `pc` means parsec, `rad` means radian and `1 G` is one gauss. Names you assign can hide units or constants. If you set `m = 3`, use **Clear tape** to restore the usual reading of `10 m`. **Tools → Constants** inserts a numeric value. For dimensional calculations use the symbols in the expression, as in `h * c / (532 nm) to eV`.

In **Tools → Units**, enter `smoot` for the symbol, a name and `67 * in` for the definition. Choose **Add unit**, then try `1 smoot to cm`. Select **SI** or **IEC** to allow prefixes. Built-in names and their recognized prefixed forms, such as `m` and `cm`, are reserved. A saved definition that conflicts with one is skipped with a warning. Select the × beside a custom unit to remove it.

## Dates and times

In **Plain** or **Auto**, enter `today`, `now` or a calendar expression. **Tools → Number format** selects ISO (`YYYY-MM-DD`), US (`MM/DD/YYYY`) or European (`DD/MM/YYYY`) dates. With ISO selected, `2027-01-01 - 2026-12-29` gives `3 days`. Spaces around the hyphens in `2026 - 12 - 29` make this ordinary subtraction.

Add whole years, months, weeks or days to keep the local clock time. Add hours, minutes or seconds to measure elapsed time. For example, in Chicago, `2026-03-07 12:00 + 1 day` ends at noon and `2026-03-07 12:00 + 24 hours` ends at 13:00 because the clocks move forward.

The calculator uses the local offset on the date you entered. Specify an offset for a skipped or repeated clock time. For example, `2026-07-01 12:00 -05:00 to UTC` gives `17:00 UTC`. An explicit offset stays fixed during arithmetic. Calendar rows are calculated offline without the algebra engines.

## LaTeX input

**Auto** detects LaTeX commands and math delimiters. Switch to **LaTeX** or **Plain** to choose explicitly. Try `\frac{25}{7}\,\mathrm{ms} \to s`, `\sum_{i=1}^5 i^2` or `plot \sum_{k=1}^3 k t`. Write products as `x\,y` or `x \cdot y` to keep adjacent letters unambiguous. Use `x` or `t` for differentiation. The constants `i` and `e` can serve as local sum indices.

An odd root such as `\sqrt[3]{-8}` gives the real root. Even roots and fractional powers can have complex values that the real preview omits. In **Tools → Complex plane**, enter pairs like `1,2 ; -3,4` or choose polynomial roots and enter coefficients such as `1 0 1`. Apply a transform such as `z^2`, `conj(z)` or `exp(i*pi/4)*z` to the points.

## Interactive plots

| Enter | What you can change |
|---|---|
| `plot a*sin(b*x)` | Move the sliders for `a` and `b`. Unassigned parameters start at 1. |
| `plot 10^x, x=-2..2` | Set an explicit horizontal interval and try a logarithmic Y axis. |
| `plot (cos(t), sin(t)), t=0..pi` | Trace a parametric semicircle. |
| `plot polar 1, theta=0..pi` | Draw the same semicircle in polar coordinates. `plot r = 1 + cos(theta)` also uses polar coordinates. |
| `plot3d sin(x)*cos(y)` | Drag to orbit, scroll to zoom and choose **Reset view** to return to the starting view. |
| `plot z = a*(x^2-y^2), y=-2..2` | Adjust `a`. Each surface axis defaults to `-pi..pi` unless you name its range. |

A Cartesian plot starts at `-pi..pi`. Parametric and polar curves default to `0..2*pi`. Give a curve its own variable with a range such as `u=0..1`. This variable is local to the formula, even if a previous row assigned it a value.

On a 2D plot, drag to pan and double-click to restore the bounds. Hold Ctrl or Command and scroll to zoom at the pointer. Scroll without a modifier to move through the tape. The gear menu controls X and Y scales. Logarithmic and exponential scales use base 10. A logarithmic axis omits nonpositive values. When a logarithmic X axis would start at or below zero, the initial view shows three decades ending at the upper bound.

For Cartesian curves, move the pointer within 18 screen points horizontally of a minimum, maximum or zero crossing to snap to it. Choose **Measure** and click twice to see changes in X and Y, the secant slope and the estimated signed integral. A third click starts a new interval. A gap or an unresolved estimate can indicate a discontinuity or insufficient sampling.

## Combining curves

Select a 2D plot and choose **Add curve** to fill in its row number. Start with `plot sin(x)` and enter `onplot cos(x)` to make a new row with both curves. Use `onplot #1, x/3` to start a different combination from the graph in row 1. The original stays available.

Use the same kind of curve and variable as the selected plot. After `plot polar 1, theta=0..pi`, enter `onplot polar 2` to draw a second semicircle. After `plot (cos(u),sin(u)), u=0..1`, try `onplot (u,u)`. An added curve inherits the selected plot’s interval and axis scales. To change the interval, start a new plot. Surfaces are separate plots.

Neutral dots mark intersections between Cartesian curves. Move the pointer within 18 screen points of a dot to read the coordinates. The plot checks every pair again after panning, zooming or changing scales. Crossings closer together than the sample spacing can be missed.

## Reading results

The calculator compares answers from Woxi and, when installed, Sage and Giac. It shows a single answer when the engines agree. Expand **Engine results** when available to compare formats or see why a worker could not answer. Yellow marks a warning, disagreement or failed sample check. A two-to-one split names the matching engines. Red indicates three pairwise disagreements. Missing workers, errors and inconclusive answers abstain.

Use `N(pi, 50)` to request 50 significant digits. Try `N(pi, 4)` for `3.142` or `N(1.234567e-400, 6)` for `1.23457e-400`. For a real number exactly halfway between two rounded values, `N` rounds away from zero. For example, `N(-2.675, 3)` gives `-2.68`. **Tools → Number format** sets the default precision of `N(…)` and separately controls decimal places, significant figures and scientific or engineering notation for approximations. The displayed digits depend on the engine and the precision of the input.

Checks run automatically. Hover over a mismatch or inconclusive warning to see the method. For example, `integral sin(x)/x, x=-1..1` can produce a mismatch with Sage 10.10. The calculator compares text, numerical values and, for supported functions, samples. For a list of real roots, it checks candidates in the original equation. This cannot establish completeness. Sample checks can miss narrow peaks, singularities and domain restrictions. Agreement is useful evidence, but all engines share the same interpretation of the input.

## Keeping calculations

The live tape belongs to this popup. **Clear tape** stops workers and clears assignments. **Tools → History** searches the tape and can remember up to 256 inputs and result summaries in `calculator-history.json` in your user configuration directory. Choosing a row restores its input for editing. Opening history never reruns calculations. Erase saved history or disable saving to remove archived entries. Clearing the tape leaves saved history alone.
