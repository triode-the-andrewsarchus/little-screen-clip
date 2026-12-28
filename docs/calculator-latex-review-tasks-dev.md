# Calculator LaTeX Input Review — Fix Task List

Follow-up fixes from deep code, safety, UI/UX, and engine review of the calculator LaTeX input implementation on branch `feat/calculator-latex-input`.

- [x] **Task 1 — Fix UTF-8 slicing panics and `giac` integer overflow**
  - [crates/clip-workbench/src/tools/calculator/latex/mod.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/mod.rs): Advance by `ch.len_utf8()` in `split_plot_command` so Unicode whitespace (`\u{00A0}`, `\u{2009}`) never panics.
  - [crates/clip-workbench/src/tools/calculator.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator.rs): Truncate lowered summary by Unicode scalar count instead of raw byte index `&lowered[..72]`.
  - [crates/clip-workbench/src/tools/calculator/latex/parser.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/parser.rs): Fix `span_or_eof()` to use `char_indices().next_back()` instead of `end.saturating_sub(1)`.
  - [crates/clip-calc-engines/src/giac.rs](file:///home/vcarlson/little-screen-clip/crates/clip-calc-engines/src/giac.rs): Use `b.checked_sub(a)` for indexed range bounds.

- [ ] **Task 2 — Bound `check::value` step budget and cache live numeric preview**
  - [crates/clip-workbench/src/tools/calculator/check.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/check.rs): Thread shared `&mut usize` step budget (`4096`) through `value_with` and `eval_cond` so nested `\sum`/`\prod` cannot freeze the UI thread or plotter.
  - [crates/clip-workbench/src/tools/calculator.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator.rs): Store `numeric_val: Option<f64>` in `CachedAnalysis` instead of recomputing every frame, and track `scope_version: u64` so variable rebindings invalidate the cache.

- [ ] **Task 3 — Enforce shared recursion & node budgets across sub-parsers and `subst_ast`**
  - [crates/clip-workbench/src/tools/calculator/latex/parser.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/parser.rs): Share `(depth, &mut nodes)` across all `Parser` instances, guard `parse_primary`, `parse_unary`, `parse_power`, `parse_braced_expr`, and `parse_bool_not`, bound `subst_ast` against `MAX_NODES`, and remove dead `in_integral_num`.

- [ ] **Task 4 — Guard Woxi indexed ranges and clean up duplicate limit match arms**
  - [crates/clip-calc-engines/src/woxi.rs](file:///home/vcarlson/little-screen-clip/crates/clip-calc-engines/src/woxi.rs): Validate integer bounds and caps (`64` / `32` / `10`) before emitting `Table` expansions, and remove duplicate dead `"limit"` match arms in `woxi.rs` and [giac.rs](file:///home/vcarlson/little-screen-clip/crates/clip-calc-engines/src/giac.rs).

- [ ] **Task 5 — Fix Sage worker regressions (`min`/`max`/`len`, `to_set`, variable validation)**
  - [crates/clip-workbench/src/tools/calculator/sage_worker.py](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/sage_worker.py): Restore `min`/`max`/`len` in `OPS`, replace `isinstance(val, sa.Set_object)` in `to_set`, and guard `answer()` sampling with `is_variable(request["variable"])`.

- [ ] **Task 6 — Fix parser & highlighter correctness (`\sin\left(x\right)`, `\Gamma`, `\oint` var mismatch, trailing `\`)**
  - [crates/clip-workbench/src/tools/calculator/latex/parser.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/parser.rs): Consume `\left`/`\bigl`/`\Bigl`/`\biggl`/`\Biggl` before `parse_sized_delimiter`, distinguish `\Gamma(...)` from ambiguous bare `\Gamma`, and flag mismatched `\oint_{|z|=1} ... dw`.
  - [crates/clip-workbench/src/tools/calculator/latex/highlight.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/latex/highlight.rs): Skip red wrapping on slices ending with an unescaped trailing `\`.

- [ ] **Task 7 — Polish Calculator & Live Preview UI/UX**
  - [crates/clip-studios/src/diagram_preview.rs](file:///home/vcarlson/little-screen-clip/crates/clip-studios/src/diagram_preview.rs): Wrap `show_live_equation` in horizontal `ScrollArea` with readable minimum scale instead of hiding wide equations.
  - [crates/clip-workbench/src/tools/calculator.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator.rs): Clear `prompt_preview` on submit and leaving LaTeX mode, deduplicate the mode toggle with fixed button width and natural left-to-right Tab order, reserve minimum preview height to prevent vertical layout jump, suppress duplicate top errors, and clear `self.error` on `recall()`.

- [ ] **Task 8 — Split monolithic `latex/parser.rs` & finalize verification**
  - Split `crates/clip-workbench/src/tools/calculator/latex/parser.rs` into `parser.rs`, `integrals.rs`, and `environments.rs`.
  - Add `is_variable` parity unit test in [expression.rs](file:///home/vcarlson/little-screen-clip/crates/clip-workbench/src/tools/calculator/expression.rs) and verify full formatting, tests, binaries, and Clippy.
