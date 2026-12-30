# Calculator Enhancements Task List

Enhancements inspired by comparison against `tom-pytel/sympad` and Qalculate, tailored to our 3-engine CAS architecture (Woxi, Sage, Giac) in `crates/clip-workbench/src/tools/calculator/` and `crates/clip-calc-engines/`.

See the [calculator guide](docs/calculator-user.md) for examples and the [development guide](docs/calculator-dev.md#verification) for the ordinary and live three-engine checks.

## Explicit Non-Goals (Out of Scope)

- **RPN mode / stack calculator:** Explicitly excluded per user preference.
- **Live currency conversion & exchange rates:** Excluded intentionally so the calculator stays 100% offline with no network access.
- **Inline uncertainty & interval arithmetic (`±`, `interval(...)`):** Excluded from the main CAS because the dedicated Uncertainty tab (`crates/clip-workbench/src/tools/calc_extra/uncertainty.rs`) already owns uncertainty propagation.
- **Persistent session variable assumptions (`assume x > 0`):** Excluded; per-expression `where` constraints (Task 7) cover domain restrictions locally without hidden global modes.
- **Copy as Python / SymPy export:** Excluded intentionally because it does not match our multi-engine (`Woxi` / `Sage` / `Giac`) AST and result model.
- **Single-script / standalone portability:** Deferred to future work.

---

## Task 1 — User-Defined Functions (`f(x) = ...`, `f(x, y) = ...`)

Support defining and calling 1+ argument mathematical functions across both plain and LaTeX input modes.

- [x] Extend `Scope` in `crates/clip-workbench/src/tools/calculator/expression.rs` with `funcs: HashMap<String, FunctionDef>` (`FunctionDef { params: Vec<String>, body: Expr }`) alongside `vars`.
- [x] Parse function definitions in both plain mode (`expression.rs` / `math.pest` / `vendor/casette-compiler` boundary) and LaTeX mode (`crates/clip-workbench/src/tools/calculator/latex/mod.rs` & `parser.rs`), supporting `f(x) = x^2 + 1`, `f(x, y) = \sqrt{x^2 + y^2}`, and explicit `f(x) := ...`.
- [x] Enforce validation guards:
  - Reject redefining built-in function names (`sin`, `cos`, `diff`, `integral`, `solve`, `plot`, `sum`, `product`, etc.) and constants (`pi`, `e`, `i`, `oo`).
  - Reject duplicate parameter names (`f(x, x)`) and mismatched arity at call sites (`f(1, 2)` when `f` takes 1 arg).
  - Reject recursive definitions and stop expansion beyond 512 nodes or depth 36. Repeated substitutions each count the full replacement expression.
- [x] Share capture-avoiding substitution across function parameters and local values. A loop index binds the body, and the limits retain their enclosing scope.
- [x] Store definitions immediately on submission, publish the function body for tape references and clear definitions with the tape. Resolve calls in calculus, solves and plots.
- [x] Display function definitions cleanly on tape cards without mis-triggering `solve`.
- [x] Add unit tests in `expression.rs`, `latex/tests.rs`, and `calculator.rs` covering 1-arg and multi-arg functions, parameter shadowing, nested calls `g(f(x))`, `diff`/`integral`/`plot` with `f(x)`, out-of-order poll safety, and recursive-definition rejection.

---

## Task 2 — Shorthand Input Fluency (`**`, `'`, `''`, `'''`, Implicit Multiplication)

Make everyday symbolic typing faster without compromising parsing safety or ambiguity diagnostics.

- [x] Support `**` exponentiation consistently in both plain mode (`expression.rs`, `math.pest`, `vendor/casette-compiler` normalization/pass-through) and LaTeX mode (`latex/lexer.rs`, `latex/parser.rs`) with right-associative precedence matching `^`.
- [x] Support prime derivative shorthand (`'`, `''`, `'''`, and LaTeX `^{(n)}`) in both plain and LaTeX modes:
  - Differentiate the symbolic call before substituting the point for defined and supported built-in functions. Check both `sin'(0)` and `f'(2)`.
  - Lower `(expr)'` / `(expr)''` when `expr` has a single free variable; emit an ambiguity diagnostic if multiple free variables exist.
  - Keep differential-equation occurrences (`y'`, `y''`) representable for Task 6 (`dsolve`).
- [x] Tighten implicit multiplication across plain and LaTeX inputs (`196x^2`, `3x+2=0`, `2(x+1)`, `3e^{5t}`, `(x+1)(x-1)`) without breaking multi-char function calls (`sin(x)`, `f(x)`) or prefixed unit identifiers (`10*J`, `4*kW/s`, `25/7 ms`).
- [x] Support unambiguous shorthands (`oo`/`∞`, Unicode `·`/`×`/`÷`/`−`, inverse trig `sin^-1` / `cos**-1` when enabled, postfix factorial `!`) with clear expansion shown in the live preview strip.
- [x] Add unit tests across `expression.rs`, `latex/tests.rs`, and `calculator.rs` covering right-associative `a**b**c`, prime derivatives `f'(x)` / `f''(2)`, implicit multiplication in `196x^2` and `3x+2=0`, and disambiguation diagnostics.

---

## Task 3 — Smart Implicit `solve` Inference

Infer `solve` automatically for equations like `3*x+2=0` or `10*J/(196x^2)=4*kW/s` so users do not have to prefix `solve ... for x` on obvious equations.

- [x] Unify top-level `=` classification across plain mode (`expression.rs` / `casette-compiler` boundary) and LaTeX mode (`latex/mod.rs`) with explicit precedence:
  1. Explicit commands (`solve ...`, `plot ...`, `onplot ...`, `limit ...`) preserve current behavior.
  2. Treat a new `f(x) = body` as a definition. After defining `f`, use `f(x) = 0` to solve and `f(x) := 0` to replace it with a constant. Show the interpretation in the preview.
  3. Variable binding (`a = expr` where LHS is a bare variable name and RHS does not reference `a`).
  4. Equation solving for any other top-level `LHS = RHS`:
     - Collect free variables in `LHS == RHS` (excluding constants, resolved unit atoms, and user-defined functions).
     - **1 free variable:** automatically lower `LHS = RHS` into `Expr("solve", [LHS == RHS, Expr(var, [])])` (e.g., `3*x+2=0` -> `solve(3*x+2 == 0, x)`).
     - **0 free variables:** evaluate as an exact equality/identity check rather than `solve`.
     - **>1 free variables:** show a clear ambiguity prompt in the live preview / error (`Multiple unknowns (a, b): specify "for <var>"` or `"solve ... for x"`) instead of silently picking arbitrarily.
- [x] Ensure inferred solves populate `vote`, `prepare_roots(var)`, `check::test` root verification, and `Row::card` display cleanly.
- [x] Preserve `plot y = x^2` / explicit bindings so visualization workflows do not break.
- [x] Add unit tests in `expression.rs`, `latex/tests.rs`, `check.rs`, and `calculator.rs` for `3*x+2=0`, `x^2 - 5x + 6 = 0`, `x = 2*x - 3`, multi-unknown ambiguity prompts, and constant equalities `2 + 2 = 4`.

---

## Task 4 — Comprehensive Physical Units, Exact Dimensional Algebra & Multi-Engine Unit Solving

Move beyond the tiny 18-unit Sage-only `__casette_convert` whitelist so unit expressions and equations like `10*J/(196x^2)=4*kW/s` solve accurately across **all three engines** (Woxi, Sage, Giac) and display exact rational + prefixed outputs.

- [x] Create `crates/clip-workbench/src/tools/calculator/units.rs` with:
  - 7D SI dimension exponents (`[L, M, T, I, Θ, N, J]` rational exponents to support fractional powers cleanly, e.g., `sqrt(m^2)` or solving `x^2 = s^2`).
  - Exact rational scale factors (`num/den` reduced via GCD/i128 or big rationals) so fractions like `25/7 ms` (`1/280 s`) never suffer binary floating-point rounding drift.
  - Full SI decimal (`q..Q`, including `u`/`µ`/`μ`, `m`, `c`, `d`, `k`, `M`, `G`, `T`, etc.) and IEC binary (`Ki`, `Mi`, `Gi`, `Ti`, `Pi`, `Ei`, `Zi`, `Yi`) prefix tables.
  - Broad Qalculate Appendix C unit catalog (~400+ units):
    - **SI base & derived units:** `m`, `g`/`kg`, `s`, `A`, `K`, `mol`, `cd`, `J`, `W`, `N`, `Pa`, `Hz`, `C`, `V`, `F`, `ohm`/`Ω`, `S`, `Wb`, `T`, `H`, `rad`, `sr`, `lm`, `lx`, `Bq`, `Gy`, `Sv`, `kat`.
    - **Typography units:** `pt` (PostScript point), `tex_pt`, `dd`/`didot`, `NewDidot`, `pica`/`ata_pica`, `cicero`, `twip`, `px` (96 dpi).
    - **Nonlinear / affine & logarithmic units:** temperatures (`K`, `°C`/`degC`, `°F`/`degF`, `°R` with absolute-point vs delta-difference handling), logarithmic RF/audio ratio units (`dB`, `dBm`, `dBW`, `dBV`, `dBu`, `Np`/`neper`, `B`/`bel`), and reciprocal fuel economy (`mpg`, `L/100km`, `km/L`).
    - **Astronomy, nautical, surveying & archaic:** `au`, `ly`, `pc` (parsec), `M_sun`, `R_sun`, `M_earth`, `nmi`, `kn`/`kt` (knot), `fathom`, `cable`, `league`, `furlong`, `chain`, `rod`, `mil`/`thou`, `Å`/`angstrom`, `barn`, `acre`, `ha`/`hectare`.
    - **Cooking & US/Imperial capacity:** `tsp`, `tbsp`, `floz`, `cup` (US/metric), `pint`, `qt`, `gal` (US/Imperial), `bbl`, `gill`, `peck`, `bushel`.
    - **Mass, force, pressure, energy, power & viscosity:** `t`/`tonne`, `u`/`Da`, `ct` (carat), `gr` (grain), `ozt`, `stone`, `slug`, `lbf`, `kgf`, `dyn`, `bar`, `mbar`, `atm`, `torr`, `mmHg`, `inHg`, `psi`, `ksi`, `eV`..`GeV`, `Wh`..`MWh`, `cal`/`kcal`, `BTU`, `erg`, `hp` (mech/metric), `P` (poise), `St` (stokes).
    - **Electricity, magnetism (SI + CGS), photometry, radiation, chemistry, data & ratios/angles:** `Ah`/`mAh`, `G` (gauss), `Oe` (oersted), `Mx` (maxwell), `nit`, `fc` (footcandle), `diopter`, `Ci` (curie), `rem`, `R` (roentgen), `bit`, `B`/`byte`, `bps`, `%`, `‰`, `ppm`, `ppb`, `deg`/`°`, `arcmin`/`′`, `arcsec`/`″`, `grad`, `turn`.
  - **Explicit symbol-collision policy** (e.g., `pt` PostScript point vs `pint`, `pc` parsec vs `pica`, `rad` radian vs absorbed-dose `rad_dose`, `G` gauss vs gravitational constant, `T` tesla vs prefix `tera-`) documented clearly and surfaced in the live expanded preview.
- [x] Implement compile-time dimensional inference & unit stripping/reattachment before dispatching to Woxi, Sage, and Giac:
  - Propagate `(scale_expr, DimensionVector)` bottom-up through AST nodes (`+`, `-`, `*`, `/`, `^`, `sqrt`, `nthroot`, `==`, `solve`).
  - Reject dimensionally inconsistent sums/equations (`10*m + 5*s`, `10*m = 5*s`) immediately with a descriptive dimension-mismatch message (`Cannot equate length [L] and time [T]`).
  - For equations `LHS = RHS` solved for unknown `x` (`x^n`), solve the linear exponent equation for `dim(x)` and check solvability.
  - Dispatch a dimensionless equation to each available engine. An absent or unsupported engine abstains.
  - Check supported roots, restore dimensions and format an exact fractional quantity such as `25/7 ms`. Retain the quantity separately for bindings, `ans` and `#1`. Re-entering `25/7 ms to s` gives `1/280 s`.
- [x] Support explicit unit conversions (`... to <unit>`, `... in <unit>`) using the same unified engine-independent dimensional converter (eliminating Sage-only unit failures when Woxi/Giac participate).
- [x] Update `crates/clip-workbench/src/tools/calculator/panel.rs` constants/units browser if needed to align unit symbols/descriptions.
- [x] Save custom units and their prefix settings. Reject built-in and prefixed collisions in the editor and skip conflicting saved definitions with a warning.
- [x] **Mandatory flagship acceptance test case:**
  - Input: `10*J/(196x^2)=4*kW/s`
  - Dimensional check: `[M L^2 T^-2] / dim(x)^2 = [M L^2 T^-4]` -> `dim(x) = [T]` (time)
  - Exact solution magnitude: `25/7 ms` (`x = ±25/7 ms` / `{ -25/7 ms, 25/7 ms }`, `≈ ±3.571429 ms`, verified by substitution back into `10*J/(196*x^2) == 4*kW/s`).

---

## Task 5 — Live Expanded Interpretation Preview & Unit/Variable Disambiguation

Give the user Qalculate-style transparency into how the calculator parses units, implicit multiplication, shorthand, and implicit `solve` while typing—before pressing Enter.

- [x] Add an interpretation/expansion preview strip for **plain-mode** prompts whenever units, implicit multiplication, shorthand (`**`, `'`), user-defined functions, or inferred `solve` / `define` are active (reusing/extending the live preview panel below the tape).
- [x] Format clear human-readable expansions showing unit names and explicit parenthesization, e.g. for `10*J/(196x^2)=4*kW/s`:
  - Expanded form: `((10 * Joule) / (196 * (x^2))) = ((4 * kilowatt) / second)`
  - Inferred action badge: `→ solve for x [time]`
- [x] Surface unit/variable disambiguation clearly and predictably:
  - Bound user variables in `Scope.vars` shadow single-letter unit symbols (`m`, `s`, `A`, `V`, `J`, `W`, `N`, `C`, `F`, `H`, `K`, `L`, `S`, `T`), while compound/prefixed units (`ms`, `kW`, `km`, `MHz`) and unit contexts (`10 km to mi`, number-times-unit `10*J`, `4*kW/s`) remain unambiguous.
  - Provide a quick indicator/hint in the preview when a single-letter symbol was resolved as a unit vs free unknown vs bound variable.
- [x] Show immediate non-blocking dimensional-mismatch / ambiguity feedback while typing without clearing the WIP prompt.
- [x] Add UI/unit tests verifying live expansion output and height behavior for `10*J/(196x^2)=4*kW/s` and plain shorthand inputs.

---

## Task 6 — Ordinary Differential Equations (`dsolve`)

Add bounded, cross-checked ODE solving so prime-notation ODEs work naturally in both plain and LaTeX inputs.

- [x] Support structured `dsolve(ode, func, indep_var)` requests and optional initial conditions in plain and LaTeX input. Reject duplicate initial conditions.
- [x] Use Sage and Giac for `dsolve(y'' - 4y' - 12y = 3*exp(5*t), y(0)=1, y'(0)=0)`. Woxi can abstain. Sage needs consecutive derivative orders starting at zero or a pair of boundary values.
- [x] Check supported ODE solutions and initial conditions with bounded numerical samples in `check.rs`.
- [x] Add unit tests covering 1st- and 2nd-order linear ODEs with constants/forcing terms (including `dsolve(y'' - 4y' - 12y = 3*exp(5*t))` and LaTeX equivalent).

---

## Task 7 — Global `to` / `->` Output Modifiers & `where` / `/.` Local Substitutions & Constraints

Apply local substitutions and constraints to one expression, then apply the requested output format to the result.

- [x] Support the global `where` (and `/.`) operator in both plain and LaTeX modes, applied before any trailing `to` / `->`:
  - Resolve local assignments in order without mutating `Scope.vars`. Check that `sum(x,t,1,3) where x=t` leaves `t` free.
  - For `x^2 = 4 where x > 0`, filter returned real roots before voting. Reject a different constraint variable. Workers with complex or symbolic solutions that cannot be checked abstain.
- [x] Support the global `to` / `->` operator across the full preceding expression (ignoring inner parentheses boundaries, e.g. `(5 ft + 2 in) to cm`):
  - Support `to optimal`, `to base`, `to mixed` (`1.75 h to mixed` gives `1 h 45 min`) and `to ?m`. For data quantities, `to b` selects binary prefixes and `to d` selects decimal prefixes. For time, `24 h to d` gives `1 d`.
  - Preserve units in `to frac` and convert angles to degrees for `to dms`. Support `to decimal`, `to polar` and `to rect` for compatible values. Require dimensionless integers for `to hex`, `to bin`, `to oct`, `to factors` and `to roman`.
- [x] Add unit tests in `expression.rs`, `latex/tests.rs`, `units.rs`, and `calculator.rs` covering `where` local scoping/root filtering and `to mixed` / `to optimal` / `to ?m` / `to factors` / `to hex` / `to dms`.

---

## Task 8 — Unit-Bearing Physical Constants, Percentages, Bitwise & Arbitrary Precision

Integrate the workbench's existing CODATA physical constants into symbolic calculations and support everyday percentage, mixed bitwise, base literal, and arbitrary-precision workflows.

- [x] Wire core unit-bearing physical constants from `crates/clip-workbench/src/tools/science/constants.tsv` (`c_0`/`c`, `h`, `hbar`, `G`, `g_0`/`gn`, `k_B`, `N_A`, `R_gas`, `eps0`, `mu0`, `m_e`, `m_p`, `q_e`, `sigma_sb`) into the unit/dimensional solver so expressions like `m_e * c^2 to MeV` and `h * c / (532 nm) to eV` evaluate dimensionally with clear variable-vs-constant disambiguation in the live preview.
- [x] Support percentage arithmetic (`20%` → `0.2`, `100 + 10%` → `110`, `250 - 15%` → `212.5`) consistently in plain and LaTeX inputs, rendering the expanded interpretation in the live preview so relative additions/subtractions are transparent.
- [x] Support inline integer base literals (`0xFF`, `0b1010`, `0o755`) in plain arithmetic alongside `to hex` / `to bin` / `to oct`.
- [x] Support inline bitwise operators for mixed arithmetic + bit-level expressions: `bitand`, `bitor`, `bitxor`, `bitnot`, `<<`, `>>`, plus plain-mode `&` / `|` / `~` (safely disambiguated from LaTeX `|x|` absolute value and matrix/cases `&` column separators) evaluated across integer operands and cross-checked across engines.
- [x] Forward `N(expr, digits)` to the engines. Preserve scientific exponents, keep high-precision text separate from machine approximations and compare long decimals at their shared precision.
- [x] Add unit tests covering dimensional constant calculations, additive/subtractive `%` expressions, mixed-base + bitwise arithmetic, and arbitrary-precision `N(pi, 50)`.

---

## Task 9 — Simple Text-Based Date & Time Arithmetic

Support offline calendar date and time arithmetic in plain text inputs with a user-configurable date format.

- [x] Add a configurable input/display date format preference (e.g., ISO `YYYY-MM-DD`, US `MM/DD/YYYY`, EU `DD/MM/YYYY`, optional `HH:MM[:SS]` and numeric/UTC offsets) in calculator settings (`panel.rs` / persisted config).
- [x] Disambiguate date literals (such as `2026-12-29` under ISO mode) cleanly from ordinary subtraction (`2026 - 12 - 29`) based on format matching and delimiter shape without breaking arithmetic.
- [x] Support `today`, `now`, date differences and UTC conversions. Use the local offset at the input date or an explicit fixed offset. Reject missing and repeated local clock times without an offset. Distinguish calendar days from 24 elapsed hours.
- [x] Add unit tests covering ISO/US/EU date parsing, leap years, duration addition/subtraction, date subtraction vs integer subtraction, and timezone offset conversions.

---

## Task 10 — Built-In Statistics, Finance & Number-Theory Function Libraries

Expose domain functions directly inside the main calculator rather than requiring users to switch to separate tabs.

- [x] Add `median`, `mode`, `stdev` / `std`, `cov`, `corr`, `linreg`, `quantile` / `percentile` and normal, binomial and Poisson functions. Check integer trial counts and small nonzero cumulative probabilities independently of worker agreement.
- [x] **Finance / Economics:** Add `pmt`, `fv`, `pv`, `nper`, `rate`, `npv`, `irr`, and compound-interest / effective-rate helpers cleanly on the AST and workers.
- [x] **Number Theory & Combinatorics:** Add `perm` (`nPr`), `comb` (`nCr`), `isprime`, `nextprime`, `primefactors` / `factorint`, `totient` (`phi`), `modpow`, and `modinv` with cross-engine voting and `check.rs` verification where applicable.
- [x] Update the calculator Syntax guide (`calculator.rs`) and add unit tests covering each function group across edge cases (empty lists, negative rates, non-prime/coprime inputs).

---

## Task 11 — Parametric, Polar & 3D Surface Plotting

Extend `crates/clip-workbench/src/tools/calculator/plot.rs` (and `plot/` submodules) beyond 2D Cartesian `y = f(x)` curves.

- [x] Support parametric curves such as `plot (cos(t), sin(t)), t=0..pi`. Overlays reuse the selected plot’s variable and interval, including custom names.
- [x] Support polar curves such as `plot polar 1 + cos(theta)` and `plot r = 1` with default angular range `0..2*pi`, polar guides and a hover readout. Respect an explicit local angle variable.
- [x] Support `plot3d sin(x)*cos(y)` and `plot z = x^2 - y^2` with named ranges, orbit, zoom, parameter sliders, height colors and contours. Use fitted triangles and omit the 2D overlay action on surfaces.
- [x] Queue initial and refined surface samples off the UI thread. Check cancellation, repaint while pending and test range parsing, parameter extraction, mesh projection and refinement after a drag.
