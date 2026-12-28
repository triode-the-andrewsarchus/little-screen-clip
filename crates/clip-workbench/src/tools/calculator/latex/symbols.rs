//! Lookup tables for LaTeX commands, constants, Greek variables, and operators.

pub(super) fn is_ignored_spacing_or_style(cmd: &str) -> bool {
    matches!(
        cmd,
        "," | ";"
            | ":"
            | "!"
            | " "
            | "quad"
            | "qquad"
            | "enspace"
            | "thinspace"
            | "medspace"
            | "thickspace"
            | "negthinspace"
            | "displaystyle"
            | "textstyle"
            | "scriptstyle"
            | "scriptscriptstyle"
            | "limits"
            | "nolimits"
            | "mathstrut"
            | "strut"
            | "phantom"
    )
}

pub(super) fn constant_atom(cmd: &str) -> Option<&'static str> {
    match cmd {
        "pi" => Some("pi"),
        "infty" => Some("oo"),
        _ => None,
    }
}

pub(super) fn greek_variable(cmd: &str) -> Option<&'static str> {
    match cmd {
        "alpha" => Some("alpha"),
        "beta" => Some("beta"),
        "gamma" => Some("gamma"),
        "delta" => Some("delta"),
        "epsilon" | "varepsilon" => Some("epsilon"),
        "zeta" => Some("zeta"),
        "eta" => Some("eta"),
        "theta" | "vartheta" => Some("theta"),
        "iota" => Some("iota"),
        "kappa" | "varkappa" => Some("kappa"),
        "lambda" => Some("lambda"),
        "mu" => Some("mu"),
        "nu" => Some("nu"),
        "xi" => Some("xi"),
        "omicron" => Some("omicron"),
        "rho" | "varrho" => Some("rho"),
        "sigma" | "varsigma" => Some("sigma"),
        "tau" => Some("tau"),
        "upsilon" => Some("upsilon"),
        "phi" | "varphi" => Some("phi"),
        "chi" => Some("chi"),
        "psi" => Some("psi"),
        "omega" => Some("omega"),
        "Delta" => Some("Delta"),
        "Theta" => Some("Theta"),
        "Lambda" => Some("Lambda"),
        "Xi" => Some("Xi"),
        "Sigma" => Some("Sigma"),
        "Upsilon" => Some("Upsilon"),
        "Phi" => Some("Phi"),
        "Psi" => Some("Psi"),
        "Omega" => Some("Omega"),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MathFn {
    Direct(&'static str),
    Reciprocal(&'static str),
}

pub(super) fn math_function(name: &str) -> Option<MathFn> {
    match name {
        "sin" => Some(MathFn::Direct("sin")),
        "cos" => Some(MathFn::Direct("cos")),
        "tan" => Some(MathFn::Direct("tan")),
        "arcsin" | "asin" => Some(MathFn::Direct("arcsin")),
        "arccos" | "acos" => Some(MathFn::Direct("arccos")),
        "arctan" | "atan" => Some(MathFn::Direct("arctan")),
        "sinh" => Some(MathFn::Direct("sinh")),
        "cosh" => Some(MathFn::Direct("cosh")),
        "tanh" => Some(MathFn::Direct("tanh")),
        "sec" => Some(MathFn::Reciprocal("cos")),
        "csc" => Some(MathFn::Reciprocal("sin")),
        "cot" => Some(MathFn::Reciprocal("tan")),
        "sech" => Some(MathFn::Reciprocal("cosh")),
        "csch" => Some(MathFn::Reciprocal("sinh")),
        "coth" => Some(MathFn::Reciprocal("tanh")),
        "ln" => Some(MathFn::Direct("ln")),
        "log" => Some(MathFn::Direct("log")),
        "exp" => Some(MathFn::Direct("exp")),
        "gcd" => Some(MathFn::Direct("gcd")),
        "lcm" => Some(MathFn::Direct("lcm")),
        "det" => Some(MathFn::Direct("det")),
        "min" => Some(MathFn::Direct("min")),
        "max" => Some(MathFn::Direct("max")),
        "erf" => Some(MathFn::Direct("erf")),
        "sgn" | "sign" => Some(MathFn::Direct("sign")),
        "rank" => Some(MathFn::Direct("rank")),
        "tr" | "trace" => Some(MathFn::Direct("trace")),
        "rref" => Some(MathFn::Direct("rref")),
        "factor" => Some(MathFn::Direct("factor")),
        "expand" => Some(MathFn::Direct("expand")),
        "simplify" => Some(MathFn::Direct("simplify")),
        "solve" => Some(MathFn::Direct("solve")),
        "mean" => Some(MathFn::Direct("mean")),
        "variance" => Some(MathFn::Direct("variance")),
        "floor" => Some(MathFn::Direct("floor")),
        "ceil" => Some(MathFn::Direct("ceil")),
        "abs" => Some(MathFn::Direct("abs")),
        "Gamma" | "gamma" => Some(MathFn::Direct("gamma")),
        _ => None,
    }
}

pub(super) fn inverse_function_hint(name: &str) -> Option<&'static str> {
    match name {
        "sin" => Some("\\arcsin"),
        "cos" => Some("\\arccos"),
        "tan" => Some("\\arctan"),
        _ => None,
    }
}

pub(super) fn is_trig_or_log_inverse_ambiguous(name: &str) -> bool {
    matches!(
        name,
        "sin"
            | "cos"
            | "tan"
            | "sec"
            | "csc"
            | "cot"
            | "sinh"
            | "cosh"
            | "tanh"
            | "coth"
            | "ln"
            | "log"
    )
}

pub(super) fn is_function_power_eligible(name: &str) -> bool {
    matches!(
        name,
        "sin"
            | "cos"
            | "tan"
            | "sec"
            | "csc"
            | "cot"
            | "sinh"
            | "cosh"
            | "tanh"
            | "sech"
            | "csch"
            | "coth"
            | "ln"
            | "log"
    )
}
