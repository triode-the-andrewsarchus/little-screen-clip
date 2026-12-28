# Calculator LaTeX Input Review — Fix Task List

Follow-up fixes from deep code, safety, UI/UX, and engine review of the calculator LaTeX input implementation on branch `feat/calculator-latex-input`.

- [x] **Task 1 — Fix UTF-8 slicing panics and `giac` integer overflow**
  - [crates/clip-workbench/src/tools/calculator/latex/mod.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/mod.rs): Advance by `ch.len_utf8()` in `split_plot_command` so Unicode whitespace (`\u{00A0}`, `\u{2009}`) never panics.
  - [crates/clip-workbench/src/tools/calculator.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator.rs): Truncate lowered summary by Unicode scalar count instead of raw byte index `&lowered[..72]`.
  - [crates/clip-workbench/src/tools/calculator/latex/parser.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/parser.rs): Fix `span_or_eof()` to use `char_indices().next_back()` instead of `end.saturating_sub(1)`.
  - [crates/clip-calc-engines/src/giac.rs](file:///home/vcarlson/little-screen-clip/crates/clip-calc-engines/src/giac.rs): Use `b.checked_sub(a)` for indexed range bounds.

- [x] **Task 2 — Bound `check::value` step budget and cache live numeric preview**
  - [crates/clip-workbench/src/tools/calculator/check.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/check.rs): Thread shared `&mut usize` step budget (`4096`) through `value_with` and `eval_cond` so nested `\sum`/`\prod` cannot freeze the UI thread or plotter.
  - [crates/clip-workbench/src/tools/calculator.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator.rs): Store `numeric_val: Option<f64>` in `CachedAnalysis` instead of recomputing every frame, and track `scope_version: u64` so variable rebindings invalidate the cache.

- [x] **Task 3 — Enforce shared recursion & node budgets across sub-parsers and `subst_ast`**
  - [crates/clip-workbench/src/tools/calculator/latex/parser.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/parser.rs): Share `(depth, &mut nodes)` across all `Parser` instances, guard `parse_primary`, `parse_unary`, `parse_power`, `parse_braced_expr`, and `parse_bool_not`, bound `subst_ast` against `MAX_NODES`, and remove dead `in_integral_num`.

- [x] **Task 4 — Guard Woxi indexed ranges and clean up duplicate limit match arms**
  - [crates/clip-calc-engines/src/woxi.rs](file:///home/vcarlson/little-screen-clip/crates/clip-calc-engines/src/woxi.rs): Validate integer bounds and caps (`64` / `32` / `10`) before emitting `Table` expansions, and remove duplicate dead `"limit"` match arms in `woxi.rs` and [giac.rs](file:///home/vcarlson/little-screen-clip/crates/clip-calc-engines/src/giac.rs).

- [x] **Task 5 — Fix Sage worker regressions (`min`/`max`/`len`, `to_set`, variable validation)**
  - [crates/clip-workbench/src/tools/calculator/sage_worker.py](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/sage_worker.py): Restore `min`/`max`/`len` in `OPS`, replace `isinstance(val, sa.Set_object)` in `to_set`, and guard `answer()` sampling with `is_variable(request["variable"])`.

- [x] **Task 6 — Fix parser & highlighter correctness (`\sin\left(x\right)`, `\Gamma`, `\oint` var mismatch, trailing `\`)**
  - [crates/clip-workbench/src/tools/calculator/latex/parser.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/parser.rs): Consume `\left`/`\bigl`/`\Bigl`/`\biggl`/`\Biggl` before `parse_sized_delimiter`, distinguish `\Gamma(...)` from ambiguous bare `\Gamma`, and flag mismatched `\oint_{|z|=1} ... dw`.
  - [crates/clip-workbench/src/tools/calculator/latex/highlight.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/highlight.rs): Skip red wrapping on slices ending with an unescaped trailing `\`.

- [x] **Task 7 — Polish Calculator & Live Preview UI/UX**
  - [crates/clip-studios/src/diagram_preview.rs](file:///home/vcarlson/little-screen-clip/crates/clip-studios/src/diagram_preview.rs): Wrap `show_live_equation` in horizontal `ScrollArea` with readable minimum scale instead of hiding wide equations.
  - [crates/clip-workbench/src/tools/calculator.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator.rs): Clear `prompt_preview` on submit and leaving LaTeX mode, deduplicate the mode toggle with fixed button width and natural left-to-right Tab order, reserve minimum preview height to prevent vertical layout jump, suppress duplicate top errors, and clear `self.error` on `recall()`.

- [x] **Task 8 — Split monolithic `latex/parser.rs` & finalize verification**
  - Split `crates/clip-workbench/src/tools/calculator/latex/parser.rs` into `parser.rs`, `integrals.rs`, and `environments.rs`.
  - Add `is_variable` parity unit test in [expression.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/expression.rs) and verify full formatting, tests, binaries, and Clippy.

## Round 2 Review Findings

- [x] **Task 9 — Handle dummy `i`/`e` loop variables in `sum`/`product` on Sage and Giac**
  - [crates/clip-workbench/src/tools/calculator/sage_worker.py](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/sage_worker.py): Intercept `sum`/`product` before eager child evaluation so dummy loop variables `i`/`e` are bound as symbolic variables instead of `sa.I`/`sa.e`.
  - [crates/clip-calc-engines/src/giac.rs](file:///home/vcarlson/little-screen-clip/crates/clip-calc-engines/src/giac.rs): Rename dummy `i`/`e` loop variables in `sum`/`product` (matching [woxi.rs](file:///home/vcarlson/little-screen-clip/crates/clip-calc-engines/src/woxi.rs)) so Giac does not treat them as imaginary `i` or `exp(1)`.

- [x] **Task 10 — Respect bound variables in `Scope::resolve`**
  - [crates/clip-workbench/src/tools/calculator/expression.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/expression.rs): Track shadowed binder names in `Scope::resolve` for `integrate`/`integral`/`nintegrate`, `sum`/`product`, `indexed_*`, `limit`, `diff`/`derivative`, `solve`, and `plot` so user-defined variables (e.g. `x = 5`) do not overwrite bound variables.

- [x] **Task 11 — Fix `plot::measure::bind` for `piecewise`, `sum`, and `product`**
  - [crates/clip-workbench/src/tools/calculator/plot/measure.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/plot/measure.rs): Do not bind reserved atoms (`otherwise`, `true`, `false`) or bound loop variables in `sum`/`product` as numeric slider parameters.

- [x] **Task 12 — Respect variable shadowing in AST substitution**
  - [crates/clip-calc-engines/src/woxi.rs](file:///home/vcarlson/little-screen-clip/crates/clip-calc-engines/src/woxi.rs), [crates/clip-calc-engines/src/giac.rs](file:///home/vcarlson/little-screen-clip/crates/clip-calc-engines/src/giac.rs), [crates/clip-workbench/src/tools/calculator/sage_worker.py](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/sage_worker.py), and [crates/clip-workbench/src/tools/calculator/latex/parser.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/parser.rs): Stop `subst_expr` / `subst_ast` from substituting into inner binders that re-bind the same variable name.

- [x] **Task 13 — Extract non-`x` variables in `Expr::variable()`**
  - [crates/clip-workbench/src/tools/calculator/expression.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/expression.rs): Fall back to the first free variable (`first_variable`) instead of hardcoding `"x"` so symbolic sampling, cross-engine voting, and `Row::reference()` work for Greek and non-`x` expressions.

- [x] **Task 14 — Fix `#row` / `ans` round-tripping for LaTeX-generated ASTs**
  - [crates/clip-workbench/src/tools/calculator/expression.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/expression.rs) and [crates/clip-workbench/src/tools/calculator/math.pest](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/math.pest): Serialize empty sets (`set()`), empty lists (`[]`), and one-sided limit directions cleanly so `expression::parse` can round-trip them (and avoid hitting low operator/paren limits on expanded references).

- [x] **Task 15 — Fix LaTeX transpose & bound-matrix inverse handling**
  - [crates/clip-workbench/src/tools/calculator/latex/parser.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/parser.rs): Guard `^T` / `^\top` against turning scalar powers like `e^T` or `2^T` into `transpose(...)`, and support `A^{-1}` when `A` is a previously bound matrix variable.

- [x] **Task 16 — Clean up minor engine inconsistencies in Woxi and Sage**
  - [crates/clip-calc-engines/src/woxi.rs](file:///home/vcarlson/little-screen-clip/crates/clip-calc-engines/src/woxi.rs): Remove unreachable `"sum" | "product"` arm, include 4-arg `"integral"`, and avoid matching `"GCD["` with `contains("D[")`.
  - [crates/clip-workbench/src/tools/calculator/sage_worker.py](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/sage_worker.py): Reject non-integer indexed bounds instead of truncating via `int(...)`, and validate `limit` child arity/variable before unpacking.

- [x] **Task 17 — Move `panel.rs` history file I/O off the UI thread**
  - [crates/clip-workbench/src/tools/calculator/panel.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/panel.rs): Offload `calculator-history.json` load and writes to bounded background jobs instead of blocking the UI thread.

- [x] **Task 18 — Replace hardcoded `444.` px toolbar width subtraction**
  - [crates/clip-workbench/src/tools/calculator.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator.rs): Measure or dynamically reserve the toolbar button strip width instead of hardcoding `444.` px while preserving left-to-right Tab order.

- [x] **Task 19 — Fix plot wheel scroll hijacking and offload heavy plot resampling**
  - [crates/clip-workbench/src/tools/calculator/plot/scale.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/plot/scale.rs): Require a modifier key or click-to-focus before hijacking mouse-wheel scrolling from the tape `ScrollArea`.
  - [crates/clip-workbench/src/tools/calculator/plot.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/plot.rs) and [crates/clip-workbench/src/tools/calculator/plot/measure.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/plot/measure.rs): Bound or offload expensive resampling and Simpson integration when plotting complex expressions like `\sum`/`\prod`.

- [x] **Task 20 — Polish Tools panel rough edges**
  - [crates/clip-workbench/src/tools/calculator/panel.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/panel.rs): Support `e`, `sin`, `cos`, `sqrt`, `abs`, and `ln` plus `char_limit` in Complex Plane transforms; honor `a.warning` and preserve `x ∈ { ... }` root formatting in `Format::decimal`; prevent empty-tape autofocus from stealing focus on Enter in Complex Plane inputs; add `id_salt` to History and Constants `ScrollArea`s.

## Round 3 Review Findings

- [x] **Task 21 — Fix sized delimiters for multi-arg calls, bracket lists, mismatched closers, and norms**
  - [crates/clip-workbench/src/tools/calculator/latex/parser.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/parser.rs): Support comma-separated arguments in `\left(...\right)` function calls (`\gcd\left(12, 18\right)`), comma-separated lists in `\left[...\right]`, verify matching closing delimiters in `consume_right_delimiter`, and distinguish vector/matrix norms `\left\|v\right\|` from scalar `abs`.

- [x] **Task 22 — Fix integral parser ordering, factor-preceded differential fractions, and circle contours**
  - [crates/clip-workbench/src/tools/calculator/latex/integrals.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/integrals.rs): Support differential-first and inline-division integrals (`\int dx / x`, `\int \mathrm{d}x\,x^2`), allow `try_parse_differential_frac` after multiplicative factors (`2\frac{dx}{x}`), reject reserved/uppercase differential variables (`dA`, `di`, `de`), and accept `|c - z| = r` in `extract_circle_center`.

- [x] **Task 23 — Fix `cases` parenthesized boolean conditions, non-final `otherwise`, and row spacing**
  - [crates/clip-workbench/src/tools/calculator/latex/environments.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/environments.rs): Support parenthesized boolean groups (`(x < 0 \lor x > 1)`, `\lnot (x < 0)`), diagnose non-final `otherwise` rows in `parse_cases`, and skip optional row-spacing brackets like `\\[4pt]` in `split_env_rows`.

- [x] **Task 24 — Align `onplot`, `"Use result"` follow-ups, and command/delimiter splitting with LaTeX mode**
  - [crates/clip-workbench/src/tools/calculator.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator.rs) and [crates/clip-workbench/src/tools/calculator/latex/mod.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/mod.rs): Recognize `onplot` in live LaTeX analysis so `onplot \frac{x^2}{2}` previews cleanly, emit LaTeX-compatible follow-ups when `input_mode == Latex`, make `split_plot_command`/`split_solve_command` case-insensitive (and accept `plot(...)`), and avoid stripping outer `$` across multiple `$a$ + $b$` segments in `unwrap_delimiters`.

- [x] **Task 25 — Fix bare-pipe `|...|` implicit multiplication and nested-bar detection**
  - [crates/clip-workbench/src/tools/calculator/latex/parser.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/parser.rs): Include `TokenKind::Pipe` in `starts_implicit_factor` (`2|\alpha|`, `|\alpha||\beta|`) and fix nested bare `|` ambiguity detection (`||x| - 1|` vs adjacent `|a||b|`).

- [x] **Task 26 — Fix function/operator parser hints, empty args, `\log^2_2`, and membership diagnostics**
  - [crates/clip-workbench/src/tools/calculator/latex/parser.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/parser.rs) and [crates/clip-workbench/src/tools/calculator/latex/symbols.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/symbols.rs): Align inverse hyperbolic hints (`\arcsinh`/`\arccosh`/`\arctanh`) with supported functions, diagnose empty `\sin()`, allow `\log^2_2(x)` script order, recognize unslashed `sin\left(x\right)`, use LaTeX names (`\cup`, `\oplus`) in `parse_set_op` errors, emit a missing-body diagnostic in `\sum_{i\in\{1,2\}}`, and check `p.at_eof()` in `parse_finite_set_elements`.

- [x] **Task 27 — Guard `\\` row breaks in `highlight.rs`**
  - [crates/clip-workbench/src/tools/calculator/latex/highlight.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/highlight.rs): Reject spans containing `\\` in `has_balanced_delimiters` so red highlights cannot break multi-row `cases`/`pmatrix` rendering.

- [x] **Task 28 — Fix out-of-order binding updates, complex/matrix/set voting, card selection, and `insert_constant`**
  - [crates/clip-workbench/src/tools/calculator.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator.rs) and [crates/clip-workbench/src/tools/calculator/check.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/check.rs): Prevent older slow rows in `Calculator::poll` from overwriting newer `scope.vars` bindings, support complex/matrix/set equivalence in `check::agree`, render `primary_result()` in `Row::card` when available, and clear `self.error`/`self.history` in `insert_constant`.

## Round 4 Review Findings

- [ ] **Task 29 — Lex scientific notation (`1e-5`, `6.62607015e-34`) in LaTeX mode**
  - [crates/clip-workbench/src/tools/calculator/latex/lexer.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/lexer.rs): Parse optional `[eE][+-]?\d+` exponents on numeric literals so constants from Tools → Constants do not silently parse as multiplication by Euler's `e`.

- [ ] **Task 30 — Check `p.at_eof()` in `parse_slice`, `parse_frac`, and `try_parse_choose`**
  - [crates/clip-workbench/src/tools/calculator/latex/parser.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/parser.rs): Emit diagnostics on unconsumed trailing tokens inside braced slices (`\frac{1, 2}{3}`, `\sqrt{4, 9}`, `\binom{5, 1}{2}`, `{5, 6 \choose 2}`, bounds, matrix cells) instead of silently dropping them.

- [ ] **Task 31 — Fix plain-mode `plot` variable detection for `exp`/`max`**
  - [crates/clip-workbench/src/tools/calculator/expression.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/expression.rs): Replace substring `body.contains('x')` with an AST variable check (`contains_var(&expr, "x")`) so `plot exp(t)` and `plot max(t, 0)` plot against `t` instead of `x`.

- [ ] **Task 32 — Prevent `egui_plot` viewport bounds leaking across `"Clear tape"`**
  - [crates/clip-workbench/src/tools/calculator/plot.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/plot.rs) and [crates/clip-workbench/src/tools/calculator.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator.rs): Include a monotonic plot/tape generation in `Plot::new(...)` so cleared plot IDs do not inherit stale `PlotMemory` bounds.

- [ ] **Task 33 — Fix Sage worker symbolic `min`/`max`, `list` matrix methods, general `piecewise`, and `limit(` warnings**
  - [crates/clip-workbench/src/tools/calculator/sage_worker.py](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/sage_worker.py): Use symbolic-safe `min`/`max` (e.g. `sa.min_symbolic`/`sa.max_symbolic` when arguments are symbolic), coerce Python `list`s via `to_matrix` before calling matrix `METHODS`, support general piecewise conditions and error/warn when concrete `eval_piecewise` has no matching branch, and flag `"limit("` / `"+Infinity"` / `"-Infinity"` in `warning`.

- [ ] **Task 34 — Fix `check::simpson` removable endpoint holes, odd real roots, and derivative slope check**
  - [crates/clip-workbench/src/tools/calculator/check.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/check.rs): Bridge removable endpoint holes in `simpson` (`\int_0^1 \frac{\sin x}{x}\,dx`), evaluate odd integer roots of negative reals cleanly (`\sqrt[3]{-8}`, `plot \sqrt[3]{x}`), and harden `slopes` against high-frequency false mismatches.

- [ ] **Task 35 — Fix `decimal_output` spaceless complex numbers, Giac `nintegrate`, and `i`/`e` binders in calculus ops**
  - [crates/clip-calc-engines/src/lib.rs](file:///home/vcarlson/little-screen-clip/crates/clip-calc-engines/src/lib.rs): Handle spaceless complex floats (`1.5+2.3*i`) in `decimal_output`.
  - [crates/clip-calc-engines/src/giac.rs](file:///home/vcarlson/little-screen-clip/crates/clip-calc-engines/src/giac.rs), [crates/clip-calc-engines/src/woxi.rs](file:///home/vcarlson/little-screen-clip/crates/clip-calc-engines/src/woxi.rs), and [crates/clip-workbench/src/tools/calculator/sage_worker.py](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/sage_worker.py): Support `nintegrate` in Giac and rename bound `i`/`e` variables in `limit`/`integrate`/`diff`.

- [ ] **Task 36 — Fix unary `+` bare args, expression `degrees()`, scrolling tape equations, and preview max height**
  - [crates/clip-workbench/src/tools/calculator/latex/parser.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/parser.rs): Accept unary `+` in `parse_bare_function_arg` (`\sin +x`).
  - [crates/clip-workbench/src/tools/calculator/expression.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/expression.rs): Support variable and parenthesized degree arguments (`sin(x°)`, `sin((30+15)°)`) in plain-mode `degrees()`.
  - [crates/clip-studios/src/diagram_preview.rs](file:///home/vcarlson/little-screen-clip/crates/clip-studios/src/diagram_preview.rs) and [crates/clip-workbench/src/tools/calculator.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator.rs): Allow wide tape equations to scroll horizontally instead of dropping back to `a.plain`, and cap `calculator_latex_preview` panel `max_height`.
