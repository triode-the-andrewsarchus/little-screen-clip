# Standard calculator

## Engines

The default workspace build includes Workbench and Woxi 0.5.0. For a targeted release build run

```sh
cargo build --locked --release -p clip-workbench -p clip-calc-engines
```

Keep `clip-woxi` and the optional `clip-giac` beside `clip-workbench`. Giac needs the native library and development headers, plus the [giacrs](https://crates.io/crates/giacrs) feature.

```sh
cargo build --locked --release -p clip-calc-engines --features giacrs --bin clip-giac
```

Sage is optional. Set `CLIP_SAGE_PYTHON` to the interpreter path to try first. The worker also checks `python3`, the active Conda prefix and common local Sage environments. It launches the actual interpreter with `-I -u` and requests a readiness line after imports. The same process handles subsequent calculations.

Each engine has a thread, an eight-entry queue and a persistent child. The 12-second deadline for a dequeued request covers discovery, startup and the exchange. A caller can cancel during startup. The worker owns the process group, limits the address space to 4 GiB and caps a reply at 256 KiB. On timeout, cancellation or a transport failure it retires the session and reaps the child. Clearing the tape drops the workers.

## From input to tape

The [user guide](calculator-user.md) gives runnable examples. The implementation lives in `crates/clip-workbench/src/tools/calculator.rs` and its sibling directory. The Rust worker adapters live in `crates/clip-calc-engines`.

- Plain input and LaTeX have separate parsers. Preview and submission share scope resolution and input preparation. The Casette compiler handles friendly plain commands. Workers accept structured expressions and translate only supported operations.
- `Expr::binder` identifies the local variable in a sum, integral, limit or other scoped expression. Only the body sees that binding. Bounds and derivative orders see the enclosing environment. Simultaneous substitution renames a conflicting local variable before insertion. Expansion counts the full replacement tree, with limits of 512 nodes and depth 36.
- `Input::expr` carries the math for the workers. For dimensional inputs, `units.rs` checks compatibility and removes the units before dispatch. `quantity_source` preserves the resolved quantity for assignments and tape references. `unit_output` describes how to display it. Test reuse separately from the rendered answer.
- Unit powers and affine weights use reduced signed fractions. Runtime expressions, equations and custom definitions propagate errors when a numerator, denominator or scale exponent is out of range. A failed operation must never default to the zero exponent, which would erase a dimension.
- `Answer::finish` prepares numeric values and real roots, applies constraints, checks the result and formats it for display. For constrained or dimensional solves, the tape can reuse a single checked rational root from `solution_source` in base units. Empty solution sets skip unit and number formatting. A worker that cannot check a real-root constraint returns an error. The comparison ignores flagged answers. For scalar decimal answers the comparator aligns integer coefficients and exponents without converting to `f64`. It accepts one unit in the last shared place when both have at least 16 significant digits and otherwise uses a relative tolerance of `1e-8`. Zero only matches zero. Sample and root comparisons also allow an absolute tolerance of `1e-10`.
- Explicit precision requests send decimal inputs as exact ratios. Sage rounds ordinary rational results by decimal division and evaluates other real results with guard digits. Giac and Woxi evaluate with at least 24 guard digits and account for long integer literals up to 1,024 digits. Both Rust adapters use `precision_output` to round the decimal coefficient, with exact ties going away from zero. Check expected values independently because these adapters share display code. Keep the exponent separate so the text of a nonzero result survives machine underflow.
- The calculator and the bit inspector share a bounded decimal parser. Before evaluating bitwise operands or discrete counts, `builtins.rs` checks rational constants with bounded arithmetic so a nearby fraction cannot become an integer by rounding. The binomial functions preserve the complement of a probability close to one. Cumulative sums switch to logarithms if the initial mass underflows.
- The calculator evaluates some functions locally, including numeric distribution sums. All workers can therefore agree on a mistake in an input rewrite. Test the expected magnitude, dimension and retained expression as well as the vote. Include relative error checks for small nonzero probabilities.
- `datetime.rs` handles plain calendar expressions locally. Checked arithmetic preserves wall time for calendar operations and elapsed time for sub-day durations. Tests inject a time zone to cover daylight transitions without changing the host clock.

## Plot lifecycle

Some Wayland wheels send the entire first delta with the start of a gesture. In 2D, `clip_ui::ui_ext::wheel_start_delta` supplements egui_plot’s normal zoom handling for Ctrl or Command. In 3D, `wheel_delta_including_start` supplies the whole gesture. Consume smoothed vertical movement over a surface so the surrounding tape stays still.

Cartesian, parametric and polar plots support overlays. Resolve the target row before preparing a new curve. Bind the existing domain variable in the formula and evaluate range endpoints against the surrounding scope. The target graph keeps its previous curves and bounds. A surface takes independent `x` and `y` ranges and has no overlay action.

`plot/surface3d.rs` queues the first sample and all subsequent samples as bounded background jobs. Each job owns a parameter snapshot, checks cancellation between rows and has a six-second timeout. Sliders request a 29×29 grid during a drag and a 45×45 grid once settled. Dropping a superseded task prevents its result from replacing the current mesh. The UI requests repaints while a task is pending. Orbit and zoom reproject the cached mesh. `plot/surface3d/projection.rs` fits the bounding box, orders triangles by depth and skips invalid samples.

## Verification

Run the ordinary tests without requiring Sage, Giac or installed helper binaries.

```sh
cargo test --locked -p clip-calc-engines
cargo test --locked -p clip-workbench --lib tools::calculator::
```

Run the live suite separately on a machine with Sage and the Giac headers and library. Use the same Cargo target directory and debug profile for helpers and tests. The test binary can locate the helpers in its enclosing `debug` directory. The ignored tests explicitly require all three workers and fail if one is absent.

```sh
"${CLIP_SAGE_PYTHON:-python3}" -I -c 'import sage.all'
cargo build --locked -p clip-calc-engines --features giacrs --bins
cargo test --locked -p clip-calc-engines --features giacrs
cargo test --locked -p clip-workbench --lib tools::calculator::workers::tests:: -- --ignored --test-threads=2
```

When adjusting comparisons, include the one-worker and disagreement cases. For desktop checks, use the private Weston/Niri harness in `scripts/ui_acceptance_capture.py`. Exercise typing as well as submission, reuse a converted row via `ans` and `#1`, and rotate a surface in both themes.

## Local timing

On the Ryzen 9 5900XT, three persistent workers ran 159 common inputs from the [earlier suite](sage-evaluation-dev.md) concurrently. The subset covers all 140 primitive and definite integral cases and 19 arithmetic, limit and algebra cases. Each case waited for all three results. The probe timed parsing, evaluation and plain output, including inconclusive answers. It excluded GUI rendering and sample checks. Warm figures use the median timing for each case across four repeats.

| Engine | Startup in this run | Warm median | Warm p95 |
|---|---:|---:|---:|
| Woxi main 4a126b37 | 3 ms | 0.53 ms | 3.52 ms |
| Sage 10.10 | 547 ms | 0.53 ms | 10.94 ms |
| Giac 2.1.0.1 via giacrs 0.1.3 | 10 ms | 0.31 ms | 2.28 ms |

Including transport, the median wait for all three was about 1.1 ms and p95 about 38 ms. Startup varied with machine load. The Giac timing run did not score correctness across the suite.
