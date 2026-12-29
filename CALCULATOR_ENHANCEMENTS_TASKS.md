# Calculator Enhancements Task List

Enhancements inspired by comparison against `tom-pytel/sympad` and Qalculate, tailored to our 3-engine CAS architecture (Woxi, Sage, Giac) in `crates/clip-workbench/src/tools/calculator/` and `crates/clip-calc-engines/`.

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
  - Enforce cycle/recursion detection and bounded expansion depth/node budget so self-referential definitions (`f(x) = f(x) + 1`) fail cleanly.
- [x] Implement capture-avoiding substitution in `Scope::resolve_with_bound` so function parameters shadow same-named globals in `Scope.vars` and inner loop/calculus binders (`sum`, `integrate`, `diff`, `limit`, `solve`) inside function bodies.
- [x] Integrate function bindings into `Calculator::poll`, `Calculator::binding_row` (or `binding_func_row` so out-of-order engine completion keeps newer redefinitions), `Calculator::clear_tape`, `FollowupAction`, `#row` substitution, calculus (`diff(f(x), x)`), solving (`solve f(x) = 0 for x`), and plotting (`plot f(x)` / `onplot f(2*x)`).
- [x] Display function definitions cleanly on tape cards without mis-triggering `solve`.
- [x] Add unit tests in `expression.rs`, `latex/tests.rs`, and `calculator.rs` covering 1-arg and multi-arg functions, parameter shadowing, nested calls `g(f(x))`, `diff`/`integral`/`plot` with `f(x)`, out-of-order poll safety, and recursive-definition rejection.

---

## Task 2 — Shorthand Input Fluency (`**`, `'`, `''`, `'''`, Implicit Multiplication)

Make everyday symbolic typing faster without compromising parsing safety or ambiguity diagnostics.

- [x] Support `**` exponentiation consistently in both plain mode (`expression.rs`, `math.pest`, `vendor/casette-compiler` normalization/pass-through) and LaTeX mode (`latex/lexer.rs`, `latex/parser.rs`) with right-associative precedence matching `^`.
- [x] Support prime derivative shorthand (`'`, `''`, `'''`, and LaTeX `^{(n)}`) in both plain and LaTeX modes:
  - Lower `f'(x)` / `f''(x)` on a defined function or single-variable call into `diff(f(x), x, order)`; evaluate `f'(2)` by substituting `x = 2` into the derivative.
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
  2. Function definition (`name(p1, ...) = body`): defines `name` when undefined or when explicitly using `:=` (or redefinition rules); if `name` is already defined and LHS is called in a constraint equation (e.g. `f(x) = 0`), treat it as an equation to solve. Surface the chosen interpretation explicitly in the live preview (`define f(x)` vs `solve for x`).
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
  - Substitute `x -> x_val * base_unit_scale` into a purely dimensionless AST so **Woxi, Sage, and Giac all solve the equation and vote** instead of failing on unknown units.
  - Reattach `dim(x)` to every returned root/value, verify numerically via `check.rs`, and format exact fractional results with automatic readable SI prefix selection (`25/7 ms`) alongside formatted decimal approximations.
- [x] Support explicit unit conversions (`... to <unit>`, `... in <unit>`) using the same unified engine-independent dimensional converter (eliminating Sage-only unit failures when Woxi/Giac participate).
- [x] Update `crates/clip-workbench/src/tools/calculator/panel.rs` constants/units browser if needed to align unit symbols/descriptions.
- [x] Add persisted custom user-defined units & prefixes in config, layered strictly on top of (and never replacing) the built-in ~400+ unit catalog, with conflict warnings if a custom symbol shadows a built-in unit.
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

- [x] Add a structured `dsolve` operation (`dsolve(ode, func, indep_var)`) to `expression.rs`, `latex/`, and worker IPC serialization.
- [x] Support `dsolve(y'' - 4y' - 12y = 3e^{5t})` (and optional initial conditions `y(0) = 1, y'(0) = 0`) in `sage_worker.py` (`sa.desolve`) and investigate Giac (`desolve`) / Woxi support in `crates/clip-calc-engines/src/`.
- [x] Add ODE residual checking in `crates/clip-workbench/src/tools/calculator/check.rs` by substituting the returned solution and its numerical/symbolic derivatives back into the ODE.
- [x] Add unit tests covering 1st- and 2nd-order linear ODEs with constants/forcing terms (including `dsolve(y'' - 4y' - 12y = 3*exp(5*t))` and LaTeX equivalent).

---

## Task 7 — Global `to` / `->` Output Modifiers & `where` / `/.` Local Substitutions & Constraints

Match Qalculate's global pipeline semantics where `where` / `/.` binds local substitutions or constraints before `to` / `->` transforms the entire expression output regardless of inner parentheses.

- [ ] Support the global `where` (and `/.`) operator in both plain and LaTeX modes, applied before any trailing `to` / `->`:
  - **Local substitution without mutating `Scope.vars`:** e.g. `x^2 + y where x = 3 and y = 4` (or comma/semicolon-separated assignments).
  - **Domain constraints on solves:** filter returned roots and hint engines for inequalities like `x^2 = 4 where x > 0` or `10*J/(196x^2) = 4*kW/s where x > 0` → `x = 25/7 ms`.
- [ ] Support the global `to` / `->` operator across the full preceding expression (ignoring inner parentheses boundaries, e.g. `(5 ft + 2 in) to cm`):
  - **Extended unit targets:** `to optimal`, `to base`, `to mixed` (`1.75 h to mixed` → `1 h 45 min`, `67 in to mixed` → `5 ft 7 in`), `to ?m` (auto-choose optimal SI prefix on target unit), and `to b` / `to d` (prefer binary vs decimal prefixes).
  - **Representation / base targets:** `to frac` / `to fraction`, `to factors` (prime factorization), `to polar` / `to rect` (complex numbers), `to dms` (`° ′ ″`), and `to hex` / `to bin` / `to oct` / `to roman`.
- [ ] Add unit tests in `expression.rs`, `latex/tests.rs`, `units.rs`, and `calculator.rs` covering `where` local scoping/root filtering and `to mixed` / `to optimal` / `to ?m` / `to factors` / `to hex` / `to dms`.

---

## Task 8 — Unit-Bearing Physical Constants, Percentages, Bitwise & Arbitrary Precision

Integrate the workbench's existing CODATA physical constants into symbolic calculations and support everyday percentage, mixed bitwise, base literal, and arbitrary-precision workflows.

- [ ] Wire core unit-bearing physical constants from `crates/clip-workbench/src/tools/science/constants.tsv` (`c_0`/`c`, `h`, `hbar`, `G`, `g_0`/`gn`, `k_B`, `N_A`, `R_gas`, `eps0`, `mu0`, `m_e`, `m_p`, `q_e`, `sigma_sb`) into the unit/dimensional solver so expressions like `m_e * c^2 to MeV` and `h * c / (532 nm) to eV` evaluate dimensionally with clear variable-vs-constant disambiguation in the live preview.
- [ ] Support percentage arithmetic (`20%` → `0.2`, `100 + 10%` → `110`, `250 - 15%` → `212.5`) consistently in plain and LaTeX inputs, rendering the expanded interpretation in the live preview so relative additions/subtractions are transparent.
- [ ] Support inline integer base literals (`0xFF`, `0b1010`, `0o755`) in plain arithmetic alongside `to hex` / `to bin` / `to oct`.
- [ ] Support inline bitwise operators for mixed arithmetic + bit-level expressions: `bitand`, `bitor`, `bitxor`, `bitnot`, `<<`, `>>`, plus plain-mode `&` / `|` / `~` (safely disambiguated from LaTeX `|x|` absolute value and matrix/cases `&` column separators) evaluated across integer operands and cross-checked across engines.
- [ ] Support arbitrary-precision numerical evaluation (`N(expr, digits)` and a configurable display/approximation digit count) routed cleanly to Woxi/Sage/Giac arbitrary-precision evaluation and preserved beyond `f64` string limits.
- [ ] Add unit tests covering dimensional constant calculations, additive/subtractive `%` expressions, mixed-base + bitwise arithmetic, and arbitrary-precision `N(pi, 50)`.

---

## Task 9 — Simple Text-Based Date & Time Arithmetic

Support offline calendar date and time arithmetic in plain text inputs with a user-configurable date format.

- [ ] Add a configurable input/display date format preference (e.g., ISO `YYYY-MM-DD`, US `MM/DD/YYYY`, EU `DD/MM/YYYY`, optional `HH:MM[:SS]` and numeric/UTC offsets) in calculator settings (`panel.rs` / persisted config).
- [ ] Disambiguate date literals (such as `2026-12-29` under ISO mode) cleanly from ordinary subtraction (`2026 - 12 - 29`) based on format matching and delimiter shape without breaking arithmetic.
- [ ] Support `now` / `today`, date + duration (`2026-12-29 + 45 days`, `2026-12-29 + 3 weeks`), date differences (`2027-01-01 - 2026-12-29` → `3 days`), and local/UTC offset conversions (`... to UTC`) offline using pure calendar math (no network calls).
- [ ] Add unit tests covering ISO/US/EU date parsing, leap years, duration addition/subtraction, date subtraction vs integer subtraction, and timezone offset conversions.

---

## Task 10 — Built-In Statistics, Finance & Number-Theory Function Libraries

Expose domain functions directly inside the main calculator rather than requiring users to switch to separate tabs.

- [ ] **Statistics & Distributions:** Add `median`, `mode`, `stdev` / `std`, `cov`, `corr`, `linreg`, `normpdf` / `normcdf`, `binompdf` / `binomcdf`, `poissonpdf` / `poissoncdf`, and `quantile` / `percentile` (accepting vectors/lists or variadic arguments).
- [ ] **Finance / Economics:** Add `pmt`, `fv`, `pv`, `nper`, `rate`, `npv`, `irr`, and compound-interest / effective-rate helpers cleanly on the AST and workers.
- [ ] **Number Theory & Combinatorics:** Add `perm` (`nPr`), `comb` (`nCr`), `isprime`, `nextprime`, `primefactors` / `factorint`, `totient` (`phi`), `modpow`, and `modinv` with cross-engine voting and `check.rs` verification where applicable.
- [ ] Update the calculator Syntax guide (`calculator.rs`) and add unit tests covering each function group across edge cases (empty lists, negative rates, non-prime/coprime inputs).

---

## Task 11 — Parametric, Polar & 3D Surface Plotting

Extend `crates/clip-workbench/src/tools/calculator/plot.rs` (and `plot/` submodules) beyond 2D Cartesian `y = f(x)` curves.

- [ ] **2D Parametric plots:** Support `plot (cos(t), sin(t)), t=0..2*pi` (and LaTeX equivalents) with live parameter sliders (`plot (a*cos(t), b*sin(t))`) and `onplot` overlay compatibility.
- [ ] **2D Polar plots:** Support `plot polar 1 + cos(theta)` / `plot r = 1 + cos(theta)` with polar gridguides, angular domain defaults (`0..2*pi`), and polar hover readout `(r, θ)` alongside Cartesian `(x, y)`.
- [ ] **3D Surface plots:** Support `plot3d sin(x)*cos(y)` / `plot z = x^2 - y^2` with bounded off-thread/cached mesh sampling, interactive orbit + zoom controls, color-mapped height/contours, and live parameter sliders.
- [ ] Keep mesh/curve evaluation bounded and responsive during slider drags and add unit tests in `plot.rs` covering parametric, polar, and 3D command parsing, domain defaults, bounds checks, and parameter slider extraction.
