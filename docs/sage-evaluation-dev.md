# SageMath and Woxi for Calculator → Standard

13 December 2026 · [All 198 Sage inputs, results and timings](sage-cases-dev.md) · [Woxi evaluation](woxi-evaluation-dev.md)

## Correctness

SageMath 10.10 passed 191 of the 198 checks at default settings. Woxi main at 4a126b37 passed 178. The suite deliberately targets known problems. It measures these cases, not the fraction of everyday calculations an engine will get right.

| Group | SageMath 10.10 | Woxi main |
|---|---:|---:|
| Antiderivatives | 76/76 | 74/76 |
| Definite integrals and divergence checks | 62/64 | 56/64 |
| Numerical integrals and Gaussian sweep | 17/20 | 15/20 |
| Other calculations | 36/38 | 33/38 |
| Total | 191/198 | 178/198 |

### The seven Sage misses

- **One wrong symbolic value, case 170.** Integrating sin(x)/x from −1 to 1 returned `pi - I*Ei(I) + I*Ei(-I)`. Sage evaluates this to 8.17535144791395. The answer is about 1.89216614073437. The discrepancy is 2π. The default Maxima backend reproduced the error. Sage's SymPy backend returned the correct 2 Si(1), confirmed independently by summing the integrated sine series. Woxi passed this case.
- **Three precision misses, cases 109, 111 and 151.** Default numerical quadrature missed the test tolerance by a small margin for 1/√x, |x−1/3| and x² over the unit disk. Each observed error was within the returned estimate. Sage defaults to absolute and relative tolerances of 10⁻⁶. Setting both to 10⁻¹⁰ fixed the first two. For the disk, tightening alone still missed. Expressing the disk through explicit inner bounds ±√(1−x²) at the tighter tolerance gave 0.785398163397806, within tolerance of π/4.
- **One invalid numerical estimate, case 114.** For 1/x² on [−1, 1], numerical integration returned `(23213.919887763892, nan)`. The integral diverges. Its symbolic counterpart correctly reported divergence. The UI must check the error estimate before displaying the value.
- **One approximate optimizer miss, case 149.** Minimizing xy over x²+y² ≤ 4 returned a slightly infeasible point giving −2.0000272674. With tighter solver settings the value was −2.00000000004. A separate run starting from the origin returned 0 even at tighter settings. The local optimizer cannot certify a global minimum.
- **One indeterminate result, case 188.** The integral of sin(x) from zero to infinity returned `ind`. This avoids a fabricated number but does not explicitly diagnose divergence. It was counted separately.

The retries do not change the default scores. Sage passed all four wide Gaussian cases that Woxi missed, the positive-parameter limit, the cosine minimum over one period and the unbounded linear program.

## Comparison method

The Sage pass used the same mathematical inputs and references as the [original cases](woxi-cases-dev.md), translated to Sage syntax. Each correctness check ran in a fresh Python process importing the installed Sage library. SymPy differentiated returned antiderivatives and compared results symbolically or at the same sample points with the same tolerance of 10⁻⁸ × max(1, |reference|). For absolute values the variable was treated as real. Explicit divergence and unboundedness diagnostics counted as correct where expected. The check used Sage's own numerical error estimates only to interpret misses.

Sage and Woxi have different optimization and integration APIs. The Sage translation minimized cosine on [0, 2π], used a local constrained solver starting at (0.5, −0.25) for the disk, and used a linear program for the unbounded problem. The disk quadrature used nested one-dimensional integration of the same indicator function. These are comparisons of ways to solve the same problems, with different solver guarantees and overhead.

## Timing procedure

The local machine has an AMD Ryzen 9 5900XT. I built the Woxi probe with Cargo's release profile, default Woxi features disabled, and Rust 1.98.1. Sage ran through the installed Python interpreter with `sage.all` and `sage_eval`. Each engine read requests from a pipe and wrote plain text replies. Both processed the same case order serially. I used five fresh sessions per engine, alternating the starting engine. Every session ran the suite twice without restarting. The second pass can benefit from loaded modules and caches.

Startup measures process launch through the worker's ready signal. Evaluation includes parsing, lazy initialization, calculation and plain text formatting. Whole-suite wall times also include request and response transport. The category and subset timings use elapsed time inside the worker summed over the indicated cases. Compiling, independent verification, LaTeX rendering and workbench UI time are excluded. The test used a single-thread limit for OpenBLAS and OpenMP.

The 173 shared passes are the intersection of the two engines' default pass sets. This subset excludes some hard cases solved only by Sage, and also excludes the expensive unit disk integration that missed the numerical threshold in Sage. The subset times come from the same sessions, so initialization costs and cache history are preserved.

## Timings

Medians across five sessions. Timed output matched the original evaluations in both passes of all sessions.

| Measurement | SageMath | Woxi |
|---|---:|---:|
| Process to ready | 509 ms | 2.37 ms |
| First pass after ready, 198 cases | 3.118 s | 0.605 s |
| Launch through first pass, 198 cases | 3.634 s | 0.607 s |
| Warm repeat, 198 cases | 2.055 s | 0.597 s |
| Warm evaluation excluding the disk, 197 cases | 650 ms | 489 ms |
| Warm evaluation of 173 shared passes | 262 ms | 468 ms |
| Warm evaluation of 76 antiderivatives | 45.8 ms | 73.6 ms |
| Warm evaluation of the disk alone | 1,397 ms | 104 ms |
| Median individual warm evaluation | 0.467 ms | 0.394 ms |

The warm full-suite ranges were 2.045–2.065 s for Sage and 0.593–0.602 s for Woxi. The median individual time is the median of the 198 per-case medians. Launch through first pass is measured per session before taking the median. Medians of components need not add to that total.

Woxi completed the whole suite about six times faster from launch and 3.4 times faster on a warm repeat. One nested integral accounted for about 68% of Sage's warm time. On the shared passes, Woxi spent roughly 350 ms on three logarithmic integrals alone (89, 171, 173), enough to reverse the aggregate ranking. For an interactive calculator, startup and lazy initialization are more consequential than the 0.073 ms difference between the typical warm evaluations. Keeping Sage running amortizes its startup cost.
