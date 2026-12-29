//! Only this small math language crosses the worker boundary. Cassette also
//! supports raw Python, which must never execute from the workbench.
use super::Result;
use friendly_compiler::{CompileResult, TapeReferenceTable, compile_with_refs};
use pest::{Parser, iterators::Pair};
use std::collections::HashMap;

#[derive(pest_derive::Parser)]
#[grammar = "tools/calculator/math.pest"]
struct Math;

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize)]
pub struct Expr(pub String, pub Vec<Expr>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionDef {
    pub params: Vec<String>,
    pub body: Expr,
}

#[derive(Default)]
pub struct Scope {
    pub refs: TapeReferenceTable,
    pub vars: HashMap<String, String>,
    pub funcs: HashMap<String, FunctionDef>,
}

#[derive(Clone, Copy)]
pub enum PlotTarget {
    New,
    Overlay(Option<usize>),
}

pub struct Input {
    pub target: PlotTarget,
    pub expr: Expr,
    pub binding: Option<String>,
    pub func_binding: Option<(String, FunctionDef)>,
    pub lowered: String,
}

fn normalize(input: &str) -> String {
    input
        .trim()
        .replace('π', "pi")
        .replace('×', "*")
        .replace('÷', "/")
        .replace('−', "-")
}

const GREEK_VARIABLES: &[&str] = &[
    "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa",
    "lambda", "mu", "nu", "xi", "omicron", "rho", "sigma", "tau", "upsilon", "phi", "chi", "psi",
    "omega", "Delta", "Theta", "Lambda", "Xi", "Sigma", "Upsilon", "Phi", "Psi", "Omega",
];

pub fn is_variable(s: &str) -> bool {
    if s.is_empty() || s.len() > 16 || !s.is_ascii() {
        return false;
    }
    let prefix_len = s.find(|c: char| c.is_ascii_digit()).unwrap_or(s.len());
    let (base, suffix) = s.split_at(prefix_len);
    if !suffix.is_empty() && (suffix.len() > 6 || !suffix.bytes().all(|b| b.is_ascii_digit())) {
        return false;
    }
    let valid_base = (base.len() == 1 && base.as_bytes()[0].is_ascii_lowercase())
        || GREEK_VARIABLES.contains(&base);
    valid_base
        && !matches!(
            s,
            "pi" | "e" | "i" | "I" | "oo" | "infinity" | "true" | "false"
        )
}

pub(crate) fn is_reserved_function_name(name: &str) -> bool {
    matches!(
        name,
        "pi" | "e"
            | "i"
            | "I"
            | "oo"
            | "infinity"
            | "true"
            | "false"
            | "ans"
            | "sin"
            | "cos"
            | "tan"
            | "csc"
            | "sec"
            | "cot"
            | "sinh"
            | "cosh"
            | "tanh"
            | "csch"
            | "sech"
            | "coth"
            | "asin"
            | "acos"
            | "atan"
            | "arcsin"
            | "arccos"
            | "arctan"
            | "asinh"
            | "acosh"
            | "atanh"
            | "sqrt"
            | "cbrt"
            | "nthroot"
            | "exp"
            | "ln"
            | "log"
            | "abs"
            | "sign"
            | "sgn"
            | "floor"
            | "ceil"
            | "round"
            | "factorial"
            | "binomial"
            | "gcd"
            | "lcm"
            | "min"
            | "max"
            | "mean"
            | "variance"
            | "len"
            | "factor"
            | "expand"
            | "simplify"
            | "simplify_full"
            | "solve"
            | "diff"
            | "derivative"
            | "integral"
            | "integrate"
            | "nintegrate"
            | "limit"
            | "sum"
            | "product"
            | "taylor"
            | "plot"
            | "onplot"
            | "matrix"
            | "vector"
            | "det"
            | "transpose"
            | "inverse"
            | "rref"
            | "rank"
            | "eigenvalues"
            | "trace"
            | "piecewise"
            | "branch"
            | "set"
            | "list"
            | "union"
            | "intersect"
            | "set_diff"
            | "direct_sum"
            | "tensor_product"
            | "indexed_union"
            | "indexed_intersect"
            | "indexed_direct_sum"
            | "indexed_tensor_product"
            | "erf"
            | "gamma"
            | "mod"
            | "N"
            | "n"
            | "and"
            | "or"
            | "not"
            | "neg"
            | "__casette_convert"
    )
}

pub(crate) fn expr_calls_function(expr: &Expr, name: &str) -> bool {
    (!expr.1.is_empty() && expr.0 == name)
        || expr.1.iter().any(|child| expr_calls_function(child, name))
}

pub(crate) fn validate_function_def(name: &str, params: &[String], body: &Expr) -> Result<()> {
    let valid_name = !name.is_empty()
        && name.len() <= 16
        && name.as_bytes()[0].is_ascii_alphabetic()
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if !valid_name {
        return Err(format!("Invalid function name '{name}'."));
    }
    if is_reserved_function_name(name) {
        return Err(format!("Cannot redefine built-in '{name}'."));
    }
    if params.is_empty() || params.len() > 8 {
        return Err("Functions must take between 1 and 8 parameters.".into());
    }
    let mut seen = std::collections::HashSet::new();
    for param in params {
        if !is_variable(param) {
            return Err(format!("Invalid function parameter '{param}'."));
        }
        if !seen.insert(param.as_str()) {
            return Err(format!("Duplicate parameter '{param}' in '{name}'."));
        }
    }
    if expr_calls_function(body, name) {
        return Err(format!("Recursive function '{name}' is not supported."));
    }
    Ok(())
}

impl Scope {
    pub fn preview(&self, input: &str) -> Option<f64> {
        if input.len() > 192 || input.trim().is_empty() {
            return None;
        }
        let expr = self
            .resolve(parse(&degrees(&normalize(input))).ok()?, &mut 128, 0)
            .ok()?;
        super::check::value(&expr, "", 0.)
    }

    pub fn compile(&self, input: &str) -> Result<Input> {
        let input = normalize(input);
        if input.is_empty() || input.len() > 1024 {
            return Err("Enter a calculation up to 1024 bytes.".into());
        }
        if input.matches(['(', '[']).count() > 32
            || input.matches(['+', '-', '*', '/', '^', '!']).count() > 100
        {
            return Err("Expression is too complex.".into());
        }
        let input = degrees(&input);
        if let Some((name, params, rhs)) = self.split_function_definition(&input) {
            let mut body_expr = self.compile_plain_expr(rhs)?;
            let mut remaining = 512;
            body_expr = self.resolve_with_bound(body_expr, &params, &mut remaining, 0)?;
            if body_expr.0 == "__casette_convert"
                && body_expr.1.len() == 1
                && body_expr.1[0].constant_math()
            {
                body_expr = body_expr.1.remove(0);
            }
            validate_function_def(&name, &params, &body_expr)?;
            let def = FunctionDef {
                params: params.clone(),
                body: body_expr.clone(),
            };
            let lowered = format!("{name}({}) = {}", params.join(", "), body_expr.source());
            return Ok(Input {
                target: PlotTarget::New,
                expr: body_expr,
                binding: None,
                func_binding: Some((name, def)),
                lowered,
            });
        }
        let input = default_plot_range(input);
        if let Some(body) = input.strip_prefix("plot ")
            && !body.contains("..")
            && let Ok(expr) = parse(body)
            && expr.has_free("x")
        {
            let expr = self.resolve(expr, &mut 512, 0)?;
            let bounds = parse("[x,-pi,pi]")?;
            return Ok(Input {
                target: PlotTarget::New,
                expr: Expr("plot".into(), vec![expr, bounds]),
                binding: None,
                func_binding: None,
                lowered: input,
            });
        }
        let lowered = match compile_with_refs(&input, &self.refs) {
            CompileResult::Success { generated_sage, .. } => generated_sage,
            CompileResult::Bypass { raw_sage } => raw_sage,
            CompileResult::Ambiguous { candidates } => {
                return Err(format!(
                    "Choose a variable. Try {}",
                    candidates.join(" or ")
                ));
            }
            CompileResult::Error(e) => {
                return Err(format!(
                    "{} {}",
                    e.message,
                    e.suggestion.unwrap_or_default()
                ));
            }
        };
        let (binding, body) = assignment(&lowered);
        let expr = parse(body)?;
        let lowered = if binding.is_none() {
            body.to_owned()
        } else {
            lowered
        };
        let mut remaining = 512;
        let mut expr = self.resolve(expr, &mut remaining, 0)?;
        // Casette can infer an electrical unit from a bound variable like A.
        if expr.0 == "__casette_convert" && expr.1.len() == 1 && expr.1[0].constant_math() {
            expr = expr.1.remove(0);
        }
        Ok(Input {
            target: PlotTarget::New,
            expr,
            binding,
            func_binding: None,
            lowered,
        })
    }

    fn compile_plain_expr(&self, input: &str) -> Result<Expr> {
        let lowered = match compile_with_refs(input, &self.refs) {
            CompileResult::Success { generated_sage, .. } => generated_sage,
            CompileResult::Bypass { raw_sage } => raw_sage,
            CompileResult::Ambiguous { candidates } => {
                return Err(format!(
                    "Choose a variable. Try {}",
                    candidates.join(" or ")
                ));
            }
            CompileResult::Error(e) => {
                return Err(format!(
                    "{} {}",
                    e.message,
                    e.suggestion.unwrap_or_default()
                ));
            }
        };
        let (binding, body) = assignment(&lowered);
        if binding.is_some() {
            return Err("Function bodies cannot contain chained assignments.".into());
        }
        parse(body)
    }

    fn split_function_definition<'a>(
        &self,
        input: &'a str,
    ) -> Option<(String, Vec<String>, &'a str)> {
        let lower = input.trim_start().to_ascii_lowercase();
        for cmd in [
            "solve ",
            "plot ",
            "onplot ",
            "limit ",
            "diff ",
            "derivative ",
            "integral ",
            "integrate ",
            "factor ",
            "expand ",
            "simplify ",
            "taylor ",
            "det ",
        ] {
            if lower.starts_with(cmd) {
                return None;
            }
        }
        let bytes = input.as_bytes();
        let mut depth = 0usize;
        let mut eq_pos = None;
        let mut explicit_colon_eq = false;
        let mut i = 0usize;
        while i < bytes.len() {
            match bytes[i] {
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth = depth.saturating_sub(1),
                b':' if depth == 0 && i + 1 < bytes.len() && bytes[i + 1] == b'=' => {
                    eq_pos = Some((i, i + 2));
                    explicit_colon_eq = true;
                    break;
                }
                b'=' if depth == 0 => {
                    let prev = i.checked_sub(1).map(|p| bytes[p]);
                    let next = bytes.get(i + 1).copied();
                    if matches!(prev, Some(b'<' | b'>' | b'!' | b'=')) || next == Some(b'=') {
                        i += 1 + usize::from(next == Some(b'='));
                        continue;
                    }
                    eq_pos = Some((i, i + 1));
                    break;
                }
                _ => {}
            }
            i += 1;
        }
        let (lhs_end, rhs_start) = eq_pos?;
        let lhs = input[..lhs_end].trim();
        let rhs = input[rhs_start..].trim();
        let open = lhs.find('(')?;
        if !lhs.ends_with(')') {
            return None;
        }
        let name = lhs[..open].trim();
        let valid_ident = !name.is_empty()
            && name.as_bytes()[0].is_ascii_alphabetic()
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !valid_ident {
            return None;
        }
        let params_raw = lhs[open + 1..lhs.len() - 1].trim();
        let params: Vec<String> = if params_raw.is_empty() {
            Vec::new()
        } else {
            params_raw.split(',').map(|p| p.trim().to_owned()).collect()
        };
        if !explicit_colon_eq {
            if is_reserved_function_name(name) {
                return None;
            }
            let all_ident_like = !params.is_empty()
                && params.iter().all(|p| {
                    !p.is_empty()
                        && p.as_bytes()[0].is_ascii_alphabetic()
                        && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                });
            if !all_ident_like {
                return None;
            }
            if self.funcs.contains_key(name)
                && let Ok(rhs_expr) = parse(rhs)
                && !params.iter().any(|p| rhs_expr.has_free(p))
            {
                return None;
            }
        }
        Some((name.to_owned(), params, rhs))
    }

    pub(crate) fn resolve(&self, expr: Expr, budget: &mut usize, depth: usize) -> Result<Expr> {
        self.resolve_with_bound(expr, &[], budget, depth)
    }

    fn resolve_slot(
        &self,
        slot: &mut Expr,
        bound: &[String],
        budget: &mut usize,
        depth: usize,
    ) -> Result<()> {
        let taken = std::mem::replace(slot, Expr(String::new(), vec![]));
        *slot = self.resolve_with_bound(taken, bound, budget, depth)?;
        Ok(())
    }

    pub(crate) fn resolve_with_bound(
        &self,
        expr: Expr,
        bound: &[String],
        budget: &mut usize,
        depth: usize,
    ) -> Result<Expr> {
        if *budget == 0 || depth > 36 {
            return Err("Expression or tape reference is too complex.".into());
        }
        *budget -= 1;
        let Expr(op, mut args) = expr;
        let reference = op
            .strip_prefix("__casette_tape_refs[")
            .and_then(|n| n.trim_end_matches(']').parse::<usize>().ok());
        let reference = if op == "ans" && args.is_empty() {
            Some(
                *self
                    .refs
                    .entries()
                    .keys()
                    .max()
                    .ok_or("No reusable answer yet.")?,
            )
        } else {
            reference
        };
        let is_bound = bound.iter().any(|b| b == &op);
        let source = reference
            .and_then(|i| self.refs.entries().get(&i))
            .or_else(|| (!is_bound).then(|| self.vars.get(&op)).flatten());
        if args.is_empty()
            && let Some(text) = source
        {
            return Self::default().resolve(parse_internal(text)?, budget, depth + 1);
        }
        if !args.is_empty()
            && !is_bound
            && let Some(func) = self.funcs.get(&op)
        {
            let resolved_args = args
                .into_iter()
                .map(|arg| self.resolve_with_bound(arg, bound, budget, depth + 1))
                .collect::<Result<Vec<_>>>()?;
            if resolved_args.len() != func.params.len() {
                return Err(format!(
                    "Function '{op}' expects {} argument(s), got {}.",
                    func.params.len(),
                    resolved_args.len()
                ));
            }
            let mapping: HashMap<&str, &Expr> = func
                .params
                .iter()
                .map(String::as_str)
                .zip(resolved_args.iter())
                .collect();
            return subst_params(&func.body, &mapping, budget, depth + 1);
        }

        let with_bound = |var_name: &str| {
            let mut next = bound.to_vec();
            next.push(var_name.to_owned());
            next
        };

        match (op.as_str(), args.as_mut_slice()) {
            ("diff" | "derivative", [_, v, ..]) | ("integral" | "integrate", [_, v])
                if v.1.is_empty() && matches!(v.0.as_str(), "i" | "I" | "e" | "pi") =>
            {
                return Err("Use a variable such as x or t for symbolic calculus.".into());
            }
            (
                "sum"
                | "product"
                | "indexed_union"
                | "indexed_intersect"
                | "indexed_direct_sum"
                | "indexed_tensor_product",
                [body, var, lo, hi],
            ) if var.1.is_empty() => {
                let inner = with_bound(&var.0);
                self.resolve_slot(lo, bound, budget, depth + 1)?;
                self.resolve_slot(hi, bound, budget, depth + 1)?;
                self.resolve_slot(body, &inner, budget, depth + 1)?;
                return Ok(Expr(op, args));
            }
            ("integrate" | "integral" | "nintegrate", [body, var]) if var.1.is_empty() => {
                let inner = with_bound(&var.0);
                self.resolve_slot(body, &inner, budget, depth + 1)?;
                return Ok(Expr(op, args));
            }
            ("integrate" | "integral" | "nintegrate", [body, var, lo, hi]) if var.1.is_empty() => {
                let inner = with_bound(&var.0);
                self.resolve_slot(lo, bound, budget, depth + 1)?;
                self.resolve_slot(hi, bound, budget, depth + 1)?;
                self.resolve_slot(body, &inner, budget, depth + 1)?;
                return Ok(Expr(op, args));
            }
            ("integrate" | "integral" | "nintegrate" | "plot", [body, list])
                if list.0 == "list" && list.1.len() == 3 && list.1[0].1.is_empty() =>
            {
                let inner = with_bound(&list.1[0].0);
                self.resolve_slot(&mut list.1[1], bound, budget, depth + 1)?;
                self.resolve_slot(&mut list.1[2], bound, budget, depth + 1)?;
                self.resolve_slot(body, &inner, budget, depth + 1)?;
                return Ok(Expr(op, args));
            }
            ("diff" | "derivative", [body, var]) if var.1.is_empty() => {
                let inner = with_bound(&var.0);
                self.resolve_slot(body, &inner, budget, depth + 1)?;
                return Ok(Expr(op, args));
            }
            ("diff" | "derivative", [body, var, order]) if var.1.is_empty() => {
                let inner = with_bound(&var.0);
                self.resolve_slot(order, bound, budget, depth + 1)?;
                self.resolve_slot(body, &inner, budget, depth + 1)?;
                return Ok(Expr(op, args));
            }
            ("limit", [body, eq, rest @ ..])
                if eq.0 == "==" && eq.1.len() == 2 && eq.1[0].1.is_empty() =>
            {
                let inner = with_bound(&eq.1[0].0);
                self.resolve_slot(&mut eq.1[1], bound, budget, depth + 1)?;
                for extra in rest {
                    self.resolve_slot(extra, bound, budget, depth + 1)?;
                }
                self.resolve_slot(body, &inner, budget, depth + 1)?;
                return Ok(Expr(op, args));
            }
            ("solve", [eq, var]) if var.1.is_empty() => {
                let inner = with_bound(&var.0);
                self.resolve_slot(eq, &inner, budget, depth + 1)?;
                return Ok(Expr(op, args));
            }
            ("taylor", [body, var, pt, order]) if var.1.is_empty() => {
                let inner = with_bound(&var.0);
                self.resolve_slot(pt, bound, budget, depth + 1)?;
                self.resolve_slot(order, bound, budget, depth + 1)?;
                self.resolve_slot(body, &inner, budget, depth + 1)?;
                return Ok(Expr(op, args));
            }
            _ => {}
        }

        let children = args
            .into_iter()
            .map(|e| self.resolve_with_bound(e, bound, budget, depth + 1))
            .collect::<Result<Vec<_>>>()?;
        Ok(Expr(op, children))
    }
}

fn fresh_binder_name(old: &str, body: &Expr, mapping: &HashMap<&str, &Expr>) -> String {
    let base = old.trim_end_matches(|c: char| c.is_ascii_digit());
    let base = if base.is_empty() { "v" } else { base };
    for n in 1.. {
        let candidate = format!("{base}{n}");
        if is_variable(&candidate)
            && !body.contains_atom(&candidate)
            && !mapping.values().any(|expr| expr.contains_atom(&candidate))
        {
            return candidate;
        }
    }
    unreachable!("unbounded integer candidates always produce a fresh variable name")
}

fn rename_bound_var(expr: &Expr, old: &str, new: &str) -> Expr {
    if expr.1.is_empty() {
        return if expr.0 == old {
            Expr(new.to_owned(), vec![])
        } else {
            expr.clone()
        };
    }
    if let Some(var) = expr.binder() {
        let inner_name = &var.0;
        let mut args = expr.1.clone();
        if let Some(second) = args.get_mut(1) {
            if expr.0 == "limit" && second.0 == "==" && second.1.len() == 2 {
                second.1[1] = rename_bound_var(&second.1[1], old, new);
            } else if second.0 == "list" && second.1.len() == 3 {
                for slot in &mut second.1[1..] {
                    *slot = rename_bound_var(slot, old, new);
                }
            }
        }
        for extra in args.iter_mut().skip(2) {
            *extra = rename_bound_var(extra, old, new);
        }
        if inner_name != old && !args.is_empty() {
            args[0] = rename_bound_var(&args[0], old, new);
        }
        return Expr(expr.0.clone(), args);
    }
    Expr(
        expr.0.clone(),
        expr.1
            .iter()
            .map(|c| rename_bound_var(c, old, new))
            .collect(),
    )
}

fn subst_params(
    expr: &Expr,
    mapping: &HashMap<&str, &Expr>,
    budget: &mut usize,
    depth: usize,
) -> Result<Expr> {
    if *budget == 0 || depth > 36 {
        return Err("Expression or function expansion is too complex.".into());
    }
    *budget -= 1;
    if expr.1.is_empty() {
        if let Some(replacement) = mapping.get(expr.0.as_str()) {
            return Ok((*replacement).clone());
        }
        return Ok(expr.clone());
    }
    if mapping.is_empty() {
        return Ok(expr.clone());
    }
    if let Some(var) = expr.binder() {
        let mut args = expr.1.clone();
        if let Some(second) = args.get_mut(1) {
            if expr.0 == "limit" && second.0 == "==" && second.1.len() == 2 {
                second.1[1] = subst_params(&second.1[1], mapping, budget, depth + 1)?;
            } else if second.0 == "list" && second.1.len() == 3 {
                for slot in &mut second.1[1..] {
                    *slot = subst_params(slot, mapping, budget, depth + 1)?;
                }
            }
        }
        for extra in args.iter_mut().skip(2) {
            *extra = subst_params(extra, mapping, budget, depth + 1)?;
        }
        let inner_name = var.0.clone();
        let inner_map: HashMap<&str, &Expr> = mapping
            .iter()
            .filter(|&(&k, _)| k != inner_name.as_str())
            .map(|(&k, &v)| (k, v))
            .collect();
        if !inner_map.is_empty() && !args.is_empty() {
            let needs_alpha = inner_map.values().any(|val| val.has_free(&inner_name));
            if needs_alpha {
                let fresh = fresh_binder_name(&inner_name, &args[0], &inner_map);
                let renamed = rename_bound_var(&args[0], &inner_name, &fresh);
                match (expr.0.as_str(), args.get_mut(1)) {
                    ("limit", Some(eq)) if eq.0 == "==" && eq.1.len() == 2 => {
                        eq.1[0] = Expr(fresh, vec![]);
                    }
                    (_, Some(list)) if list.0 == "list" && list.1.len() == 3 => {
                        list.1[0] = Expr(fresh, vec![]);
                    }
                    (_, Some(slot)) => {
                        *slot = Expr(fresh, vec![]);
                    }
                    _ => {}
                }
                args[0] = subst_params(&renamed, &inner_map, budget, depth + 1)?;
            } else {
                args[0] = subst_params(&args[0], &inner_map, budget, depth + 1)?;
            }
        }
        return Ok(Expr(expr.0.clone(), args));
    }
    let children = expr
        .1
        .iter()
        .map(|child| subst_params(child, mapping, budget, depth + 1))
        .collect::<Result<Vec<_>>>()?;
    Ok(Expr(expr.0.clone(), children))
}

fn default_plot_range(input: String) -> String {
    if !input.contains("..")
        && !input.contains('=')
        && let Some(mut plot) = friendly_compiler::ir::PlotFormulaIR::parse(&input)
        && plot.expression == input[4..].trim()
        && !plot.expression.is_empty()
    {
        plot.lower_bound = Some("-pi".into());
        plot.upper_bound = Some("pi".into());
        return plot.friendly_input();
    }
    input
}

fn assignment(source: &str) -> (Option<String>, &str) {
    if let Some((line, name)) = source.split_once('\n')
        && let Some((lhs, body)) = line.split_once('=')
        && !body.starts_with('=')
        && lhs.trim() == name.trim()
    {
        let name = name.trim();
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric()) {
            return (Some(name.to_owned()), body);
        }
        // casette-compiler's simple_assignment_echo echoes any `lhs = rhs`
        // starting with an alphabetic char (e.g. `f(x) = 0\nf(x)`). Strip
        // the echoed second line so `line` parses cleanly as an equation.
        return (None, line);
    }
    (None, source)
}

pub fn parse(text: &str) -> Result<Expr> {
    parse_with_limits(text, 8192, 64, 100)
}

fn parse_internal(text: &str) -> Result<Expr> {
    parse_with_limits(text, 32768, 256, 512)
}

fn parse_with_limits(
    text: &str,
    max_bytes: usize,
    max_parens: usize,
    max_ops: usize,
) -> Result<Expr> {
    if text.len() > max_bytes
        || text.matches(['(', '[']).count() > max_parens
        || text.matches(['+', '-', '*', '/', '^', '!']).count() > max_ops
    {
        return Err("Expression is too complex.".into());
    }
    let mut pairs = Math::parse(Rule::line, text).map_err(
        |_| "Expected a math expression. Use * for multiplication and parentheses for functions.",
    )?;
    build(pairs.next().unwrap().into_inner().next().unwrap())
}

fn build(p: Pair<Rule>) -> Result<Expr> {
    match p.as_rule() {
        Rule::expression => {
            let mut items = p.into_inner().peekable();
            binary(&mut items, 0)
        }
        Rule::empty_set => Ok(Expr("set".into(), vec![])),
        Rule::call | Rule::list | Rule::tuple => {
            let kind = p.as_rule();
            let mut parts = p.into_inner();
            let name = if kind == Rule::call {
                parts.next().unwrap().as_str()
            } else {
                "list"
            };
            let mut args = parts.map(build).collect::<Result<Vec<_>>>()?;
            if kind == Rule::tuple && args.len() == 1 {
                return Ok(args.remove(0));
            }
            if kind == Rule::call && name == "limit" && args.len() == 3 && args[2].1.is_empty() {
                match args[2].0.as_str() {
                    "from_above" => args[2].0 = "+".into(),
                    "from_below" => args[2].0 = "-".into(),
                    _ => {}
                }
            }
            Ok(Expr(name.into(), args))
        }
        _ => Ok(Expr(p.as_str().into(), vec![])),
    }
}

type Items<'a> = std::iter::Peekable<pest::iterators::Pairs<'a, Rule>>;

// A leading minus binds less tightly than a power, even in x^-2.
fn binary(items: &mut Items, min: u8) -> Result<Expr> {
    let mut term = items.next().unwrap().into_inner().peekable();
    let mut negative = false;
    while term.peek().is_some_and(|p| p.as_rule() == Rule::sign) {
        negative ^= term.next().unwrap().as_str() == "-";
    }
    let mut left = build(term.next().unwrap())?;
    for suffix in term {
        let op = suffix
            .into_inner()
            .next()
            .map_or("factorial", |n| n.as_str());
        left = Expr(op.into(), vec![left]);
    }
    while let Some(pair) = items.peek() {
        let (op, prec) = match pair.as_str() {
            "=" | "==" => ("==", 1),
            "!=" => ("!=", 1),
            "<=" => ("<=", 1),
            ">=" => (">=", 1),
            "<" => ("<", 1),
            ">" => (">", 1),
            "+" => ("+", 2),
            "-" => ("-", 2),
            "*" => ("*", 3),
            "/" => ("/", 3),
            _ => ("^", 4),
        };
        if prec < min {
            break;
        }
        if negative && prec < 4 {
            left = Expr("neg".into(), vec![left]);
            negative = false;
        }
        items.next();
        let right = binary(items, prec + u8::from(prec != 4))?;
        left = Expr(op.into(), vec![left, right]);
    }
    Ok(if negative {
        Expr("neg".into(), vec![left])
    } else {
        left
    })
}

impl Expr {
    fn constant_math(&self) -> bool {
        if self.1.is_empty() {
            self.0.parse::<f64>().is_ok() || matches!(self.0.as_str(), "pi" | "e")
        } else {
            self.1.iter().all(Self::constant_math)
        }
    }

    pub fn source(&self) -> String {
        let Self(name, args) = self;
        match (name.as_str(), args.as_slice()) {
            ("set", []) => "set()".into(),
            ("list", _) => format!("[{}]", self.joined()),
            (_, []) => name.clone(),
            ("limit", [f, eq, dir]) if dir.1.is_empty() && matches!(dir.0.as_str(), "+" | "-") => {
                let d = if dir.0 == "+" {
                    "from_above"
                } else {
                    "from_below"
                };
                format!("limit({},{},{d})", f.source(), eq.source())
            }
            ("neg", [a]) => format!("(-{})", a.source()),
            ("not", [a]) => format!("not({})", a.source()),
            ("+" | "-" | "*" | "/" | "^" | "==" | "!=" | "<" | "<=" | ">" | ">=", [a, b]) => {
                format!("({}{}{})", a.source(), name, b.source())
            }
            ("and" | "or", [a, b]) => format!("{name}({},{})", a.source(), b.source()),
            ("piecewise", _) => format!("piecewise({})", self.joined()),
            ("branch", [val, cond]) => format!("branch({},{})", val.source(), cond.source()),
            _ => format!("{}({})", name, self.joined()),
        }
    }
    fn joined(&self) -> String {
        self.1
            .iter()
            .map(Self::source)
            .collect::<Vec<_>>()
            .join(",")
    }
    pub fn variable(&self) -> &str {
        if self.0 == "limit"
            && let Some(Self(eq, eq_args)) = self.1.get(1)
            && eq == "=="
            && let Some(v) = eq_args.first()
        {
            return &v.0;
        }
        if self.0 == "piecewise" {
            for branch in &self.1 {
                if let Some(cond) = branch.1.get(1)
                    && let Some(v) = first_free_variable(cond, &mut Vec::new())
                {
                    return v;
                }
            }
        }
        match self.1.get(1) {
            Some(Self(name, args))
                if matches!(
                    self.0.as_str(),
                    "integrate"
                        | "integral"
                        | "nintegrate"
                        | "derivative"
                        | "diff"
                        | "plot"
                        | "solve"
                ) =>
            {
                args.first().map_or(name, |v| &v.0)
            }
            _ => self.free_variable().unwrap_or("x"),
        }
    }

    pub(super) fn free_variable(&self) -> Option<&str> {
        if self.has_free("x") {
            Some("x")
        } else {
            first_free_variable(self, &mut Vec::new())
        }
    }

    pub(super) fn contains_atom(&self, name: &str) -> bool {
        (self.1.is_empty() && self.0 == name) || self.1.iter().any(|c| c.contains_atom(name))
    }

    pub(super) fn has_free(&self, name: &str) -> bool {
        visit_free_variables(self, &mut Vec::new(), &mut |v| (v == name).then_some(())).is_some()
    }

    // The first argument is the scope. Bounds and orders are outside it.
    pub(super) fn binder(&self) -> Option<&Expr> {
        let variable = match (self.0.as_str(), self.1.as_slice()) {
            ("integrate" | "integral" | "nintegrate" | "plot", [_, list])
                if list.0 == "list" && list.1.len() == 3 =>
            {
                &list.1[0]
            }
            ("limit", [_, eq, ..]) if eq.0 == "==" && eq.1.len() == 2 => &eq.1[0],
            (
                "integrate"
                | "integral"
                | "nintegrate"
                | "sum"
                | "product"
                | "indexed_union"
                | "indexed_intersect"
                | "indexed_direct_sum"
                | "indexed_tensor_product"
                | "diff"
                | "derivative"
                | "solve"
                | "taylor",
                [_, v, ..],
            ) => v,
            _ => return None,
        };
        variable.1.is_empty().then_some(variable)
    }
}

fn first_free_variable<'a>(expr: &'a Expr, bound: &mut Vec<&'a str>) -> Option<&'a str> {
    visit_free_variables(expr, bound, &mut |v| is_variable(v).then_some(v))
}

fn visit_free_variables<'a, R>(
    expr: &'a Expr,
    bound: &mut Vec<&'a str>,
    f: &mut impl FnMut(&'a str) -> Option<R>,
) -> Option<R> {
    if expr.1.is_empty() {
        return (!bound.contains(&expr.0.as_str()))
            .then(|| f(&expr.0))
            .flatten();
    }
    if let Some(var) = expr.binder() {
        let args = &expr.1;
        let bounds = args[1].1.iter().skip(1).chain(&args[2..]);
        for arg in bounds {
            if let Some(hit) = visit_free_variables(arg, bound, f) {
                return Some(hit);
            }
        }
        bound.push(&var.0);
        let result = visit_free_variables(&args[0], bound, f);
        bound.pop();
        result
    } else {
        expr.1
            .iter()
            .find_map(|child| visit_free_variables(child, bound, f))
    }
}

// A degree postfix applies to the entire call, including a function name
// separated from the opening parenthesis by whitespace.
fn angle_start(text: &str) -> usize {
    if !text.ends_with(')') {
        let token = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_');
        let prefix = text.trim_end_matches(token);
        // A sign belongs to the exponent in 1e-3, but is subtraction in e-3.
        if let Some(head) = prefix.strip_suffix(['+', '-'])
            && head.ends_with(['e', 'E'])
        {
            let start = head.trim_end_matches(token).len();
            if text[start..].parse::<f64>().is_ok() {
                return start;
            }
        }
        return prefix.len();
    }
    let mut depth = 0;
    for (i, ch) in text.char_indices().rev() {
        match ch {
            ')' => depth += 1,
            '(' => depth -= 1,
            _ => continue,
        }
        if depth == 0 {
            let head = text[..i].trim_end();
            let start = head
                .trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_')
                .len();
            return if head[start..].starts_with(|c: char| c.is_ascii_alphabetic()) {
                start
            } else {
                i
            };
        }
    }
    text.len()
}

fn degrees(text: &str) -> String {
    let mut result = String::new();
    for c in text.chars() {
        if c == '°' {
            let end = result.trim_end().len();
            let start = angle_start(&result[..end]);
            if start < end {
                result.truncate(end);
                result.insert(start, '(');
                result.push_str("*pi/180)");
                continue;
            }
        }
        result.push(c);
    }
    result
}

#[test]
fn degree_and_ans() {
    let mut scope = Scope::default();
    scope.refs.insert(1, "2+3".into());
    for (s, v) in [
        ("ans*2", 10.),
        ("sin(3.0e+1°)", 0.5),
        ("1E-3°", 0.001_f64.to_radians()),
        ("e-30°", std::f64::consts::E - 30_f64.to_radians()),
        ("sin(30°)", 0.5),
        ("sin((30+15)°)", std::f64::consts::FRAC_1_SQRT_2),
    ] {
        assert!((scope.preview(s).unwrap() - v).abs() < 1e-10);
        let expr = scope.compile(s).unwrap().expr;
        assert!(
            (super::check::value(&expr, "", 0.).unwrap() - v).abs() < 1e-10,
            "{expr:?}"
        );
    }
    let sym = scope.compile("sin(x°)").unwrap().expr;
    assert!((super::check::value(&sym, "x", 30.).unwrap() - 0.5).abs() < 1e-10);
}

/// Keep in sync with `clip_calc_engines::is_variable` and `sage_worker.py::is_variable`.
#[test]
fn is_variable_matches_greek_subscripts_and_reserved_exclusions() {
    for valid in [
        "x",
        "y",
        "z",
        "n",
        "t0",
        "x12",
        "alpha",
        "alpha12",
        "beta",
        "gamma",
        "delta",
        "epsilon",
        "zeta",
        "eta",
        "theta",
        "theta007",
        "iota",
        "kappa",
        "lambda",
        "mu",
        "nu",
        "xi",
        "omicron",
        "rho",
        "sigma",
        "tau",
        "upsilon",
        "phi",
        "chi",
        "psi",
        "omega",
        "Delta",
        "Theta",
        "Lambda",
        "Xi",
        "Sigma",
        "Upsilon",
        "Phi",
        "Psi",
        "Omega",
        "Omega999999",
    ] {
        assert!(is_variable(valid), "expected valid variable {valid:?}");
    }
    for invalid in [
        "",
        "pi",
        "e",
        "i",
        "I",
        "oo",
        "infinity",
        "true",
        "false",
        "A",
        "B",
        "xy",
        "Gamma",
        "alpha_1",
        "phi1234567",
        "epsilon1234567890",
        "π",
    ] {
        assert!(
            !is_variable(invalid),
            "expected invalid variable {invalid:?}"
        );
    }
}

#[test]
fn scope_resolve_respects_bound_variables() {
    let mut scope = Scope::default();
    scope.vars.insert("x".into(), "5".into());
    scope.vars.insert("n".into(), "10".into());

    assert_eq!(
        super::latex::compile(r"\int_0^n x \, dx", &scope)
            .unwrap()
            .expr
            .source(),
        "integrate(x,x,0,10)"
    );
    assert_eq!(
        super::latex::compile(r"\sum_{n=1}^n n^2", &scope)
            .unwrap()
            .expr
            .source(),
        "sum((n^2),n,1,10)"
    );
    assert_eq!(
        super::latex::compile(r"x + \sum_{x=1}^3 x", &scope)
            .unwrap()
            .expr
            .source(),
        "(5+sum(x,x,1,3))"
    );
    assert_eq!(
        super::latex::compile(r"\lim_{x \to n} (x + n)", &scope)
            .unwrap()
            .expr
            .source(),
        "limit((x+10),(x==10))"
    );
    assert_eq!(
        super::latex::compile(r"\frac{d}{dx}(x^2 + n)", &scope)
            .unwrap()
            .expr
            .source(),
        "diff(((x^2)+10),x)"
    );
    assert_eq!(
        scope
            .compile("solve x^2 - n = 0 for x")
            .unwrap()
            .expr
            .source(),
        "solve((((x^2)-10)==0),x)"
    );
    assert_eq!(
        scope
            .compile("plot sin(x) + n, x=-pi..pi")
            .unwrap()
            .expr
            .source(),
        "plot((sin(x)+10),[x,(-pi),pi])"
    );
}

#[test]
fn expr_variable_infers_free_non_x_variables() {
    let scope = Scope::default();
    assert_eq!(
        super::latex::compile(r"\alpha^2 + 2\alpha", &scope)
            .unwrap()
            .expr
            .variable(),
        "alpha"
    );
    assert_eq!(
        scope.compile("factor theta^2 - 1").unwrap().expr.variable(),
        "theta"
    );
    assert_eq!(scope.compile("a*x + b").unwrap().expr.variable(), "x");
    assert_eq!(scope.compile("2 + 3").unwrap().expr.variable(), "x");
    assert_eq!(
        super::latex::compile(r"\sum_{i=1}^n i^2", &scope)
            .unwrap()
            .expr
            .variable(),
        "n"
    );
}

#[test]
fn roundtrip_refs_handle_empty_sets_lists_one_sided_limits_and_large_matrices() {
    let mut scope = Scope::default();

    let empty_set = super::latex::compile(r"\emptyset", &scope).unwrap();
    assert_eq!(empty_set.expr.source(), "set()");
    scope.refs.insert(1, empty_set.expr.source());
    assert_eq!(
        super::latex::compile(r"#1 \cup \{1\}", &scope)
            .unwrap()
            .expr
            .source(),
        "union(set(),set(1))"
    );

    let empty_list = Expr("list".into(), vec![]);
    assert_eq!(empty_list.source(), "[]");
    scope.refs.insert(2, empty_list.source());
    assert_eq!(scope.compile("len(#2)").unwrap().expr.source(), "len([])");

    let lim = super::latex::compile(r"\lim_{x \to 0^+} \frac{|x|}{x}", &scope).unwrap();
    assert_eq!(lim.expr.source(), "limit((abs(x)/x),(x==0),from_above)");
    scope.refs.insert(3, lim.expr.source());
    let reused_lim = super::latex::compile("#3 + 1", &scope).unwrap();
    assert_eq!(reused_lim.expr.1[0].0, "limit");
    assert_eq!(reused_lim.expr.1[0].1[2].0, "+");

    let mut rows = Vec::new();
    for r in 0..8 {
        let row = (0..8)
            .map(|c| {
                Expr(
                    "+".into(),
                    vec![Expr(r.to_string(), vec![]), Expr(c.to_string(), vec![])],
                )
            })
            .collect();
        rows.push(Expr("list".into(), row));
    }
    let big_mat = Expr("matrix".into(), vec![Expr("list".into(), rows)]);
    let big_src = big_mat.source();
    assert!(parse(&big_src).is_err());
    scope.vars.insert("M".into(), big_src);
    let det_m = super::latex::compile(r"\det(M)", &scope).unwrap();
    assert_eq!(det_m.expr.0, "det");
}

#[test]
fn plain_plot_detects_non_x_var_in_exp_and_max() {
    let scope = Scope::default();
    let exp_t = scope.compile("plot exp(t)").unwrap();
    assert_eq!(exp_t.expr.source(), "plot(exp(t),[t,(-pi),pi])");

    let max_t = scope.compile("plot max(t, 0)").unwrap();
    assert_eq!(max_t.expr.source(), "plot(max(t,0),[t,(-pi),pi])");

    let sin_x = scope.compile("plot sin(x)").unwrap();
    assert_eq!(sin_x.expr.source(), "plot(sin(x),[x,(-pi),pi])");
}

#[test]
fn user_defined_functions_support_params_shadowing_capture_avoidance_and_calculus() {
    let mut scope = Scope::default();
    scope.vars.insert("a".into(), "10".into());
    scope.vars.insert("x".into(), "99".into());

    // Parameter `x` must shadow global `x = 99` while free `a = 10` is captured.
    let def_f = scope.compile("f(x) = x^2 + a").unwrap();
    let (fname, fdef) = def_f.func_binding.unwrap();
    assert_eq!(fname, "f");
    assert_eq!(fdef.params, vec!["x"]);
    assert_eq!(fdef.body.source(), "((x^2)+10)");
    scope.funcs.insert(fname, fdef);

    // Multi-arg function & composition with f(x)
    let def_g = scope.compile("g(x, y) = sqrt(x^2 + y^2) + f(x)").unwrap();
    let (gname, gdef) = def_g.func_binding.unwrap();
    scope.funcs.insert(gname, gdef);
    let eval_g = scope.compile("g(3, 4)").unwrap();
    assert_eq!(super::check::value(&eval_g.expr, "", 0.0), Some(24.0));

    // Calculus, solving, and plotting over user-defined functions
    assert_eq!(
        scope.compile("diff f(x) wrt x").unwrap().expr.source(),
        "derivative(((x^2)+10),x)"
    );
    assert_eq!(
        scope
            .compile("integral f(t), t=0..2")
            .unwrap()
            .expr
            .source(),
        "integrate(((t^2)+10),[t,0,2])"
    );
    assert_eq!(
        scope
            .compile("solve f(x) = 19 for x")
            .unwrap()
            .expr
            .source(),
        "solve((((x^2)+10)==19),x)"
    );
    assert_eq!(
        scope.compile("f(t) = 0").unwrap().expr.source(),
        "(((t^2)+10)==0)"
    );
    assert_eq!(
        scope.compile("f(x) = 0").unwrap().expr.source(),
        "(((99^2)+10)==0)"
    );
    assert_eq!(
        scope.compile("plot f(x)").unwrap().expr.source(),
        "plot(((x^2)+10),[x,(-pi),pi])"
    );

    // Capture-avoiding substitution: `fsum(y)` binds inner `k`, so calling `fsum(k)` alpha-renames `k`.
    let def_sum = super::latex::compile(r"fsum(y) = \sum_{k=1}^3 (y + k)", &scope).unwrap();
    let (sname, sdef) = def_sum.func_binding.unwrap();
    scope.funcs.insert(sname, sdef);
    let called = scope.compile("fsum(k)").unwrap();
    assert_eq!(called.expr.variable(), "k");
    assert!((super::check::value(&called.expr, "k", 2.0).unwrap() - 12.0).abs() < 1e-10);

    // Validation guards: arity mismatch, built-in shadowing, duplicate params, direct recursion
    assert!(scope.compile("f(1, 2)").is_err());
    assert!(scope.compile("sin(x) := x + 1").is_err());
    assert!(scope.compile("bad(x, x) = x + 1").is_err());
    assert!(scope.compile("rec(x) = rec(x) + 1").is_err());
}
