//! Linear recurrences expressed as polynomials in unit delay.
use super::super::roots::polynomial;
use difference_equation_calc::{
    ast::{BinaryOp, Equation, Expr, ExprKind, UnaryOp},
    eval::{EvalContext, EvalError, eval_expr},
    sim::SimulationResult,
};
use num_complex::Complex64;
use std::collections::{BTreeMap, HashMap};
type Params = HashMap<String, f64>;
type Terms = BTreeMap<(String, usize), f64>;
type Result<T> = std::result::Result<T, String>;
struct Scalar<'a> {
    var: &'a str,
    x: f64,
    params: &'a Params,
}
impl EvalContext for Scalar<'_> {
    fn get_state(&self, v: &str, offset: i64) -> std::result::Result<f64, EvalError> {
        if self.var == v && offset == 0 {
            Ok(self.x)
        } else {
            Err(EvalError::UndefinedVariable(v.into()))
        }
    }
    fn get_parameter(&self, v: &str) -> Option<f64> {
        match v {
            "pi" | "PI" => Some(std::f64::consts::PI),
            "tau" | "TAU" => Some(std::f64::consts::TAU),
            "e" | "E" => Some(std::f64::consts::E),
            _ => self.params.get(v).copied(),
        }
    }
}
pub fn lyapunov(eq: &Equation, params: &Params, sim: &SimulationResult) -> Option<f64> {
    let values = &sim.series.get(&eq.target_var)?.values;
    if values.len() < 2 {
        return None;
    }
    let skip = values.len() / 5;
    let mut resolved = 0;
    let mut total = 0.;
    for &x in &values[skip..values.len() - 1] {
        let f = |x| {
            eval_expr(
                &eq.rhs,
                &Scalar {
                    var: &eq.target_var,
                    x,
                    params,
                },
            )
            .ok()
        };
        let h = 1e-6 * x.abs().max(1.);
        let slope = ((f(x + h)? - f(x - h)?) / (2. * h)).abs();
        if !slope.is_finite() {
            return None;
        }
        // A central difference may cancel exactly at a turning point. Use
        // the numerical resolution of the estimate as a log floor.
        if slope > 0. {
            resolved += 1;
        }
        total += slope.max(f64::EPSILON).ln();
    }
    (resolved > 0).then_some(total / (values.len() - 1 - skip) as f64)
}
fn terms(e: &Expr, p: &Params) -> Option<Terms> {
    let constant = |x: &Expr| constant_value(x, p);
    match &e.kind {
        ExprKind::StateRef { variable, offset } if (-63..=1).contains(offset) => Some(Terms::from(
            [((variable.clone(), (1 - offset) as usize), 1.)],
        )),
        ExprKind::Parameter(v) if constant(e).is_none() && v != "n" => {
            Some(Terms::from([((v.clone(), 1), 1.)]))
        }
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr,
        } => Some(scale(terms(expr, p)?, -1.)),
        ExprKind::Binary { op, left, right } => combine(*op, left, right, p),
        _ if constant(e) == Some(0.) => Some(Terms::new()),
        _ => None,
    }
}
fn constant_value(e: &Expr, p: &Params) -> Option<f64> {
    eval_expr(
        e,
        &Scalar {
            var: "",
            x: 0.,
            params: p,
        },
    )
    .ok()
}
fn combine(op: BinaryOp, left: &Expr, right: &Expr, p: &Params) -> Option<Terms> {
    match op {
        BinaryOp::Add | BinaryOp::Sub => {
            let mut sum = terms(left, p)?;
            for (k, v) in terms(right, p)? {
                *sum.entry(k).or_default() += if op == BinaryOp::Add { v } else { -v };
            }
            Some(sum)
        }

        BinaryOp::Mul => {
            if let Some(k) = constant_value(left, p) {
                Some(scale(terms(right, p)?, k))
            } else {
                Some(scale(terms(left, p)?, constant_value(right, p)?))
            }
        }
        BinaryOp::Div => Some(scale(terms(left, p)?, 1. / constant_value(right, p)?)),
        _ => None,
    }
}
fn scale(mut t: Terms, k: f64) -> Terms {
    for v in t.values_mut() {
        *v *= k;
    }
    t
}

pub struct Stability {
    pub poles: Vec<Complex64>,
    pub zeros: Vec<Complex64>,
    pub margin: f64,
}
pub fn analyze(eqs: &[Equation], params: &Params, output: &str, input: &str) -> Result<Stability> {
    let mut poles = vec![];
    let mut zeros = vec![];
    let mut name = output.to_owned();
    let mut visited = std::collections::HashSet::new();
    loop {
        if !visited.insert(name.clone()) {
            return Err("Coupled feedback requires state-space analysis.".into());
        }
        let eq = eqs
            .iter()
            .find(|e| e.target_var == name)
            .ok_or("Unknown signal")?;
        let mut coeff = terms(&eq.rhs, params)
            .ok_or("Pole analysis needs a linear time-invariant recurrence.")?;
        coeff.retain(|_, c| *c != 0.);
        let order = coeff.keys().map(|k| k.1).max().unwrap_or(0);
        let mut a = vec![0.; order + 1];
        let mut b = a.clone();
        a[0] = 1.;
        let mut upstream = None;
        for ((v, i), c) in coeff {
            if v == name {
                a[i] -= c;
            } else {
                if upstream.as_ref().is_some_and(|u| u != &v) {
                    return Err("Select a single-input recurrence or cascade.".into());
                }
                upstream = Some(v);
                b[i] += c;
            }
        }
        if a.len() > 1 {
            poles.extend(polynomial(&a)?);
        }
        if let Some(i) = b.iter().position(|&x| x != 0.)
            && i + 1 < b.len()
        {
            zeros.extend(polynomial(&b[i..])?);
        }
        match upstream {
            Some(v) if v != input => name = v,
            _ => break,
        }
    }
    let radius = poles.iter().map(|p| p.norm()).fold(0., f64::max);
    Ok(Stability {
        poles,
        zeros,
        margin: 1. - radius,
    })
}
