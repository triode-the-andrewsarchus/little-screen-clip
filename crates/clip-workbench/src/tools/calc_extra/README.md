# Workbench calculators

Electronics, Uncertainty, Programmer and Geometry run in Rust. Herbie is optional and runs locally on demand. The workbench sends generated FPCore to the process over stdin. It does not start a web server or execute user-supplied Racket code.

## Herbie setup

Install [Racket and Herbie](https://herbie.uwplse.org/doc/2.3/installing.html) and put `herbie` or `racket` on PATH. An isolated installation under `~/.local/share/little-screen-clip/herbie/racket/bin/herbie` is also recognized. With an existing Racket installation use the following command.

```sh
raco pkg install --auto --no-docs herbie
```

The test environment used Racket 9.2 Minimal for x86-64 Linux and Herbie 2.3 with its dependencies, about 942 MiB installed. Herbie 2.3 declares MIT in its package metadata. No runtime is redistributed.

The backend runs [improve](https://herbie.uwplse.org/doc/2.3/options.html) with one worker, a fixed seed and a 30-second optimizer budget. All variables share the numeric bounds. The infix display is for reading. Expand FPCore to copy the original and proposed programs, including precision and preconditions. Check the rewritten program at extrema, discontinuities and exceptional inputs before adopting it. The result is a sampled heuristic.

## Interpretation and limits

- **Electronics** accepts SI prefixes. In printed code mode, a three-digit value has two significant digits and a power of ten. Read the base unit according to the part. A three-digit marking can be ambiguous across resistors, capacitors and inductors. EIA-96 results are shown separately. Use the formula wheel to choose the known quantities, type values directly on the divider or drag the response probe. The circuits use nominal parts. The LED page uses approximate forward curves for six colors at 25 °C between 1 and 20 mA or a custom forward voltage. See the [circuit walkthrough and component sources](../../../../../docs/workbench-instruments-user.md#electronics).
- **Uncertainty** follows the [Unsure](https://filiph.github.io/unsure/) convention. Each occurrence of `a~b` draws an independent normal sample with mean `(a+b)/2` and standard deviation `(b-a)/4`. Bounds therefore allow outliers. The syntax guide below the histogram remains visible while editing. 100,000 trials produce empirical central intervals. The plot omits the lowest and highest 0.1% for readability. Summary statistics and threshold probabilities use every finite result. Nonfinite results are counted separately. Drag a threshold across the histogram to compare the two tails. Double-click the chart to reset it to the median. Heavy tails can make the mean and deviation unstable.
- **Programmer** uses exact integers. Factorization uses deterministic Miller–Rabin witnesses for 64-bit integers and a bounded Pollard rho search. A failed search is reported explicitly. Combinatorics supports populations up to 5,000. For populations of up to 100, drag across the dots to choose the selection size.
- **Geometry** supports vertex and coordinate edits, grid snapping, pan, zoom, fit, undo and redo. The regular polygon and circle use a center and a point on the rim. Split or remove vertices of a free polygon to change its outline. Lengths are in world units and areas in square units. Crossed and degenerate outlines have no reported interior area.

Run the optional local integration check using `cargo test -p clip-workbench --lib tools::calc_extra::herbie::tests::local_backend -- --ignored --nocapture`.
