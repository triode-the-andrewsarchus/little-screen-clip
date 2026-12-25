# Woxi evaluation for Calculator → Standard

13 December 2026 · [Sage comparison and timings](sage-evaluation-dev.md) · [All 198 calculations with references and outputs](woxi-cases-dev.md)

**Recommendation.** Keep the calculator UI independent of the engine. Woxi is a reasonable candidate for an explicitly supported subset of standard arithmetic and symbolic algebra. The tested builds still give silent wrong answers in numerical integration, limits and optimization. Keep those operations out of the trusted path until they have independent checks or a different backend. A successful evaluation alone is insufficient.

## Builds

- **September** used the exact vendored source from local casette-rs branch `feat/woxi-engine`, commit `573a3884130bb2c6aa3437230b1009844664baed`. The manifest says 0.3.0. The closest upstream source tree was [5bcdf4fc on September 25](https://github.com/ad-si/Woxi/commit/5bcdf4fc7fdd011b0da02639368ce83f0204770a), with 247 of 253 files under src matching. Cassette had local changes to integration, units, solving, syntax and formatting. The August 0.3.0 tag would be a different baseline.
- **Release** used [v0.5.0 on December 7](https://github.com/ad-si/Woxi/tree/1d2a8d38ec8d4502311965dac481df7025354a72).
- **December main** used [4a126b37 on December 13](https://github.com/ad-si/Woxi/tree/4a126b37f6e3d76fd68a5fa36fa08b466d33c636), 497 commits beyond the release. Its manifest still says 0.5.0.

The [changelog](https://github.com/ad-si/Woxi/blob/4a126b37f6e3d76fd68a5fa36fa08b466d33c636/changelog.md) highlights multivariate factorization, equation solving, package contexts and Rubi compatibility in 0.4.0. Version 0.5.0 improved interactive controls, plot rendering, machine-number range, performance and numerical integration over regions. The [December 2 integration fix](https://github.com/ad-si/Woxi/commit/a03f3079982216e7a75fe38e24f8889863f776a1) restores missing logarithms in rational integrals and checks some candidate primitives by differentiation. The tests used the built-in engine without loading Rubi.

## Results

| Build | Passed | Silent wrong answer | Unevaluated | Other |
|---|---:|---:|---:|---|
| September | 144 | 18 | 31 | 4 indeterminate, 1 timeout |
| 0.5.0 | 177 | 8 | 12 | 1 convergence warning |
| December main | 178 | 8 | 11 | 1 convergence warning |

| Passed by group | September | 0.5.0 | December main |
|---|---:|---:|---:|
| Antiderivatives | 62/76 | 74/76 | 74/76 |
| Definite integrals, including divergence checks | 34/64 | 55/64 | 56/64 |
| Numerical integrals, including peak sweep | 16/20 | 15/20 | 15/20 |
| Other calculations and issue reproductions | 32/38 | 33/38 | 33/38 |

These are deliberately targeted regression cases. The ratios should not be extrapolated to typical calculator usage. Repeated variations of the same failure count separately. The only difference in returned result text between the two December builds was case 98, the definite integral of Sign from −2 to 3. Main got 1, while the release left it unevaluated.

### Symbolic integration

- Case 11, Cassette's `Integrate[1/(1-x^2),x]`, differentiates correctly in all three builds. September's log of x−1 can introduce an imaginary constant on the real interval (−1, 1). The December versions use the log of 1−x, real on that interval. A test requiring the original LaTeX spelling can fail even when the math improves.
- Cases 17 and 19 exposed incorrect September primitives. For `1/(x*(1+x)*(3+2*x))`, the old answer omitted `2*Log[3+2*x]/3`. Both December builds restored it. Their two unsolved primitives were `Abs[x]` and `Abs[2*x-1]`.
- Case 100, the integral of 1/x² from −1 to 1, returned −2 in September. Both December builds emitted a divergence diagnostic. Across the 140 dedicated symbolic tests, neither December build returned a demonstrably wrong value. Some expressions, including the integral of |sin x| over a full period, remained unevaluated.

### Remaining failures reproduced on both December builds

| Cases | Correct behavior | Observed |
|---|---|---|
| 107, 191, 196, 198 · [Gaussian peak](https://github.com/ad-si/Woxi/issues/3983) | The integral of exp(−(x−3)²) from 0 to 1000 is about 1.77243427371228 | 4.522727 × 10⁻¹⁰ for center 3. All four tested centers gave nearly zero on this interval. |
| 137 · [Limit with assumptions](https://github.com/ad-si/Woxi/issues/3986) | t exp(−s t) tends to 0 as t tends to positive infinity for s > 0 | Positive infinity |
| 148 · [Numerical minimum](https://github.com/ad-si/Woxi/issues/4077) | The minimum of cos x is −1 | 1 |
| 149 · [Constrained minimum](https://github.com/ad-si/Woxi/issues/4061) | The minimum of xy on x²+y² ≤ 4 is −2, attained at (√2, −√2) | 0 at the origin |
| 150 · [Unbounded objective](https://github.com/ad-si/Woxi/issues/4072) | 2x−y has no upper bound for x+y ≥ 1 and x,y ≥ 0. Take y = 0 and let x increase. | 2 at (1, 0) |

September evaluated case 107 correctly. On December main, explicitly splitting the interval at 3 and 10 recovered 1.772434273712283. This illustrates how a missed peak can defeat the error estimate. A separate numerical test, case 114, returned about 1.08 × 10¹⁶ for a divergent integral with a convergence warning. The UI should preserve diagnostics and avoid treating that value as reliable.

## Cassette compatibility

In an isolated copy of the September branch, the original Rust adapter compiled against December main. One of its three integration tests passed. The interactive plot test exercised sine extrema and plotting a prior tape result. The boot test stopped at the exact LaTeX comparison in case 11. The unit test failed because the equation stayed unevaluated.

Separate checks used the original boot definitions from `crates/casette-kernel/src/woxi_kernel.rs`. Both upstream builds converted three miles to kilometers and evaluated a tape reference correctly. Both left all three of Cassette's unit equations unsolved. For example, three miles plus x feet equals five kilometers gave 214960/381 feet in the vendored engine. Upstream also reported that UnitSimplify was unimplemented for dimensionless cancellation and conversion of kg·m/s² to newtons. Preserve those capabilities separately if porting the calculator.

The [Woxi manifest](https://github.com/ad-si/Woxi/blob/4a126b37f6e3d76fd68a5fa36fa08b466d33c636/Cargo.toml) declares AGPL-3.0-or-later. The workbench workspace declares MIT OR Apache-2.0. Review distribution requirements before bundling. No engine dependency was added during this evaluation.

## Method

Each input ran in a fresh process via a small Rust 2024 binary linked to the corresponding source with default features disabled, as in Cassette. The probe called `woxi::clear_state()` and `woxi::interpret(input)` on a 64 MiB stack. Rust 1.98.1, debug profile without debug symbols, 12 seconds per process, up to six processes at once. The timeout is a test limit, not a speed comparison. Woxi's output and stderr were captured independently.

SymPy 1.14 parsed the returned expressions and differentiated primitives with respect to x. The check compared the derivative against the original integrand. Other cases used independent references in the table, including analytic Gaussian values from the error function. The verifier tried symbolic equality, then evaluated residuals at eligible real points from −0.83 to 3.47 with an absolute or relative tolerance of 10⁻⁸. For the quartic RootSum in case 176 the check explicitly summed over the four complex roots. A divergence diagnostic was accepted for a known divergent integral. A generic convergence warning was recorded separately. Finite sampling does not prove global validity or verify every branch cut.

To rerun an individual case, link the chosen checkout as a Rust path dependency with `default-features = false`, pass the input column verbatim to the interpreter and retain its warnings. For an antiderivative compare derivatives on the relevant domain, allowing an additive constant.
