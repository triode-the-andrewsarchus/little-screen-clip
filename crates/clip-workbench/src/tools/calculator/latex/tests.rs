use super::*;
use crate::tools::calculator::check;

fn compile_ok(input: &str) -> Expr {
    compile(input, &Scope::default())
        .unwrap_or_else(|e| panic!("Expected Ok for '{input}', got {e:?}"))
        .expr
}

fn eval_num(input: &str) -> f64 {
    let expr = compile_ok(input);
    check::value(&expr, "", 0.0)
        .unwrap_or_else(|| panic!("Expected numeric value for '{input}', AST={expr:?}"))
}

fn assert_diag(input: &str, kind: DiagnosticKind) {
    let diags = compile(input, &Scope::default())
        .err()
        .unwrap_or_else(|| panic!("Expected diagnostic {kind:?} for '{input}', got Ok"));
    assert!(
        diags.iter().any(|d| d.kind == kind),
        "Expected {kind:?} in {diags:?} for '{input}'"
    );
}

#[test]
fn auto_detection_distinguishes_latex_from_plain_inputs() {
    for tex in [
        r"\frac{1}{2}",
        r"x^{2} + 1",
        r"a_{1} + b_{2}",
        r"$\alpha + \beta$",
        r"\[ \int_0^1 x\,dx \]",
        r"\begin{cases} x & x \ge 0 \\ -x & \text{otherwise} \end{cases}",
        r"plot \frac{\sin x}{x}",
    ] {
        assert!(looks_like_latex(tex), "should detect latex: {tex}");
    }
    for plain in [
        "2 + 2",
        "sin(30°)",
        "diff sin(x^2) wrt x",
        "det [1 2; 3 4]",
        "x^2 + 1",
    ] {
        assert!(!looks_like_latex(plain), "should stay plain: {plain}");
    }
}

#[test]
fn greek_variables_subscripts_constants_and_degrees_parse() {
    let e = compile_ok(r"\alpha + \beta_1 + \theta^2 - \pi");
    assert_eq!(e.source(), "(((alpha+beta1)+(theta^2))-pi)");

    let deg = eval_num(r"\sin(30^\circ)");
    assert!((deg - 0.5).abs() < 1e-10, "{deg}");

    let g = compile_ok(r"\Gamma(5)");
    assert_eq!(g.source(), "gamma(5)");

    let x_sub = compile_ok(r"x_{12} + \Omega_0");
    assert_eq!(x_sub.source(), "(x12+Omega0)");
}

#[test]
fn requested_mathematical_constructs_lower_cleanly() {
    // Roots, binomial, factorial, sum, prod
    assert!((eval_num(r"\sqrt[3]{27}") - 3.0).abs() < 1e-10);
    assert!((eval_num(r"\binom{5}{2}") - 10.0).abs() < 1e-10);
    assert!((eval_num(r"{5 \choose 2}") - 10.0).abs() < 1e-10);
    assert!((eval_num(r"\sum_{i=1}^{4} i^2") - 30.0).abs() < 1e-10);
    assert!((eval_num(r"\prod_{i=1}^{4} i") - 24.0).abs() < 1e-10);

    // Limits including one-sided and infinity
    assert_eq!(
        compile_ok(r"\lim_{x \to 0^+} \frac{|x|}{x}").source(),
        "limit((abs(x)/x),(x==0),from_above)"
    );
    assert_eq!(
        compile_ok(r"\lim_{x \to 0^-} \frac{|x|}{x}").source(),
        "limit((abs(x)/x),(x==0),from_below)"
    );
    assert_eq!(
        compile_ok(r"\lim_{n \to \infty} \frac{1}{n}").source(),
        "limit((1/n),(n==oo))"
    );

    // Integrals: 1D, fraction differential, iterated, iint box, iiint box, contour
    assert_eq!(
        compile_ok(r"\int_0^1 \frac{dx}{1+x^2}").source(),
        "integrate((1/(1+(x^2))),x,0,1)"
    );
    assert_eq!(
        compile_ok(r"\int_0^1 \int_0^2 x y \, dy \, dx").source(),
        "integrate(integrate((x*y),y,0,2),x,0,1)"
    );
    assert_eq!(
        compile_ok(r"\iint_{[0,1]\times[0,2]} (x + y) \, dx \, dy").source(),
        "integrate(integrate((x+y),x,0,1),y,0,2)"
    );
    assert_eq!(
        compile_ok(r"\iiint_{[0,1]\times[0,1]\times[0,1]} x y z \, dx \, dy \, dz").source(),
        "integrate(integrate(integrate(((x*y)*z),x,0,1),y,0,1),z,0,1)"
    );
    let contour = compile_ok(r"\oint_{|z|=1} \frac{1}{z} \, dz");
    assert_eq!(contour.0, "integrate");
    assert_eq!(contour.1[1].0, "t");

    // Piecewise with chained inequality and otherwise
    let pw = compile_ok(
        r"\begin{cases} 0 & x < 0 \\ x^2 & 0 \le x < 2 \\ 4 & \text{otherwise} \end{cases}",
    );
    assert_eq!(pw.0, "piecewise");
    assert_eq!(check::value(&pw, "x", -1.0), Some(0.0));
    assert_eq!(check::value(&pw, "x", 1.5), Some(2.25));
    assert_eq!(check::value(&pw, "x", 3.0), Some(4.0));

    // Sets, unions, intersections, direct sums, tensor products
    assert_eq!(
        compile_ok(r"\{1, 2\} \cup \{2, 3\}").source(),
        "union(set(1,2),set(2,3))"
    );
    assert_eq!(
        compile_ok(r"\bigcup_{i=1}^{3} \{i, i+1\}").source(),
        "indexed_union(set(i,(i+1)),i,1,3)"
    );
    assert_eq!(
        compile_ok(r"\bigcap_{i=1}^{2} \{i, i+1\}").source(),
        "indexed_intersect(set(i,(i+1)),i,1,2)"
    );
    assert_eq!(
        compile_ok(
            r"\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix} \oplus \begin{pmatrix} 5 \end{pmatrix}"
        )
        .0,
        "direct_sum"
    );
    assert_eq!(
        compile_ok(r"\bigoplus_{i=1}^{2} \begin{pmatrix} i \end{pmatrix}").0,
        "indexed_direct_sum"
    );
    assert_eq!(
        compile_ok(r"\bigotimes_{i=1}^{2} \begin{pmatrix} i & 1 \\ 0 & i \end{pmatrix}").0,
        "indexed_tensor_product"
    );
    assert_eq!(
        compile_ok(r"\begin{vmatrix} 1 & 2 \\ 3 & 4 \end{vmatrix}").0,
        "det"
    );
}

#[test]
fn ambiguous_and_underspecified_latex_produces_red_highlights_and_blocks_compile() {
    let cases = [
        (r"\sin^{-1} x", r"\sin^{-1}"),
        (r"xy + 1", "xy"),
        (r"\sin a/b", r"\sin a/b"),
        (r"\sin x y", r"\sin x y"),
        (r"f(x) + 1", "f(x)"),
        (r"\int x^2", r"\int"),
        (r"\iint_D x \, dx \, dy", "D"),
        (r"\oint_C z \, dz", "C"),
        (r"1 \oplus 2", r"\oplus"),
        (r"\unknowncmd + 1", r"\unknowncmd"),
    ];
    for (src, expected_red) in cases {
        let analysis = analyze(src, &Scope::default());
        assert!(
            !analysis.diagnostics.is_empty(),
            "expected diagnostic for '{src}'"
        );
        assert!(
            analysis.compiled.is_none(),
            "ambiguous input '{src}' must not compile"
        );
        assert!(
            analysis.display_tex.contains(r"{\color{red}{"),
            "expected red color wrapper in '{}' for '{src}'",
            analysis.display_tex
        );
        assert!(
            analysis.display_tex.contains(expected_red),
            "expected highlighted slice '{expected_red}' in '{}' for '{src}'",
            analysis.display_tex
        );
        assert!(compile(src, &Scope::default()).is_err());
    }
}

#[test]
fn valid_binding_plot_and_roundtrip_resolve_work() {
    let mut scope = Scope::default();
    let bind_a = compile(r"\alpha = \frac{\sqrt{5}+1}{2}", &scope).unwrap();
    assert_eq!(bind_a.binding.as_deref(), Some("alpha"));
    scope.vars.insert("alpha".into(), bind_a.expr.source());

    let use_a = compile(r"\alpha^2 - \alpha - 1", &scope).unwrap();
    let val = check::value(&use_a.expr, "", 0.0).unwrap();
    assert!(val.abs() < 1e-10, "golden ratio identity gave {val}");

    let plot = compile(r"plot \frac{\sin x}{x}, x=-\pi..\pi", &scope).unwrap();
    assert_eq!(plot.expr.0, "plot");
}

#[test]
fn unicode_whitespace_and_multibyte_eof_do_not_panic() {
    let scope = Scope::default();
    for plot_src in [
        "plot \\sin(x)\u{00A0}x=-\\pi..\\pi",
        "plot \\sin(x)\u{2009}x=0..1",
    ] {
        let p = compile(plot_src, &scope).unwrap();
        assert_eq!(p.expr.0, "plot", "{plot_src}");
    }
    for eof_src in ["1 + %π", r"\sin(30°", r"x^2 + \, %π"] {
        let analysis = analyze(eof_src, &scope);
        assert!(!analysis.diagnostics.is_empty(), "{eof_src}");
        assert!(analysis.compiled.is_none(), "{eof_src}");
        for d in &analysis.diagnostics {
            assert!(eof_src.is_char_boundary(d.span.start), "{eof_src}");
            assert!(eof_src.is_char_boundary(d.span.end), "{eof_src}");
        }
    }
}

#[test]
fn nested_sums_abort_quickly_within_step_budget() {
    let expr = compile_ok(r"\sum_{i=1}^{256}\sum_{j=1}^{256}\sum_{k=1}^{256} 1");
    assert_eq!(check::value(&expr, "", 0.0), None);
}

#[test]
fn deep_nesting_and_membership_explosion_hit_shared_budgets() {
    let scope = Scope::default();

    let deep_frac = format!("{}1{}", r"\frac{1}{".repeat(150), "}".repeat(150));
    let a1 = analyze(&deep_frac, &scope);
    assert!(a1.compiled.is_none());
    assert!(
        a1.diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::Unsupported),
        "{:?}",
        a1.diagnostics
    );

    let deep_parens = format!("{}x{}", "(".repeat(150), ")".repeat(150));
    let a2 = analyze(&deep_parens, &scope);
    assert!(a2.compiled.is_none());
    assert!(
        a2.diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::Unsupported),
        "{:?}",
        a2.diagnostics
    );

    let deep_neg = format!(
        r"\begin{{cases}} 1 & {} x > 0 \\ 0 & \text{{otherwise}} \end{{cases}}",
        r"\neg ".repeat(150)
    );
    let a3 = analyze(&deep_neg, &scope);
    assert!(a3.compiled.is_none());
    assert!(
        a3.diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::Unsupported),
        "{:?}",
        a3.diagnostics
    );

    let mut nested_mem = "a".to_owned();
    for _ in 0..8 {
        nested_mem = format!(r"\sum_{{a \in \{{1,2,3,4\}}}} ({nested_mem})");
    }
    let a4 = analyze(&nested_mem, &scope);
    assert!(a4.compiled.is_none());
    assert!(
        a4.diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::Unsupported),
        "{:?}",
        a4.diagnostics
    );
}

#[test]
fn sized_delimiters_gamma_contour_var_and_trailing_backslash_cases() {
    let scope = Scope::default();

    assert_eq!(compile_ok(r"\sin\left(x\right)").source(), "sin(x)");
    assert_eq!(
        compile_ok(r"\ln\left(\frac{1}{x}\right)").source(),
        "ln((1/x))"
    );
    assert_eq!(compile_ok(r"\Gamma\left(5\right)").source(), "gamma(5)");

    let bare_gamma = analyze(r"\Gamma + 1", &scope);
    assert!(bare_gamma.compiled.is_none());
    assert!(
        bare_gamma
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::Ambiguous)
    );

    let contour_mismatch = analyze(r"\oint_{|z|=1} w \, dw", &scope);
    assert!(contour_mismatch.compiled.is_none());
    assert!(
        contour_mismatch
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::Ambiguous)
    );

    let trailing_bs = analyze(r"1 + \", &scope);
    assert!(trailing_bs.compiled.is_none());
    assert!(!trailing_bs.diagnostics.is_empty());
    assert!(!trailing_bs.display_tex.contains(r"\color{red}{\}"));

    let shadow_mem = compile_ok(r"\sum_{i \in \{1, 2\}} (i + \sum_{i=1}^3 i)");
    assert_eq!(shadow_mem.source(), "((1+sum(i,i,1,3))+(2+sum(i,i,1,3)))");
    assert!((check::value(&shadow_mem, "", 0.0).unwrap() - 15.0).abs() < 1e-12);
}

#[test]
fn transpose_guards_scalar_powers_and_recognizes_bound_matrix_inverse() {
    let mut scope = Scope::default();
    let mat = compile(r"\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}", &scope).unwrap();
    assert_eq!(
        compile(r"\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}^\top", &scope)
            .unwrap()
            .expr
            .0,
        "transpose"
    );

    scope.vars.insert("A".into(), mat.expr.source());
    scope.vars.insert("T".into(), "3".into());

    let inv = compile("A^{-1}", &scope).unwrap();
    assert_eq!(inv.expr.0, "inverse");

    let tr = compile("A^T", &scope).unwrap();
    assert_eq!(tr.expr.0, "transpose");

    let exp_t = compile("e^T", &scope).unwrap();
    assert_eq!(exp_t.expr.source(), "(e^3)");

    let two_t = compile("2^T", &scope).unwrap();
    assert_eq!(two_t.expr.source(), "(2^3)");
}

#[test]
fn sized_delimiters_support_multi_arg_calls_lists_matching_and_norms() {
    assert_eq!(
        compile_ok(r"\gcd\left(12, 18\right)").source(),
        "gcd(12,18)"
    );
    assert_eq!(compile_ok(r"\left[1, 2, 3\right]").source(), "[1,2,3]");
    assert_eq!(compile_ok(r"\left[\right]").source(), "[]");
    assert_eq!(compile_ok(r"\left\|-5\right\|").source(), "abs((-5))");

    assert_diag(r"\left(x\right]", DiagnosticKind::Incomplete);
    assert_diag(r"\left|x\right)", DiagnosticKind::Incomplete);
    assert_diag(r"\left\lfloor x\right\rceil", DiagnosticKind::Incomplete);
    assert_diag(r"\left\|[3, 4]\right\|", DiagnosticKind::Unsupported);
    assert_diag(
        r"\left\|\begin{pmatrix} 3 \\ 4 \end{pmatrix}\right\|",
        DiagnosticKind::Unsupported,
    );
}

#[test]
fn integral_differential_first_factor_frac_variable_validation_and_circle_contour() {
    assert_eq!(
        compile_ok(r"\int_1^2 dx / x").source(),
        "integrate((1/x),x,1,2)"
    );
    assert_eq!(
        compile_ok(r"\int_0^1 \mathrm{d}x\, x^2").source(),
        "integrate((x^2),x,0,1)"
    );
    assert_eq!(
        compile_ok(r"\int_1^2 2\frac{dx}{x}").source(),
        "integrate((2*(1/x)),x,1,2)"
    );

    assert!(compile(r"\int_0^1 x\,dA", &Scope::default()).is_err());
    assert!(compile(r"\int_0^1 x\,di", &Scope::default()).is_err());
    assert!(compile(r"\int_0^1 x\,de", &Scope::default()).is_err());

    let contour = compile_ok(r"\oint_{|2 - z|=1} z\,dz");
    assert_eq!(contour.0, "integrate");
    assert!(
        contour.source().contains("(2+"),
        "expected circle center 2 in contour lowering, got {}",
        contour.source()
    );
}

#[test]
fn cases_parenthesized_booleans_row_spacing_and_non_final_otherwise() {
    let grouped =
        compile_ok(r"\begin{cases} 1 & (x < 0 \lor x > 1) \\ 0 & \text{otherwise} \end{cases}");
    assert_eq!(
        grouped.source(),
        "piecewise(branch(1,or((x<0),(x>1))),branch(0,otherwise))"
    );

    let negated =
        compile_ok(r"\begin{cases} 1 & \lnot (x < 0) \\[4pt] -1 & \text{otherwise} \end{cases}");
    assert_eq!(
        negated.source(),
        "piecewise(branch(1,not((x<0))),branch((-1),otherwise))"
    );

    let expr_group =
        compile_ok(r"\begin{cases} x & (x + 1) < 2 \\[-0.5em] 0 & \text{otherwise} \end{cases}");
    assert_eq!(
        expr_group.source(),
        "piecewise(branch(x,((x+1)<2)),branch(0,otherwise))"
    );

    let mat = compile_ok(r"\begin{pmatrix} 1 & 2 \\[4pt] 3 & 4 \end{pmatrix}");
    assert_eq!(mat.source(), "matrix([[1,2],[3,4]])");

    assert_diag(
        r"\begin{cases} 0 & \text{otherwise} \\ 1 & x > 0 \end{cases}",
        DiagnosticKind::Unsupported,
    );
}

#[test]
fn onplot_command_splitting_and_delimiters_align_with_latex_mode() {
    let a = analyze(r"onplot \frac{x^2}{2}", &Scope::default());
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    assert_eq!(a.raw_tex, r"\frac{x^2}{2}");
    assert_eq!(
        a.compiled.unwrap().expr.source(),
        "plot(((x^2)/2),[x,(-pi),pi])"
    );

    let a2 = analyze(r"onplot #1, \sin(x)", &Scope::default());
    assert!(a2.diagnostics.is_empty(), "{:?}", a2.diagnostics);
    assert_eq!(a2.raw_tex, r"\sin(x)");

    assert_eq!(
        compile_ok(r"Plot \frac{x^2}{2}, x=-2..2").source(),
        "plot(((x^2)/2),[x,(-2),2])"
    );
    assert_eq!(
        compile_ok(r"plot(\sin(x), x=-\pi..\pi)").source(),
        "plot(sin(x),[x,(-pi),pi])"
    );
    assert_eq!(
        compile_ok(r"Solve x^2 - 1 = 0 FOR x").source(),
        "solve((((x^2)-1)==0),x)"
    );

    let multi_dollar = analyze("$a$ + $b$", &Scope::default());
    assert_eq!(multi_dollar.raw_tex, "$a$ + $b$");
    assert!(multi_dollar.compiled.is_none());
}

#[test]
fn bare_pipe_implicit_multiplication_and_nested_bar_detection() {
    assert_eq!(compile_ok(r"2|\alpha|").source(), "(2*abs(alpha))");
    assert_eq!(
        compile_ok(r"|\alpha||\beta|").source(),
        "(abs(alpha)*abs(beta))"
    );
    assert_eq!(
        compile_ok(r"\left|\left|x\right| - 1\right|").source(),
        "abs((abs(x)-1))"
    );
    assert_diag(r"||x| - 1|", DiagnosticKind::Ambiguous);
    assert_diag(r"|1 + |x||", DiagnosticKind::Ambiguous);
}

#[test]
fn function_hints_empty_args_log_scripts_and_membership_diagnostics() {
    let sinh_diags = compile(r"\sinh^{-1}(x)", &Scope::default()).err().unwrap();
    let hint = sinh_diags[0].hint.as_deref().unwrap_or("");
    assert!(
        !hint.contains(r"\arcsinh") && hint.contains(r"(\sinh(x))^{-1}"),
        "unexpected inverse hint: {hint}"
    );

    assert_diag(r"\sin()", DiagnosticKind::Incomplete);
    assert_diag(r"\sin\left(\right)", DiagnosticKind::Incomplete);

    assert_eq!(compile_ok(r"\log^2_2(8)").source(), "(log(8,2)^2)");
    assert!((eval_num(r"\log^2_2(8)") - 9.0).abs() < 1e-12);
    assert_eq!(compile_ok(r"sin\left(x\right)").source(), "sin(x)");

    let cup_diags = compile(r"\{1\} \cup", &Scope::default()).err().unwrap();
    assert!(
        cup_diags.iter().any(|d| d.message.contains(r"\cup")),
        "{cup_diags:?}"
    );

    let sum_diags = compile(r"\sum_{i \in \{1, 2\}}", &Scope::default())
        .err()
        .unwrap();
    assert!(
        sum_diags
            .iter()
            .any(|d| d.kind == DiagnosticKind::Incomplete && d.message.contains("body")),
        "{sum_diags:?}"
    );

    assert_diag(
        r"\sum_{i \in \{1, 2\}, \{3\}} i",
        DiagnosticKind::Incomplete,
    );
    assert_diag(r"\sum_{i \in \{1, 2\} + 3} i", DiagnosticKind::Unsupported);
}

#[test]
fn highlight_skips_spans_crossing_row_breaks() {
    let cross_row = r"\begin{cases} 1 & x \\ 2 & x \end{cases}";
    let cross_start = cross_row.find("1 &").unwrap();
    let cross_end = cross_row.find("2 &").unwrap() + 1;
    let highlighted = highlight::highlight_latex(
        cross_row,
        &[Diagnostic {
            kind: DiagnosticKind::Incomplete,
            span: cross_start..cross_end,
            message: "Crosses row break".into(),
            hint: None,
        }],
    );
    assert!(
        !highlighted.contains(r"\color{red}"),
        "unexpected highlight across \\\\: {highlighted}",
    );

    let same_row = r"\begin{cases} xy & x > 0 \\ 0 & \text{otherwise} \end{cases}";
    let a = analyze(same_row, &Scope::default());
    assert!(
        a.display_tex.contains(r"{\color{red}{xy}}"),
        "{}",
        a.display_tex
    );
}

#[test]
fn lexes_scientific_notation_without_breaking_euler_e() {
    assert_eq!(compile_ok("1e-5").source(), "1e-5");
    assert_eq!(compile_ok("6.62607015e-34").source(), "6.62607015e-34");
    assert_eq!(compile_ok(".5E+3").source(), ".5E+3");
    assert!((eval_num(".5E+3") - 500.0).abs() < 1e-12);

    assert_eq!(compile_ok("2e^x").source(), "(2*(e^x))");
    assert_eq!(compile_ok("2e - 1").source(), "((2*e)-1)");
    assert_eq!(compile_ok("2e+x").source(), "((2*e)+x)");
}

#[test]
fn slice_frac_and_choose_diagnose_trailing_tokens() {
    assert_eq!(compile_ok(r"{5 \choose 2}").source(), "binomial(5,2)");
    for bad in [
        r"\frac{1, 2}{3}",
        r"\frac{1}{2, 3}",
        r"\sqrt{4, 9}",
        r"\binom{5, 1}{2}",
        r"{5, 6 \choose 2}",
        r"{5 \choose 2, 3}",
        r"\begin{pmatrix} 1, 2 & 3 \\ 4 & 5 \end{pmatrix}",
    ] {
        assert_diag(bad, DiagnosticKind::Incomplete);
    }
}

#[test]
fn bare_function_arg_accepts_unary_plus() {
    assert_eq!(compile_ok(r"\sin +x").source(), "sin(x)");
    assert_eq!(compile_ok(r"\cos +-x").source(), "cos((-x))");
}

#[test]
fn free_symbols_survive_expansion_and_drive_command_inference() {
    let nested = compile_ok(r"\sum_{i\in\{j\}}\sum_{j=1}^{2} i");
    assert_eq!(nested.variable(), "j");
    assert_eq!(check::value(&nested, "j", 5.), Some(10.));
    assert_eq!(eval_num(r"\sum_{j\in\{1,1\}}j"), 1.);
    assert_eq!(eval_num(r"\sum_{e=1}^3 e"), 6.);
    for input in [r"plot \sum_{k=1}^3 k t", r"solve \sum_{k=1}^3 k t = 6"] {
        assert_eq!(compile_ok(input).variable(), "t");
    }
    let assignment = compile(r"x=\sum_{x=1}^3 x", &Scope::default()).unwrap();
    assert_eq!(assignment.binding.as_deref(), Some("x"));
}

#[test]
fn real_radicals_and_differentials_work_in_guide_examples() {
    assert_eq!(compile_ok(r"\sqrt[2]{-1}"), compile_ok(r"\sqrt{-1}"));
    assert_eq!(eval_num(r"\sqrt[3]{-8}"), -2.);
    let mut scope = Scope::default();
    scope.refs.insert(1, compile_ok(r"\sqrt[3]{-8}").source());
    let reused = scope.compile("#1+1").unwrap().expr;
    assert_eq!(check::value(&reused, "", 0.), Some(-1.));
    assert_eq!(
        check::value(&compile_ok(r"\sqrt[3]{x}"), "x", -8.),
        Some(-2.)
    );
    assert_eq!(check::value(&compile_ok(r"\sqrt[4]{-8}"), "", 0.), None);
    assert_eq!(
        compile_ok(r"\int_0^\pi \sin x\,dx").source(),
        "integrate(sin(x),x,0,pi)"
    );
    for example in [
        r"\lim_{x\to 0^+} \frac{|x|}{x}",
        r"\iint_{[0,1]\times[0,1]} x\,y\,dx\,dy",
    ] {
        compile_ok(example);
    }
}

#[test]
fn latex_user_defined_functions_define_call_and_validate() {
    let mut scope = Scope::default();
    let def = compile(r"g(x, y) = \sqrt{x^2 + y^2}", &scope).unwrap();
    let (name, func) = def.func_binding.unwrap();
    assert_eq!(name, "g");
    assert_eq!(func.params, vec!["x", "y"]);
    scope.funcs.insert(name, func);

    let call = compile(r"g(3, 4)", &scope).unwrap();
    assert_eq!(check::value(&call.expr, "", 0.0), Some(5.0));

    let def2 = compile(r"f(t) := g(t, 4)", &scope).unwrap();
    let (name2, func2) = def2.func_binding.unwrap();
    scope.funcs.insert(name2, func2);

    let int_f = compile(r"\int_0^3 f(x)\,dx", &scope).unwrap();
    assert_eq!(int_f.expr.0, "integrate");

    let plot_f = compile(r"plot f(x)", &scope).unwrap();
    assert_eq!(plot_f.expr.0, "plot");

    // Validation & red diagnostics for arity mismatch, duplicates, recursion, builtins
    for bad in [
        r"g(1)",
        r"bad(x, x) = x + 1",
        r"rec(x) = rec(x) + 1",
        r"sin(x) := x^2",
    ] {
        let analysis = analyze(bad, &scope);
        assert!(
            !analysis.diagnostics.is_empty() && analysis.compiled.is_none(),
            "expected diagnostic failure for '{bad}'"
        );
    }
}

#[test]
fn latex_shorthand_powers_primes_and_implicit_multiplication() {
    let mut scope = Scope::default();

    let pow = compile("2**3**2", &scope).unwrap();
    assert_eq!(pow.expr.source(), "(2^(3^2))");
    assert_eq!(check::value(&pow.expr, "", 0.0), Some(512.0));

    assert_eq!(
        compile("196x^2", &scope).unwrap().expr.source(),
        "(196*(x^2))"
    );
    assert_eq!(
        compile("3x+2=0", &scope).unwrap().expr.source(),
        "solve((((3*x)+2)==0),x)"
    );
    assert_eq!(
        compile(r"3e^{5t}", &scope).unwrap().expr.source(),
        "(3*(e^(5*t)))"
    );
    assert_eq!(compile(r"2\cdot x", &scope).unwrap().expr.source(), "(2*x)");
    assert_eq!(compile("oo", &scope).unwrap().expr.source(), "oo");
    assert_eq!(compile("∞", &scope).unwrap().expr.source(), "oo");

    let def_f = compile("f(x) = x^3 + 2x", &scope).unwrap();
    let (fname, fdef) = def_f.func_binding.unwrap();
    scope.funcs.insert(fname, fdef);

    assert_eq!(
        compile("f'(x)", &scope).unwrap().expr.source(),
        "diff(((x^3)+(2*x)),x)"
    );
    assert_eq!(
        compile("f''(x)", &scope).unwrap().expr.source(),
        "diff(((x^3)+(2*x)),x,2)"
    );
    assert_eq!(
        compile("f^{(3)}(x)", &scope).unwrap().expr.source(),
        "diff(((x^3)+(2*x)),x,3)"
    );
    assert_eq!(
        compile(r"f^{\prime\prime}(2)", &scope)
            .unwrap()
            .expr
            .source(),
        "subst(diff(((x^3)+(2*x)),x,2),x,2)"
    );
    assert_eq!(
        compile("(x^3)'", &scope).unwrap().expr.source(),
        "diff((x^3),x)"
    );
    assert_eq!(
        compile("(x^3)^{(2)}", &scope).unwrap().expr.source(),
        "diff((x^3),x,2)"
    );
    assert_eq!(
        compile("y'' + 3y' = 0", &scope).unwrap().expr.source(),
        "((prime(y,2)+(3*prime(y,1)))==0)"
    );

    let ambig = analyze(r"(x\cdot y)'", &scope);
    assert!(
        ambig
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::Ambiguous),
        "expected ambiguity diagnostic: {:?}",
        ambig.diagnostics
    );

    // LaTeX \sin^{-1}(x) ambiguity diagnostic remains active.
    let inv_ambig = analyze(r"\sin^{-1}(x)", &scope);
    assert!(
        inv_ambig
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::Ambiguous)
    );
}

#[test]
fn latex_implicit_solve_handles_single_unknown_constants_plots_and_ambiguity() {
    let mut scope = Scope::default();

    let quad = compile(r"x^2 - 5x + 6 = 0", &scope).unwrap();
    assert_eq!(quad.expr.source(), "solve(((((x^2)-(5*x))+6)==0),x)");

    scope.vars.insert("x".into(), "99".into());
    let self_eq = compile(r"x = 2x - 3", &scope).unwrap();
    assert!(self_eq.binding.is_none());
    assert_eq!(self_eq.expr.source(), "solve((x==((2*x)-3)),x)");

    let const_eq = compile(r"\sin(\frac{\pi}{6}) = \frac{1}{2}", &scope).unwrap();
    assert_eq!(const_eq.expr.0, "==");

    let plot_y = compile(r"plot y = x^2", &scope).unwrap();
    assert_eq!(plot_y.expr.source(), "plot((x^2),[x,(-pi),pi])");

    let multi = analyze(r"a x + b = 0", &scope);
    assert!(multi.compiled.is_none());
    assert!(
        multi
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::Ambiguous && d.message.contains("Multiple unknowns")),
        "{:?}",
        multi.diagnostics
    );
}

#[test]
fn latex_global_where_and_to_modifiers() {
    let scope = Scope::default();

    let local = compile(r"x^2 + y \text{where} x = 3, y = 4", &scope).unwrap();
    assert!(scope.vars.is_empty());
    assert_eq!(local.expr.source(), "((3^2)+4)");

    let hex = compile(r"255 \to hex", &scope).unwrap();
    assert_eq!(
        hex.post.modifier,
        Some(super::super::modifiers::OutputModifier::Base(16))
    );

    let constrained = compile(r"x^2 = 4 \text{where} x > 0", &scope).unwrap();
    assert_eq!(constrained.expr.0, "solve");
    assert_eq!(constrained.post.constraints.len(), 1);
    assert_eq!(constrained.post.constraints[0].var, "x");

    let pct = compile(r"100 + 10\%", &scope).unwrap();
    assert!((check::value(&pct.expr, "", 0.0).unwrap() - 110.0).abs() < 1e-12);

    let param = compile(r"plot (\cos t, \sin t), t=0..2\pi", &scope).unwrap();
    assert_eq!(param.expr.0, "plot_parametric");
}
